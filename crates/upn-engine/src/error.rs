use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// The model needs something this engine does not implement. The caller can
    /// fall back to another runtime.
    Unsupported(String),
    /// The model files are damaged.
    InvalidModel(String),
    /// The GPU has not enough memory; smaller tiles may help.
    OutOfMemory,
    /// The driver was reset or the GPU was removed.
    DeviceLost,
    /// The caller asked to stop.
    Stopped,
    NoVulkan(String),
    Vulkan(ash::vk::Result),
    Io(std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Unsupported(what) => write!(f, "not supported by the engine: {what}"),
            Error::InvalidModel(what) => write!(f, "the model is damaged: {what}"),
            Error::OutOfMemory => write!(f, "the GPU ran out of memory"),
            Error::DeviceLost => write!(f, "the GPU driver stopped responding"),
            Error::Stopped => write!(f, "stopped"),
            Error::NoVulkan(what) => write!(f, "Vulkan is not available: {what}"),
            Error::Vulkan(code) => write!(f, "Vulkan error: {code}"),
            Error::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<ash::vk::Result> for Error {
    fn from(code: ash::vk::Result) -> Self {
        use ash::vk::Result as R;
        match code {
            R::ERROR_OUT_OF_DEVICE_MEMORY | R::ERROR_OUT_OF_HOST_MEMORY => Error::OutOfMemory,
            R::ERROR_DEVICE_LOST => Error::DeviceLost,
            other => Error::Vulkan(other),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Io(error)
    }
}
