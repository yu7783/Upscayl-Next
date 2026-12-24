use std::fmt;
use std::path::PathBuf;
use std::process::ExitStatus;

/// Which of the two FFmpeg processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Decoder,
    Encoder,
}

#[derive(Debug)]
pub enum Error {
    /// The program could not be started.
    Start {
        program: PathBuf,
        error: std::io::Error,
    },
    /// FFmpeg failed, or stopped before all frames were through. `log` is the
    /// end of what it wrote to stderr.
    Ffmpeg {
        role: Role,
        status: ExitStatus,
        log: String,
    },
    /// The decoder ended successfully in the middle of a frame, which means
    /// that the frame size does not fit its arguments.
    PartialFrame {
        got: usize,
        size: usize,
    },
    Engine(upn_engine::Error),
    Io(std::io::Error),
    /// The caller asked to stop.
    Stopped,
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Start { program, error } => {
                write!(f, "cannot start {}: {error}", program.display())
            }
            Error::Ffmpeg { role, status, log } => {
                let role = match role {
                    Role::Decoder => "decoder",
                    Role::Encoder => "encoder",
                };
                if status.success() {
                    write!(f, "the FFmpeg {role} stopped early")?;
                } else {
                    write!(f, "the FFmpeg {role} failed ({status})")?;
                }
                if !log.is_empty() {
                    write!(f, ":\n{log}")?;
                }
                Ok(())
            }
            Error::PartialFrame { got, size } => {
                write!(f, "the video ended inside a frame ({got} of {size} bytes)")
            }
            Error::Engine(error) => write!(f, "{error}"),
            Error::Io(error) => write!(f, "{error}"),
            Error::Stopped => write!(f, "stopped"),
        }
    }
}

impl std::error::Error for Error {}

impl From<upn_engine::Error> for Error {
    fn from(error: upn_engine::Error) -> Self {
        match error {
            upn_engine::Error::Stopped => Error::Stopped,
            other => Error::Engine(other),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Io(error)
    }
}
