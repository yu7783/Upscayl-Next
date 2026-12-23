//! SPIR-V made by shaders/compile.sh.

pub struct ConvShader {
    pub name: &'static str,
    /// Pixels that one invocation computes.
    pub block: [u32; 2],
    pub fp16: &'static [u8],
    pub fp32: Option<&'static [u8]>,
}

macro_rules! spv {
    ($($name:literal),+) => {
        include_bytes!(concat!("../shaders/spv/", $($name,)+ ".spv"))
    };
}

macro_rules! conv {
    ($name:literal, $w:literal, $h:literal) => {
        ConvShader {
            name: $name,
            block: [$w, $h],
            fp16: spv!("conv_", $name, ".fp16"),
            fp32: Some(spv!("conv_", $name, ".fp32")),
        }
    };
    ($name:literal, $w:literal, $h:literal, fp16) => {
        ConvShader {
            name: $name,
            block: [$w, $h],
            fp16: spv!("conv_", $name, ".fp16"),
            fp32: None,
        }
    };
}

/// The first one is the default until a GPU has been measured.
pub const CONV: &[ConvShader] = &[
    conv!("4x2", 4, 2),
    conv!("2x2", 2, 2),
    conv!("4x1", 4, 1),
    conv!("4x4", 4, 4),
    conv!("4x2_packed", 4, 2, fp16),
    conv!("2x2_packed", 2, 2, fp16),
    conv!("4x1_packed", 4, 1, fp16),
    conv!("4x4_packed", 4, 4, fp16),
];

/// The same shader for 16-bit and for 32-bit floats.
pub type Pair = [&'static [u8]; 2];
pub const POINTWISE: Pair = [spv!("pointwise.fp16"), spv!("pointwise.fp32")];
pub const RESAMPLE: Pair = [spv!("resample.fp16"), spv!("resample.fp32")];
pub const LOAD_RGBA: Pair = [spv!("load_rgba.fp16"), spv!("load_rgba.fp32")];
pub const STORE_RGBA: Pair = [spv!("store_rgba.fp16"), spv!("store_rgba.fp32")];
pub const PEAK: Pair = [spv!("peak.fp16"), spv!("peak.fp32")];
