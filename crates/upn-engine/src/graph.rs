//! Turns layers into the passes that run on the GPU: activations, scales and
//! residual sums become part of the convolution before them, and a Concat only
//! exists as the list of inputs of a convolution.

use std::collections::HashMap;

use crate::ncnn::{Convolution, Filter, Layer, LayerKind};
use crate::{Error, Result};

pub type BlobId = usize;

#[derive(Debug, Clone)]
pub struct Blob {
    pub channels: usize,
    /// Resolution relative to the input of the model.
    pub scale: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Activation {
    None,
    Leaky(f32),
    PerChannel(Vec<f32>),
}

#[derive(Debug, Clone)]
pub enum Op {
    /// activation(conv(inputs)) * scale + add
    Conv {
        inputs: Vec<BlobId>,
        conv: Convolution,
        activation: Activation,
        scale: f32,
        add: Option<BlobId>,
    },
    /// activation(a * scale_a + b * scale_b + bias)
    Pointwise {
        a: BlobId,
        b: Option<BlobId>,
        scale_a: f32,
        scale_b: f32,
        bias: f32,
        activation: Activation,
    },
    Resize(BlobId, Filter, f32),
    PixelShuffle(BlobId, u32),
    PixelUnshuffle(BlobId, u32),
}

impl Op {
    pub fn reads(&self) -> Vec<BlobId> {
        match self {
            Op::Conv { inputs, add, .. } => inputs.iter().copied().chain(*add).collect(),
            Op::Pointwise { a, b, .. } => std::iter::once(*a).chain(*b).collect(),
            Op::Resize(input, ..) | Op::PixelShuffle(input, _) | Op::PixelUnshuffle(input, _) => {
                vec![*input]
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Node {
    pub op: Op,
    pub output: BlobId,
}

#[derive(Debug, Clone)]
pub struct Graph {
    pub blobs: Vec<Blob>,
    pub nodes: Vec<Node>,
    pub input: BlobId,
    pub output: BlobId,
    /// Output size divided by input size.
    pub scale: u32,
    /// The input size has to be a multiple of this.
    pub align: u32,
}

impl Graph {
    pub fn new(layers: &[Layer]) -> Result<Graph> {
        let mut builder = Builder::default();
        for layer in layers {
            builder.add(layer)?;
        }
        builder.finish()
    }

    /// Multiply-adds of the convolutions for one input pixel.
    pub fn macs_per_pixel(&self) -> f64 {
        self.nodes
            .iter()
            .map(|node| match &node.op {
                Op::Conv { conv, .. } => {
                    let scale = f64::from(self.blobs[node.output].scale);
                    conv.weights.len() as f64 * scale * scale
                }
                _ => 0.0,
            })
            .sum()
    }

    /// How far, in input pixels, an output pixel can depend on the input.
    pub fn receptive_radius(&self) -> u32 {
        let mut radius = vec![0f32; self.blobs.len()];
        for node in &self.nodes {
            let reads = node.op.reads();
            let widest = reads.iter().map(|&id| radius[id]).fold(0.0, f32::max);
            let texel = 1.0 / self.blobs[reads[0]].scale;
            radius[node.output] = widest
                + match &node.op {
                    Op::Conv { .. } => texel,
                    Op::Resize(_, Filter::Nearest, _) => 0.0,
                    Op::Resize(_, Filter::Bilinear, _) => texel,
                    Op::Resize(_, Filter::Bicubic, _) => 2.0 * texel,
                    _ => 0.0,
                };
        }
        radius[self.output].ceil() as u32
    }
}

#[derive(Default)]
struct Builder {
    blobs: Vec<Blob>,
    nodes: Vec<Node>,
    /// A name stands for one blob, or for several after a Concat.
    names: HashMap<String, Vec<BlobId>>,
    input: Option<BlobId>,
}

impl Builder {
    fn new_blob(&mut self, channels: usize, scale: f32) -> BlobId {
        self.blobs.push(Blob { channels, scale });
        self.blobs.len() - 1
    }

    fn lookup(&self, name: &str) -> Result<&Vec<BlobId>> {
        self.names
            .get(name)
            .ok_or_else(|| Error::InvalidModel(format!("unknown blob {name}")))
    }

    fn add(&mut self, layer: &Layer) -> Result<()> {
        let damaged = |what: &str| Error::InvalidModel(format!("{}: {what}", layer.name));
        let mut sources = Vec::new();
        for name in &layer.inputs {
            sources.push(self.lookup(name)?.clone());
        }
        if layer.outputs.is_empty() || (layer.outputs.len() > 1 && layer.kind != LayerKind::Split) {
            return Err(damaged("number of outputs"));
        }

        let value = match &layer.kind {
            LayerKind::Input => {
                if self.input.is_some() {
                    return Err(Error::Unsupported("several inputs".into()));
                }
                let id = self.new_blob(3, 1.0);
                self.input = Some(id);
                vec![id]
            }
            LayerKind::Split => sources.first().ok_or_else(|| damaged("no input"))?.clone(),
            LayerKind::Concat => {
                let parts = sources.concat();
                let first = *parts.first().ok_or_else(|| damaged("no input"))?;
                if parts
                    .iter()
                    .any(|&id| self.blobs[id].scale != self.blobs[first].scale)
                {
                    return Err(damaged("sizes differ"));
                }
                parts
            }
            LayerKind::Convolution(conv) => {
                let inputs = sources.first().ok_or_else(|| damaged("no input"))?.clone();
                let channels: usize = inputs.iter().map(|&id| self.blobs[id].channels).sum();
                if channels != conv.inputs {
                    return Err(damaged("number of channels"));
                }
                let scale = self.blobs[inputs[0]].scale;
                let mut conv = conv.clone();
                let activation = conv
                    .leaky
                    .take()
                    .map_or(Activation::None, Activation::Leaky);
                let op = Op::Conv {
                    inputs,
                    conv,
                    activation,
                    scale: 1.0,
                    add: None,
                };
                let channels = op_channels(&op);
                self.push(op, channels, scale)
            }
            kind => {
                let mut single = Vec::new();
                for source in &sources {
                    match source[..] {
                        [id] => single.push(id),
                        _ => return Err(Error::Unsupported("Concat before this layer".into())),
                    }
                }
                let a = *single.first().ok_or_else(|| damaged("no input"))?;
                let Blob { channels, scale } = self.blobs[a].clone();
                let pointwise = |scale_a, bias, activation| Op::Pointwise {
                    a,
                    b: None,
                    scale_a,
                    scale_b: 0.0,
                    bias,
                    activation,
                };
                match kind {
                    LayerKind::ReLU(slope) => self.push(
                        pointwise(1.0, 0.0, Activation::Leaky(*slope)),
                        channels,
                        scale,
                    ),
                    LayerKind::PReLU(slopes) => {
                        let activation = match slopes[..] {
                            [slope] => Activation::Leaky(slope),
                            _ if slopes.len() == channels => Activation::PerChannel(slopes.clone()),
                            _ => return Err(damaged("number of slopes")),
                        };
                        self.push(pointwise(1.0, 0.0, activation), channels, scale)
                    }
                    LayerKind::AddScalar(bias) => {
                        self.push(pointwise(1.0, *bias, Activation::None), channels, scale)
                    }
                    LayerKind::MulScalar(factor) => {
                        self.push(pointwise(*factor, 0.0, Activation::None), channels, scale)
                    }
                    LayerKind::Sum(scale_a, scale_b) => {
                        let b = *single.get(1).ok_or_else(|| damaged("one input"))?;
                        if self.blobs[b].channels != channels || self.blobs[b].scale != scale {
                            return Err(damaged("sizes differ"));
                        }
                        let op = Op::Pointwise {
                            a,
                            b: Some(b),
                            scale_a: *scale_a,
                            scale_b: *scale_b,
                            bias: 0.0,
                            activation: Activation::None,
                        };
                        self.push(op, channels, scale)
                    }
                    LayerKind::Resize(filter, factor) => {
                        self.push(Op::Resize(a, *filter, *factor), channels, scale * factor)
                    }
                    LayerKind::PixelShuffle(r) => {
                        let square = (r * r) as usize;
                        if square == 0 || channels % square != 0 {
                            return Err(damaged("number of channels"));
                        }
                        self.push(
                            Op::PixelShuffle(a, *r),
                            channels / square,
                            scale * *r as f32,
                        )
                    }
                    LayerKind::PixelUnshuffle(r) => {
                        if *r == 0 {
                            return Err(damaged("factor"));
                        }
                        let square = (r * r) as usize;
                        self.push(
                            Op::PixelUnshuffle(a, *r),
                            channels * square,
                            scale / *r as f32,
                        )
                    }
                    _ => unreachable!("handled above"),
                }
            }
        };
        for name in &layer.outputs {
            self.names.insert(name.clone(), value.clone());
        }
        Ok(())
    }

    fn push(&mut self, op: Op, channels: usize, scale: f32) -> Vec<BlobId> {
        let output = self.new_blob(channels, scale);
        self.nodes.push(Node { op, output });
        vec![output]
    }

    fn finish(mut self) -> Result<Graph> {
        let input = self
            .input
            .ok_or_else(|| Error::InvalidModel("no input".into()))?;
        let output = self
            .nodes
            .last()
            .ok_or_else(|| Error::InvalidModel("no layers".into()))?
            .output;
        fuse(&mut self.nodes, output);

        let Blob { channels, scale } = self.blobs[output].clone();
        if channels != 3 || scale < 1.0 || scale.fract() != 0.0 {
            return Err(Error::Unsupported(format!(
                "a model with {channels} output channels and scale {scale}"
            )));
        }
        let smallest = self
            .nodes
            .iter()
            .map(|node| self.blobs[node.output].scale)
            .fold(1.0, f32::min);
        Ok(Graph {
            blobs: self.blobs,
            nodes: self.nodes,
            input,
            output,
            scale: scale as u32,
            align: (1.0 / smallest).ceil() as u32,
        })
    }
}

fn op_channels(op: &Op) -> usize {
    match op {
        Op::Conv { conv, .. } => conv.outputs,
        _ => unreachable!("only called for convolutions"),
    }
}

/// Merge pointwise passes into the convolution whose result only they read.
fn fuse(nodes: &mut Vec<Node>, output: BlobId) {
    let mut index = 0;
    while index < nodes.len() {
        let merged = match &nodes[index].op {
            Op::Pointwise { a, b, .. } => {
                // The sum works in both directions.
                [Some(*a), *b].into_iter().flatten().find_map(|source| {
                    let readers = nodes
                        .iter()
                        .flat_map(|node| node.op.reads())
                        .filter(|&id| id == source)
                        .count();
                    if readers != 1 || source == output {
                        return None;
                    }
                    let position = nodes[..index].iter().position(|n| n.output == source)?;
                    let op = merge(&nodes[position].op, &nodes[index].op, source)?;
                    Some((position, op))
                })
            }
            _ => None,
        };
        match merged {
            // The merged pass runs where the pointwise pass was: everything
            // that the sum reads exists by then.
            Some((position, op)) => {
                nodes[index].op = op;
                nodes.remove(position);
            }
            None => index += 1,
        }
    }
}

fn merge(first: &Op, second: &Op, source: BlobId) -> Option<Op> {
    let Op::Conv {
        inputs,
        conv,
        activation,
        scale,
        add: None,
    } = first
    else {
        return None;
    };
    let Op::Pointwise {
        a,
        b,
        scale_a,
        scale_b,
        bias,
        activation: next,
    } = second
    else {
        return None;
    };
    if *bias != 0.0 {
        return None;
    }
    let (own, other, other_scale) = if *a == source {
        (*scale_a, *b, *scale_b)
    } else {
        (*scale_b, Some(*a), *scale_a)
    };
    if other.is_some() && other_scale != 1.0 {
        return None;
    }
    let activation = match (activation, next) {
        (_, Activation::None) => activation.clone(),
        (Activation::None, _) if *scale == 1.0 && own == 1.0 && other.is_none() => next.clone(),
        _ => return None,
    };
    Some(Op::Conv {
        inputs: inputs.clone(),
        conv: conv.clone(),
        activation,
        scale: scale * own,
        add: other,
    })
}
