use std::fmt;
use std::path::PathBuf;

/// A specialized [`Result`](std::result::Result) for sharp-rs operations.
pub type Result<T> = std::result::Result<T, SharpError>;

/// Everything that can go wrong while running a pipeline.
#[derive(Debug)]
#[non_exhaustive]
pub enum SharpError {
    /// A builder argument was rejected before any image work started.
    InvalidArgument(String),
    /// libvips failed.
    Vips {
        /// The operation that failed, such as `resize`. This is always accurate.
        operation: &'static str,
        /// libvips' description of the problem. libvips keeps one error buffer
        /// per process, so when pipelines fail at the same moment this can
        /// include another pipeline's text, or be missing its details.
        message: String,
    },
    /// A file couldn't be read or written.
    Io {
        /// The file involved.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The background task running an async terminal method panicked or was cancelled.
    #[cfg(feature = "tokio")]
    TaskFailed(String),
}

impl fmt::Display for SharpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(message) => write!(f, "invalid argument: {message}"),
            Self::Vips { operation, message } => write!(f, "{operation} failed: {message}"),
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            #[cfg(feature = "tokio")]
            Self::TaskFailed(message) => write!(f, "background task failed: {message}"),
        }
    }
}

impl std::error::Error for SharpError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
