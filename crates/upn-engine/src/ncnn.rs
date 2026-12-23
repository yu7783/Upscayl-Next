//! Reader for ncnn models (`.param` in text form and `.bin`).

use std::collections::HashMap;
use std::path::Path;

use crate::{Error, Result};

const MAGIC: &str = "7767517";
const TAG_FP16: u32 = 0x0130_6B47;

#[derive(Debug, Clone, PartialEq)]
pub enum LayerKind {
    Input,
    Split,
    Concat,
    Convolution(Convolution),
    /// Slope for negative values, 0 for a plain ReLU.
    ReLU(f32),
    PReLU(Vec<f32>),
    /// Weighted sum of two blobs.
    Sum(f32, f32),
    AddScalar(f32),
    MulScalar(f32),
    Resize(Filter, f32),
    PixelShuffle(u32),
    PixelUnshuffle(u32),
}

/// 3x3, stride 1, padding 1. Weights are ordered [out][in][ky][kx].
#[derive(Debug, Clone, PartialEq)]
pub struct Convolution {
    pub inputs: usize,
    pub outputs: usize,
    pub weights: Vec<f32>,
    pub bias: Vec<f32>,
    /// Slope of a leaky ReLU that follows the convolution.
    pub leaky: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Nearest,
    Bilinear,
    Bicubic,
}

#[derive(Debug, Clone)]
pub struct Layer {
    pub name: String,
    pub kind: LayerKind,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

/// Parameters of a layer: `key=value`, or `-233xx=count,v1,v2` for arrays.
struct Params<'a>(HashMap<i32, &'a str>);

impl<'a> Params<'a> {
    fn parse(tokens: &[&'a str]) -> Result<Self> {
        let mut map = HashMap::new();
        for token in tokens {
            let (key, value) = token
                .split_once('=')
                .and_then(|(key, value)| Some((key.parse().ok()?, value)))
                .ok_or_else(|| Error::InvalidModel(format!("parameter {token}")))?;
            map.insert(key, value);
        }
        Ok(Params(map))
    }

    fn number<T: std::str::FromStr>(&self, key: i32, default: T) -> Result<T> {
        match self.0.get(&key) {
            None => Ok(default),
            Some(text) => text
                .parse()
                .map_err(|_| Error::InvalidModel(format!("parameter {key}={text}"))),
        }
    }

    fn array(&self, key: i32) -> Result<Vec<f32>> {
        let Some(text) = self.0.get(&(-23300 - key)) else {
            return Ok(Vec::new());
        };
        let values: Option<Vec<f32>> = text.split(',').map(|v| v.parse().ok()).collect();
        match values {
            Some(values) if !values.is_empty() && values.len() == values[0] as usize + 1 => {
                Ok(values[1..].to_vec())
            }
            _ => Err(Error::InvalidModel(format!("parameter {key}={text}"))),
        }
    }
}

struct Weights<'a>(&'a [u8]);

impl Weights<'_> {
    fn take(&mut self, bytes: usize) -> Result<&[u8]> {
        if bytes > self.0.len() {
            return Err(Error::InvalidModel("the weights are incomplete".into()));
        }
        let (head, tail) = self.0.split_at(bytes);
        self.0 = tail;
        Ok(head)
    }

    fn floats(&mut self, count: usize) -> Result<Vec<f32>> {
        let bytes = self.take(count * 4)?;
        Ok(bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect())
    }

    /// Weights with a tag that tells how they are stored.
    fn tagged(&mut self, count: usize) -> Result<Vec<f32>> {
        let tag = self.take(4)?;
        match u32::from_le_bytes([tag[0], tag[1], tag[2], tag[3]]) {
            TAG_FP16 => {
                // Padded to a multiple of four bytes.
                let bytes = self.take((count * 2 + 3) & !3)?;
                Ok(bytes[..count * 2]
                    .chunks_exact(2)
                    .map(|b| half::f16::from_le_bytes([b[0], b[1]]).to_f32())
                    .collect())
            }
            0 => self.floats(count),
            tag => Err(Error::Unsupported(format!("weight storage {tag:#x}"))),
        }
    }
}

fn convolution(name: &str, params: &Params, weights: &mut Weights) -> Result<LayerKind> {
    let unsupported = |what: &str| Err(Error::Unsupported(format!("{name}: {what}")));
    let outputs: usize = params.number(0, 0)?;
    let kernel: i32 = params.number(1, 0)?;
    let dilation: i32 = params.number(2, 1)?;
    let stride: i32 = params.number(3, 1)?;
    let pad: i32 = params.number(4, 0)?;
    let count: usize = params.number(6, 0)?;
    if (kernel, params.number(11, kernel)?) != (3, 3)
        || (dilation, params.number(12, dilation)?) != (1, 1)
        || (stride, params.number(13, stride)?) != (1, 1)
        || [14, 15, 16]
            .iter()
            .any(|&key| params.number(key, pad).ok() != Some(1))
        || pad != 1
    {
        return unsupported("only 3x3 convolutions with stride 1 and padding 1");
    }
    if params.number(8, 0)? != 0 {
        return unsupported("int8 weights");
    }
    if outputs == 0 || count == 0 || !count.is_multiple_of(outputs * 9) {
        return Err(Error::InvalidModel(format!("{name}: {count} weights")));
    }
    let leaky = match params.number(9, 0)? {
        0 => None,
        1 => Some(0.0),
        2 => match params.array(10)?[..] {
            [slope] => Some(slope),
            _ => return Err(Error::InvalidModel(format!("{name}: activation"))),
        },
        _ => return unsupported("activation"),
    };
    let data = weights.tagged(count)?;
    let bias = if params.number(5, 0)? != 0 {
        weights.floats(outputs)?
    } else {
        vec![0.0; outputs]
    };
    Ok(LayerKind::Convolution(Convolution {
        inputs: count / (outputs * 9),
        outputs,
        weights: data,
        bias,
        leaky,
    }))
}

fn layer_kind(
    kind: &str,
    name: &str,
    inputs: usize,
    params: &Params,
    weights: &mut Weights,
) -> Result<LayerKind> {
    let unsupported = |what: &str| Err(Error::Unsupported(format!("{name}: {what}")));
    Ok(match kind {
        "Input" => LayerKind::Input,
        "Split" => LayerKind::Split,
        "Concat" if params.number(0, 0)? == 0 => LayerKind::Concat,
        "Convolution" => convolution(name, params, weights)?,
        "ReLU" => LayerKind::ReLU(params.number(0, 0.0)?),
        "PReLU" => LayerKind::PReLU(weights.floats(params.number(0, 0)?)?),
        "Eltwise" if inputs == 2 && params.number(0, 0)? == 1 => match params.array(1)?[..] {
            [] => LayerKind::Sum(1.0, 1.0),
            [a, b] => LayerKind::Sum(a, b),
            _ => return Err(Error::InvalidModel(format!("{name}: coefficients"))),
        },
        "BinaryOp" => {
            let scalar = params.number(1, 0)? != 0;
            match (params.number(0, 0)?, scalar, inputs) {
                (0, false, 2) => LayerKind::Sum(1.0, 1.0),
                (0, true, 1) => LayerKind::AddScalar(params.number(2, 0.0)?),
                (2, true, 1) => LayerKind::MulScalar(params.number(2, 0.0)?),
                _ => return unsupported("this BinaryOp"),
            }
        }
        "Interp" => {
            let filter = match params.number(0, 0)? {
                1 => Filter::Nearest,
                2 => Filter::Bilinear,
                3 => Filter::Bicubic,
                _ => return unsupported("this Interp"),
            };
            let height: f32 = params.number(1, 1.0)?;
            let width: f32 = params.number(2, 1.0)?;
            if height != width || height <= 0.0 || params.number(6, 0)? != 0 {
                return unsupported("this Interp");
            }
            LayerKind::Resize(filter, height)
        }
        "PixelShuffle" if params.number(1, 0)? == 0 => {
            LayerKind::PixelShuffle(params.number(0, 1)?)
        }
        // Written by training/export: the inverse of PixelShuffle.
        "PixelUnshuffle" => LayerKind::PixelUnshuffle(params.number(0, 1)?),
        other => return Err(Error::Unsupported(format!("layer {other}"))),
    })
}

pub fn parse(param: &str, bin: &[u8]) -> Result<Vec<Layer>> {
    let mut lines = param.lines().map(str::trim).filter(|line| !line.is_empty());
    if lines.next() != Some(MAGIC) {
        return Err(Error::InvalidModel("not a text .param file".into()));
    }
    let expected: Option<usize> = lines
        .next()
        .and_then(|line| line.split_whitespace().next()?.parse().ok());
    let mut weights = Weights(bin);
    let mut layers = Vec::new();
    for line in lines {
        let damaged = || Error::InvalidModel(format!("line: {line}"));
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let count = |index: usize| -> Option<usize> { tokens.get(index)?.parse().ok() };
        let (inputs, outputs) = count(2).zip(count(3)).ok_or_else(damaged)?;
        let blobs = |from: usize, length: usize| -> Result<Vec<String>> {
            let end = from.checked_add(length).ok_or_else(damaged)?;
            let names = tokens.get(from..end).ok_or_else(damaged)?;
            Ok(names.iter().map(|name| name.to_string()).collect())
        };
        let input_names = blobs(4, inputs)?;
        let output_names = blobs(4 + inputs, outputs)?;
        let params = Params::parse(&tokens[4 + inputs + outputs..])?;
        layers.push(Layer {
            name: tokens[1].to_string(),
            kind: layer_kind(tokens[0], tokens[1], inputs, &params, &mut weights)?,
            inputs: input_names,
            outputs: output_names,
        });
    }
    if expected != Some(layers.len()) {
        return Err(Error::InvalidModel("the .param file is incomplete".into()));
    }
    if !weights.0.is_empty() {
        return Err(Error::InvalidModel("the weights do not match".into()));
    }
    Ok(layers)
}

/// Read `<folder>/<name>.param` and `<folder>/<name>.bin`.
pub fn load(folder: &Path, name: &str) -> Result<Vec<Layer>> {
    let param = std::fs::read(folder.join(format!("{name}.param")))?;
    let bin = std::fs::read(folder.join(format!("{name}.bin")))?;
    parse(&String::from_utf8_lossy(&param), &bin)
}
