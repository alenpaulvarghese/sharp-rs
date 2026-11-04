# `sharp-rs` Project TODO & Roadmap

This document outlines all the remaining features required to bring `sharp-rs` up to feature parity with the core functionalities of Node's `sharp` library as defined in our initial project brief.

## Phase 4: Ergonomics & Web Integrations
- `[ ]` **Axum Integration**: Create an optional Cargo feature (`features = ["axum"]`) that provides Axum Extractors and Responses for instant image resizing in web microservices.
- `[ ]` **Benchmarks**: Create a robust `benches/` directory comparing memory consumption and speed against `image-rs`.

## Future / Advanced
- `[ ]` Streams (Piping Tokio `AsyncRead`/`AsyncWrite` streams directly into `libvips`).
- `[ ]` Cancellation or timeouts for running pipelines (`vips_image_set_kill`).
