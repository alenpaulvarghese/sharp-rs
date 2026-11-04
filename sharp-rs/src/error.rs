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
    /// The input is in a format that isn't accepted. SVG is only accepted after
    /// [`Sharp::allow_svg`](crate::Sharp::allow_svg).
    UnsupportedInput {
        /// The format's name, such as `svg`.
        format: String,
    },
    /// libvips failed.
    Vips {
        /// The operation that failed. This is always accurate. Pixels are computed
        /// on demand, so `process` covers decoding, resizing and encoding.
        operation: &'static str,
        /// libvips' description of the problem, for your logs. libvips keeps one
        /// error buffer per process, so when pipelines fail at the same moment this
        /// can include another pipeline's text, or be missing its details. Don't
        /// send it to clients, as it could describe another user's upload.
        message: String,
    },
    /// The input is wider or taller than any real image, which is how very small
    /// files make decoders allocate gigabytes.
    /// [`Sharp::limit_input_pixels`](crate::Sharp::limit_input_pixels)`(0)` allows it.
    InputDimensionsTooLarge {
        /// The input's width in pixels.
        width: u32,
        /// The input's height in pixels.
        height: u32,
        /// The largest width or height allowed.
        limit: u32,
    },
    /// The input has more channels than
    /// [`Sharp::limit_input_channels`](crate::Sharp::limit_input_channels) allows.
    TooManyChannels {
        /// The number of channels the input claims to have.
        channels: u32,
        /// The limit it exceeded.
        limit: u32,
    },
    /// The output would have more pixels than
    /// [`Sharp::limit_output_pixels`](crate::Sharp::limit_output_pixels) allows.
    OutputTooLarge {
        /// The number of pixels the pipeline would produce.
        pixels: u64,
        /// The limit it exceeded.
        limit: u64,
    },
    /// The input has more pixels than [`Sharp::limit_input_pixels`](crate::Sharp::limit_input_pixels) allows.
    InputTooLarge {
        /// The input's width multiplied by its height.
        pixels: u64,
        /// The limit it exceeded.
        limit: u64,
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
            Self::UnsupportedInput { format } if format == "svg" => {
                write!(
                    f,
                    "SVG input is disabled; only call allow_svg() for SVG you trust"
                )
            }
            Self::UnsupportedInput { format } => write!(f, "`{format}` input isn't supported"),
            Self::Vips { operation, message } => write!(f, "{operation} failed: {message}"),
            Self::InputDimensionsTooLarge {
                width,
                height,
                limit,
            } => {
                write!(
                    f,
                    "input is {width}x{height}, which exceeds the largest allowed side of {limit}"
                )
            }
            Self::TooManyChannels { channels, limit } => {
                write!(
                    f,
                    "input has {channels} channels, which exceeds the limit of {limit}"
                )
            }
            Self::OutputTooLarge { pixels, limit } => {
                write!(
                    f,
                    "output would have {pixels} pixels, which exceeds the limit of {limit}"
                )
            }
            Self::InputTooLarge { pixels, limit } => {
                write!(
                    f,
                    "input has {pixels} pixels, which exceeds the limit of {limit}"
                )
            }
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
