//! High-performance image processing powered by [libvips](https://www.libvips.org/),
//! with an API modelled on Node's [`sharp`](https://sharp.pixelplumbing.com/).
//!
//! # Examples
//!
//! ```
//! use sharp_rs::{Fit, Sharp};
//!
//! # fn main() -> sharp_rs::Result<()> {
//! # let input_bytes: &[u8] = &[
//! #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
//! #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
//! #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
//! #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
//! # ];
//! let output = Sharp::from_bytes(input_bytes)
//!     .auto_orient()
//!     .resize(2, 2)
//!     .fit(Fit::Cover)
//!     .webp()
//!     .quality(80)
//!     .to_vec()?;
//!
//! assert_eq!(&output[8..12], b"WEBP");
//! # Ok(())
//! # }
//! ```
//!
//! [`Sharp`] builder methods only record operations; nothing is read or decoded
//! until a terminal method such as [`Sharp::to_vec`], [`Sharp::to_file`],
//! [`Sharp::to_writer`], or [`Sharp::metadata`] runs (or their `*_async` /
//! [`Sharp::to_async_writer`] counterparts when the `tokio` feature is
//! enabled). Operations run in the order they are called, except
//! [`Sharp::auto_orient`], which always runs first. Output images are encoded as
//! 8-bit sRGB with metadata stripped.
//!
//! # Processing untrusted uploads
//!
//! The defaults are chosen for untrusted input, though services accepting user
//! uploads should still lower [`Sharp::limit_input_pixels`] because the
//! default (`16383 * 16383`) permits decoders to allocate over 1 GB for large
//! inputs. SVG input is rejected unless [`Sharp::allow_svg`] is called and
//! should never be enabled for untrusted uploads.
//!
//! Only JPEG, PNG, WebP, AVIF/HEIF, GIF, and TIFF are accepted by default.
//! Use [`Sharp::timeout`] to bound how long a pipeline may run, or drop an
//! in-flight `*_async` future to request cancellation via `libvips`. Treat the
//! text in [`SharpError::Vips`] as diagnostic output for logs rather than
//! client-facing messages, because `libvips` shares a single error buffer across
//! the process.
//!
//! # Memory and concurrency
//!
//! At most [`set_max_pipelines`] images are processed concurrently across the
//! process (4 by default, or the CPU core count if lower), which is the primary
//! control over peak memory. Call [`Sharp::rotate`], [`Sharp::flip`], and
//! [`Sharp::auto_orient`] after resizing where possible, as random-access
//! operations materialize the working image in memory. [`set_concurrency`]
//! controls how many `libvips` worker threads each pipeline uses.
//!
//! # Crate features and linking
//!
//! - `bundled` (default): links against a checksum-pinned prebuilt `libvips`
//!   downloaded at build time.
//! - `tokio` (default): enables [`Sharp::from_async_reader`],
//!   [`Sharp::metadata_async`], [`Sharp::to_vec_async`],
//!   [`Sharp::to_file_async`], and [`Sharp::to_async_writer`].
//!
//! When `bundled` is disabled or the target has no prebuilt, the build searches
//! `LIBVIPS_DIR` and then `pkg-config` for `vips >= 8.15`.

#![warn(missing_docs)]

mod error;
mod limits;
mod pipeline;
mod sharp;
mod vips;

pub use error::{Result, SharpError};
pub use limits::set_max_pipelines;
pub use sharp::{Angle, BlendMode, Color, FailOn, Fit, Format, Gravity, Metadata, Overlay, Sharp};
pub use vips::set_concurrency;
