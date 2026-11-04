//! High-performance image processing powered by [libvips](https://www.libvips.org/),
//! with an API modelled on Node's [`sharp`](https://sharp.pixelplumbing.com/).
//!
//! ```no_run
//! use sharp_rs::{Fit, Sharp};
//!
//! # #[cfg(feature = "tokio")]
//! # async fn example() -> sharp_rs::Result<()> {
//! let bytes = Sharp::from_path("input.jpg")
//!     .auto_orient()
//!     .resize(800, 600)
//!     .fit(Fit::Cover)
//!     .webp()
//!     .quality(80)
//!     .to_vec_async()
//!     .await?;
//! # Ok(())
//! # }
//! ```
//!
//! Builder methods only record what to do, and nothing happens until a terminal
//! method runs. Operations run in the order they're called. See [`Sharp`] for all of
//! them, and `examples/` in the repository for complete programs.
//!
//! # Processing uploads
//!
//! The defaults are meant to be safe for untrusted input, but services should still
//! lower [`limit_input_pixels`](Sharp::limit_input_pixels), as the default allows an
//! image to use over 1 GB. SVG is rejected unless you call
//! [`allow_svg`](Sharp::allow_svg), which isn't safe for untrusted input. Pipelines
//! can't be cancelled once they've started. Treat the text of [`SharpError::Vips`]
//! as something for your logs and not for clients.
//!
//! # Memory and concurrency
//!
//! At most [`set_max_pipelines`] images are processed at once, 4 by default, and this
//! is the main control over peak memory. Put [`rotate`](Sharp::rotate),
//! [`flip`](Sharp::flip) and [`auto_orient`](Sharp::auto_orient) after a resize where
//! you can, because they hold the image in memory. [`set_concurrency`] sets the number
//! of threads libvips uses per image.
//!
//! # Features
//!
//! - `bundled` (default): uses a pinned prebuilt libvips, downloading it if needed.
//! - `tokio` (default): adds the `*_async` terminal methods.

#![warn(missing_docs)]

mod error;
mod limits;
mod pipeline;
mod sharp;
mod vips;

pub use error::{Result, SharpError};
pub use limits::set_max_pipelines;
pub use sharp::{Angle, Color, FailOn, Fit, Format, Metadata, Sharp};
pub use vips::set_concurrency;
