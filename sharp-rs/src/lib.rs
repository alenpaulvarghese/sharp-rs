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
//! # Features
//!
//! - `bundled` (default): downloads a prebuilt libvips when no system install is found.
//! - `tokio` (default): adds the `*_async` terminal methods.

#![warn(missing_docs)]

mod error;
mod limits;
mod pipeline;
mod sharp;
mod vips;

pub use error::{Result, SharpError};
pub use limits::set_max_pipelines;
pub use vips::set_concurrency;
pub use sharp::{Angle, Color, FailOn, Fit, Format, Metadata, Sharp};
