# Changelog

All notable changes to `sharp-rs` and `sharp-rs-sys` are documented in this file.

## [0.4.0] - 2026-12-04

### Added

- `sharp-rs`: Arbitrary rotation (`Sharp::rotate_angle`), common photo operations (`Sharp::trim`, `Sharp::extend`, `Sharp::flatten`, `Sharp::modulate`), animated GIF/WebP support (`Sharp::animated`), and `Format::Gif` / `Sharp::gif`.
- `sharp-rs-sys`: Bumped bundled `@img/sharp-libvips-*` to `1.3.5` and added prebuilt targets for `armv7-unknown-linux-gnueabihf`, `riscv64gc-unknown-linux-gnu`, `powerpc64le-unknown-linux-gnu`, `s390x-unknown-linux-gnu`, and `i686-pc-windows-msvc`.
- `sharp-rs-sys`: FFI bindings for `vips_rotate`, `vips_find_trim`, `vips_flatten`, `vips_linear`, `vips_image_get_page_height`, `vips_image_set_int`, and `VIPS_INTERPRETATION_LCH`.

## [0.3.0] - 2026-11-30

### Added

- `sharp-rs`: Cooperative pipeline cancellation and timeouts via `Sharp::timeout(Duration)`, `SharpError::TimedOut`, `SharpError::Cancelled`, and automatic cancellation when dropping running `to_vec_async`, `to_file_async`, or `to_async_writer` futures.
- `sharp-rs`: Streaming I/O via `Sharp::from_reader`, `Sharp::to_writer`, `Sharp::from_async_reader`, `Sharp::to_async_writer`, and `SharpError::StreamIo`.
- `sharp-rs-sys`: FFI bindings for `vips_image_set_kill`, `vips_image_iskilled`, `vips_image_set_progress`, `vips_source_custom_new`, `vips_target_custom_new`, `vips_image_write_to_target`, and `g_signal_connect_data`.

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
