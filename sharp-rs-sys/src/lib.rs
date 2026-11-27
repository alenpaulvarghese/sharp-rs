//! Raw FFI bindings to `libvips` and GLib helpers used by `sharp-rs`.
//!
//! This crate exposes the subset of `libvips` C functions, opaque types, and
//! constants required by [`sharp-rs`](https://crates.io/crates/sharp-rs).
//! Prefer `sharp-rs` unless you need direct access to raw `libvips` pointers.
//!
//! # Locating `libvips`
//!
//! The build script searches for `libvips` in the following order:
//!
//! 1. `LIBVIPS_DIR`: a directory containing the `libvips` shared library (or a
//!    `lib/` subdirectory).
//! 2. The `bundled` feature (enabled by default): downloads and verifies a
//!    checksum-pinned prebuilt `libvips` 8.18.7 binary for supported targets.
//! 3. `pkg-config`: a system installation of `vips >= 8.15`.
//!
//! On `*-musl` targets with `bundled` enabled, build with
//! `RUSTFLAGS="-C target-feature=-crt-static"` so the binary can load the shared
//! library. When `DOCS_RS` is set in the environment, native linking is skipped.
//!
//! # Safety
//!
//! Every `extern "C"` function in this crate is `unsafe` and wraps a C symbol
//! directly. Callers must initialize `libvips` with [`vips_init`] before
//! invoking image operations, uphold C pointer validity and nullability rules,
//! terminate variadic `...` argument lists with a null pointer sentinel, and
//! release returned objects with [`g_object_unref`], [`vips_area_unref`], or
//! [`g_free`] as required by `libvips`.
//!
//! # Examples
//!
//! ```
//! use std::ffi::CString;
//! use sharp_rs_sys::{vips_init, vips_version};
//!
//! # fn main() -> Result<(), std::ffi::NulError> {
//! let app_name = CString::new("example")?;
//! unsafe {
//!     assert_eq!(vips_init(app_name.as_ptr()), 0);
//!     assert!(vips_version(0) >= 8);
//! }
//! # Ok(())
//! # }
//! ```

#![allow(non_upper_case_globals)]
#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(dead_code)]

include!("bindings.rs");
