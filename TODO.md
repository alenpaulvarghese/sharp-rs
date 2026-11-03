# `sharp-rs` Project TODO & Roadmap

This document outlines all the remaining features required to bring `sharp-rs` up to feature parity with the core functionalities of Node's `sharp` library as defined in our initial project brief.

## Phase 2: Core Image Transformations (In Progress)
- `[ ]` **Crop**: Implement `crop(left, top, width, height)` using `vips_extract_area`.
- `[ ]` **Rotate**: Implement fixed-angle rotation using `vips_rot`.
- `[ ]` **Flip/Flop**: Implement vertical and horizontal mirroring.
- `[ ]` **Auto EXIF Rotation**: Read EXIF orientation and automatically rotate the image right-side up.

## Phase 3: Output Formatting & Terminals
- `[ ]` **Format Builders**: Implement builder methods to set output formats and quality (e.g., `.webp(quality)`, `.jpeg(quality)`, `.png()`).
- `[ ]` **Terminal `to_vec_async`**: Fully implement `vips_image_write_to_buffer` to return the actual encoded image bytes as a `Vec<u8>`.
- `[ ]` **Terminal `to_file_async`**: Implement `vips_image_write_to_file` to save the processed image directly to disk.

## Phase 4: Ergonomics & Web Integrations
- `[ ]` **Smart Defaults**: Set sensible default qualities and chroma subsampling settings so the user doesn't have to specify them manually.
- `[ ]` **Axum Integration**: Create an optional Cargo feature (`features = ["axum"]`) that provides Axum Extractors and Responses for instant image resizing in web microservices.
- `[ ]` **Benchmarks**: Create a robust `benches/` directory comparing memory consumption and speed against `image-rs`.

## Future / Advanced
- `[ ]` Streams (Piping Tokio `AsyncRead`/`AsyncWrite` streams directly into `libvips`).
- `[ ]` Switch `libvips-vendor-win64` to use `lovell/sharp-libvips` highly optimized binaries for production release.
