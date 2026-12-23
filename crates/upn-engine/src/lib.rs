//! Vulkan inference engine for super-resolution models.
//!
//! `ncnn` reads the model files, `graph` merges their layers into few passes,
//! `runner` plans the memory and runs the passes, `upscale` works on images.

mod cache_file;
pub mod error;
pub mod gpu;
pub mod graph;
pub mod measure;
pub mod ncnn;
pub mod runner;
mod shaders;
pub mod synthetic;
pub mod upscale;

pub use error::{Error, Result};
