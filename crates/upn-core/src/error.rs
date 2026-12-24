//! The error of everything in the core. The text of `Failed` is what the page
//! shows.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The job was stopped. Nothing is reported to the page.
    Stopped,
    /// The engine cannot run this model; another runtime may.
    Unsupported(String),
    Failed(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn failed(message: impl Into<String>) -> Error {
        Error::Failed(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Stopped => write!(f, "stopped"),
            Error::Unsupported(what) => write!(f, "not supported by the engine: {what}"),
            Error::Failed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Error {
        Error::Failed(error.to_string())
    }
}

impl From<upn_engine::Error> for Error {
    fn from(error: upn_engine::Error) -> Error {
        use upn_engine::Error as Engine;
        match error {
            Engine::Stopped => Error::Stopped,
            Engine::Unsupported(what) => Error::Unsupported(what),
            Engine::OutOfMemory => Error::failed(crate::fallback::OUT_OF_MEMORY_MESSAGE),
            // The page shows its GPU hint for "Invalid GPU".
            Engine::NoVulkan(what) => Error::Failed(format!("Error: Invalid GPU Device ({what})")),
            other => Error::Failed(format!("Error: {other}")),
        }
    }
}
