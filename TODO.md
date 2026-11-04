# `sharp-rs` Project TODO & Roadmap

What's left to do. See `DESIGN.md` for what's been built and why.

## Before Publishing

- `[ ]` Push and get CI passing, especially Windows, which has only been compile-checked.
- `[ ]` Publish `sharp-rs-sys`, then `sharp-rs`, and update the README's install instructions.

## Web Integrations

- `[ ]` **Axum Integration**: an optional `axum` feature with extractors and responses for image resizing in web services.

## Future / Advanced

- `[ ]` Streams (Piping Tokio `AsyncRead`/`AsyncWrite` streams directly into `libvips`).
- `[ ]` Cancellation or timeouts for running pipelines (`vips_image_set_kill`).
- `[ ]` Metadata in output (`keep`), arbitrary rotation angles and animated output.
