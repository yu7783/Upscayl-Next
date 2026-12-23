//! Networks with random weights, to measure the speed of a model before it has
//! been trained. The speed does not depend on the values of the weights.

use crate::ncnn::{Convolution, Filter, Layer, LayerKind};

struct Net {
    layers: Vec<Layer>,
    random: u32,
}

impl Net {
    fn new() -> Net {
        let mut net = Net {
            layers: Vec::new(),
            random: 1,
        };
        net.add(LayerKind::Input, &[]);
        net
    }

    /// Returns the name of the output.
    fn add(&mut self, kind: LayerKind, inputs: &[&str]) -> String {
        let name = format!("b{}", self.layers.len());
        self.layers.push(Layer {
            name: name.clone(),
            kind,
            inputs: inputs.iter().map(|name| name.to_string()).collect(),
            outputs: vec![name.clone()],
        });
        name
    }

    fn conv(&mut self, from: &str, inputs: usize, outputs: usize, leaky: Option<f32>) -> String {
        // Keeps the activations in the usual range at any width.
        let size = 1.0 / (inputs as f32 * 9.0).sqrt();
        let mut next = || {
            self.random = self
                .random
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            ((self.random >> 8) as f32 / (1 << 23) as f32 - 1.0) * size
        };
        let weights = (0..inputs * outputs * 9).map(|_| next()).collect();
        let bias = (0..outputs).map(|_| next() * 0.1).collect();
        let kind = LayerKind::Convolution(Convolution {
            inputs,
            outputs,
            weights,
            bias,
            leaky,
        });
        self.add(kind, &[from])
    }
}

/// SRVGGNetCompact: `features` channels and `depth` hidden convolutions.
pub fn compact(features: usize, depth: usize, scale: u32) -> Vec<Layer> {
    let mut net = Net::new();
    let mut last = net.conv("b0", 3, features, None);
    for _ in 0..depth {
        last = net.add(LayerKind::PReLU(vec![0.1; features]), &[&last]);
        last = net.conv(&last, features, features, None);
    }
    last = net.add(LayerKind::PReLU(vec![0.1; features]), &[&last]);
    last = net.conv(&last, features, 3 * (scale * scale) as usize, None);
    let detail = net.add(LayerKind::PixelShuffle(scale), &[&last]);
    let base = net.add(LayerKind::Resize(Filter::Nearest, scale as f32), &["b0"]);
    net.add(LayerKind::Sum(1.0, 1.0), &[&detail, &base]);
    net.layers
}

/// RRDBNet for x2 that works at half of the input resolution, like
/// RealESRGAN_x2plus, which has 23 blocks.
pub fn rrdb_x2(blocks: usize) -> Vec<Layer> {
    const FEATURES: usize = 64;
    const GROWTH: usize = 32;
    let leaky = Some(0.2);
    let mut net = Net::new();
    let small = net.add(LayerKind::PixelUnshuffle(2), &["b0"]);
    let first = net.conv(&small, 12, FEATURES, None);
    let mut last = first.clone();
    for _ in 0..blocks {
        let outer = last.clone();
        for _ in 0..3 {
            let mut parts = vec![last.clone()];
            let mut channels = FEATURES;
            for _ in 0..4 {
                let names: Vec<&str> = parts.iter().map(String::as_str).collect();
                let all = net.add(LayerKind::Concat, &names);
                parts.push(net.conv(&all, channels, GROWTH, leaky));
                channels += GROWTH;
            }
            let names: Vec<&str> = parts.iter().map(String::as_str).collect();
            let all = net.add(LayerKind::Concat, &names);
            let detail = net.conv(&all, channels, FEATURES, None);
            last = net.add(LayerKind::Sum(0.2, 1.0), &[&detail, &last]);
        }
        last = net.add(LayerKind::Sum(0.2, 1.0), &[&last, &outer]);
    }
    last = net.conv(&last, FEATURES, FEATURES, None);
    last = net.add(LayerKind::Sum(1.0, 1.0), &[&first, &last]);
    for _ in 0..2 {
        last = net.add(LayerKind::Resize(Filter::Nearest, 2.0), &[&last]);
        last = net.conv(&last, FEATURES, FEATURES, leaky);
    }
    last = net.conv(&last, FEATURES, FEATURES, leaky);
    net.conv(&last, FEATURES, 3, None);
    net.layers
}
