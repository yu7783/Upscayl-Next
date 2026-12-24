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
    /// The driver was reset or the GPU was removed. The text says at which
    /// piece of work it was noticed, and is empty if that is unknown.
    DeviceLost(String),
    /// The GPU did not finish in time and may still be working. The text is as
    /// for `DeviceLost`.
    Timeout(String),
    /// The caller asked to stop.
    Stopped,
    NoVulkan(String),
    Vulkan(ash::vk::Result),
    Io(std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Nothing more should be sent to the GPU after such an error.
    pub fn is_gpu_failure(&self) -> bool {
        matches!(
            self,
            Error::DeviceLost(_) | Error::Timeout(_) | Error::Vulkan(_) | Error::NoVulkan(_)
        )
    }

    /// The work at which a reset or a timeout was noticed, if known. It did not
    /// necessarily cause it: earlier work may still have been running.
    pub fn place(&self) -> Option<&str> {
        match self {
            Error::DeviceLost(place) | Error::Timeout(place) if !place.is_empty() => Some(place),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let noticed = |f: &mut fmt::Formatter| match self.place() {
            Some(place) => write!(f, " (noticed at {place})"),
            None => Ok(()),
        };
        match self {
            Error::Unsupported(what) => write!(f, "not supported by the engine: {what}"),
            Error::InvalidModel(what) => write!(f, "the model is damaged: {what}"),
            Error::OutOfMemory => write!(f, "the GPU ran out of memory"),
            Error::DeviceLost(_) => {
                write!(f, "the GPU driver was reset")?;
                noticed(f)
            }
            Error::Timeout(_) => {
                write!(f, "the GPU did not finish in time")?;
                noticed(f)
            }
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
            R::ERROR_DEVICE_LOST => Error::DeviceLost(String::new()),
            other => Error::Vulkan(other),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Io(error)
    }
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::*;

    #[test]
    fn says_what_failed_and_where() {
        let lost = Error::DeviceLost("pass 3 of 12".into());
        assert_eq!(lost.place(), Some("pass 3 of 12"));
        assert_eq!(
            lost.to_string(),
            "the GPU driver was reset (noticed at pass 3 of 12)"
        );
        let timeout = Error::Timeout("loading a tile".into());
        assert_eq!(timeout.place(), Some("loading a tile"));
        assert_eq!(
            timeout.to_string(),
            "the GPU did not finish in time (noticed at loading a tile)"
        );
        let unknown = Error::from(vk::Result::ERROR_DEVICE_LOST);
        assert!(matches!(&unknown, Error::DeviceLost(place) if place.is_empty()));
        assert_eq!(unknown.place(), None);
        assert_eq!(unknown.to_string(), "the GPU driver was reset");
        assert_eq!(
            Error::Timeout(String::new()).to_string(),
            "the GPU did not finish in time"
        );
    }

    #[test]
    fn knows_when_to_leave_the_gpu_alone() {
        for error in [
            Error::DeviceLost(String::new()),
            Error::Timeout(String::new()),
            Error::Vulkan(vk::Result::ERROR_UNKNOWN),
            Error::NoVulkan(String::new()),
        ] {
            assert!(error.is_gpu_failure(), "{error:?}");
        }
        for error in [
            Error::OutOfMemory,
            Error::Unsupported(String::new()),
            Error::InvalidModel(String::new()),
            Error::Stopped,
            Error::Io(std::io::ErrorKind::Other.into()),
        ] {
            assert!(!error.is_gpu_failure(), "{error:?}");
            assert_eq!(error.place(), None);
        }
    }
}
