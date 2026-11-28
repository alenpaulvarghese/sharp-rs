//! Error types returned by image pipelines.

use std::fmt;
use std::path::PathBuf;

/// A specialized [`Result`](std::result::Result) type for `sharp-rs` operations.
pub type Result<T> = std::result::Result<T, SharpError>;

/// Errors returned when validating, decoding, transforming, or encoding an image.
#[derive(Debug)]
#[non_exhaustive]
pub enum SharpError {
    /// A builder argument or output configuration was rejected before image work ran.
    InvalidArgument(String),
    /// The input format is not accepted; SVG requires [`Sharp::allow_svg`](crate::Sharp::allow_svg).
    UnsupportedInput {
        /// The detected format name, such as `svg` or `pdf`.
        format: String,
    },
    /// The underlying `libvips` engine reported a failure.
    Vips {
        /// The stage that failed, such as `init`, `open`, `load`, or `process`.
        operation: &'static str,
        /// Diagnostic text from `libvips` for server logs, not end users.
        ///
        /// `libvips` shares one error buffer across the process, so concurrent
        /// failures can omit details or include text from another pipeline.
        message: String,
    },
    /// An input dimension exceeded the maximum allowed side length.
    ///
    /// [`Sharp::limit_input_pixels`](crate::Sharp::limit_input_pixels)`(0)` disables this check.
    InputDimensionsTooLarge {
        /// The input width in pixels.
        width: u32,
        /// The input height in pixels.
        height: u32,
        /// The largest side length allowed.
        limit: u32,
    },
    /// The input contains more channels than [`Sharp::limit_input_channels`](crate::Sharp::limit_input_channels) allows.
    TooManyChannels {
        /// The number of channels reported in the input header.
        channels: u32,
        /// The configured channel limit.
        limit: u32,
    },
    /// A resize operation would produce more pixels than [`Sharp::limit_output_pixels`](crate::Sharp::limit_output_pixels) allows.
    OutputTooLarge {
        /// The pixel count the pipeline would produce.
        pixels: u64,
        /// The configured output pixel limit.
        limit: u64,
    },
    /// The input pixel count exceeds [`Sharp::limit_input_pixels`](crate::Sharp::limit_input_pixels).
    InputTooLarge {
        /// The input width multiplied by its height.
        pixels: u64,
        /// The configured input pixel limit.
        limit: u64,
    },
    /// Reading an input file or writing an output file failed.
    Io {
        /// The file path involved in the operation.
        path: PathBuf,
        /// The underlying I/O error.
        source: std::io::Error,
    },
    /// The pipeline was cancelled before it finished (for example, when its async future was dropped).
    Cancelled,
    /// The pipeline exceeded the duration configured with [`Sharp::timeout`](crate::Sharp::timeout).
    TimedOut,
    /// Reading from a custom input stream or writing to a custom output stream failed.
    StreamIo(std::io::Error),
    /// The Tokio blocking task running an async terminal method panicked or was cancelled.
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
            Self::Cancelled => write!(f, "pipeline was cancelled"),
            Self::TimedOut => write!(f, "pipeline timed out"),
            Self::StreamIo(source) => write!(f, "stream I/O error: {source}"),
            #[cfg(feature = "tokio")]
            Self::TaskFailed(message) => write!(f, "background task failed: {message}"),
        }
    }
}

impl std::error::Error for SharpError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } | Self::StreamIo(source) => Some(source),
            _ => None,
        }
    }
}
