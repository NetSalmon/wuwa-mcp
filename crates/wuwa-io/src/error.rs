use thiserror::Error;

/// Unified error type for `wuwa-io` sources and sinks.
#[derive(Debug, Error)]
pub enum IoError {
    #[error("target window or source not found: {0}")]
    NotFound(String),

    #[error("source or sink is not ready: {0}")]
    NotReady(String),

    #[error("operation not supported on this platform or backend: {0}")]
    Unsupported(String),

    #[error("invalid argument or coordinate: {0}")]
    InvalidArgument(String),

    #[error("capture failed: {0}")]
    CaptureFailed(String),

    #[error("input injection failed: {0}")]
    InputFailed(String),

    #[error("end of stream reached")]
    EndOfStream,

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, IoError>;
