# Changelog

All notable changes to `sharp-rs` and `sharp-rs-sys` are documented in this file.

## [0.2.0] - 2026-11-28

### Added

- `sharp-rs`: Image compositing via `Sharp::composite`, `Overlay`, `Gravity`, `BlendMode`, and `Overlay::opacity`.
- `sharp-rs`: Metadata preservation via `Sharp::keep_metadata` and custom EXIF tags via `Sharp::with_exif`.
- `sharp-rs`: Common transforms: `Sharp::grayscale`, `Sharp::blur`, `Sharp::sharpen`, and `Sharp::negate`.
- `sharp-rs-sys`: FFI bindings for `vips_gaussblur`, `vips_sharpen`, `vips_invert`, `vips_composite2`, `vips_image_set_string`, `vips_extract_band`, `vips_bandjoin2`, `vips_linear1`, `VIPS_INTERPRETATION_B_W`, and `VIPS_BLEND_MODE_*`.
- Repo: Added `SECURITY.md` with vulnerability reporting and untrusted-input threat model.

## [0.1.0] - 2026-11-28

### Added

- `sharp-rs`: Lazy `Sharp` pipeline builder supporting `from_path`, `from_bytes`, `resize`, `resize_width`, `resize_height`, `fit`, `background`, `without_enlargement`, `extract`, `rotate`, `flip`, `flop`, `auto_orient`, `format`, `jpeg`, `png`, `webp`, `avif`, `quality`, `metadata`, `to_vec`, and atomic `to_file`.
- `sharp-rs`: Input/output safety limits (`limit_input_pixels`, `limit_input_channels`, `limit_output_pixels`, `fail_on`, `allow_svg`) and process-wide concurrency controls (`set_max_pipelines`, `set_concurrency`).
- `sharp-rs`: Optional `tokio` feature enabling `metadata_async`, `to_vec_async`, and `to_file_async` on Tokio's blocking pool.
- `sharp-rs-sys`: Raw `libvips` FFI bindings with `LIBVIPS_DIR`, checksum-pinned `bundled` prebuilt download (default), and `pkg-config` (`vips >= 8.15`) discovery.
