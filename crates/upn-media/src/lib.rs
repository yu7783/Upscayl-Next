//! Video processing without image files.
//!
//! `frames` runs the FFmpeg processes that decode to and encode from pipes,
//! `pipeline` moves the frames between them and the GPU so that they overlap.

pub mod error;
pub mod frames;
pub mod pipeline;

pub use error::{Error, Result};
