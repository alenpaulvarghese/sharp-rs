# `sharp-rs` Project TODO & Roadmap

What's left to do. See `DESIGN.md` for what's been built and why.

## Web Integrations

- `[ ]` **Axum Integration**: an optional `axum` feature with extractors and responses for image resizing in web services.

## Future / Advanced

- `[x]` Streams (Piping Tokio `AsyncRead`/`AsyncWrite` and `std::io::Read`/`Write` streams directly into `libvips`).
- `[x]` Cancellation or timeouts for running pipelines (`vips_image_set_kill`).
- `[x]` Arbitrary rotation angles and animated GIF/WebP output.
