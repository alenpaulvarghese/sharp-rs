# sharp-rs

[![Crates.io](https://img.shields.io/crates/v/sharp-rs.svg)](https://crates.io/crates/sharp-rs)
[![Docs.rs](https://docs.rs/sharp-rs/badge.svg)](https://docs.rs/sharp-rs)
[![CI](https://github.com/alenpaulvarghese/sharp-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/alenpaulvarghese/sharp-rs/actions/workflows/ci.yml)
[![License](https://img.shields.io/crates/l/sharp-rs.svg)](LICENSE)

High-performance image processing for Rust, powered by [libvips](https://www.libvips.org/).

```rust
use sharp_rs::{Fit, Sharp};

let bytes = Sharp::from_path("input.jpg")
    .auto_orient()
    .resize(800, 600)
    .fit(Fit::Cover)
    .webp()
    .quality(80)
    .to_vec_async()
    .await?;
```

## Features

| | |
| :--- | :--- |
| Input | `from_path`, `from_bytes`, `from_reader`, `from_async_reader`: JPEG, PNG, WebP, AVIF, GIF, TIFF, and SVG with `allow_svg` |
| Output | `jpeg`, `png`, `webp`, `avif`, `gif`, `format`, with `quality` and `animated` |
| Resize | `resize`, `resize_width`, `resize_height`, `fit`, `background`, `without_enlargement` |
| Transform | `extract`, `rotate`, `rotate_angle`, `flip`, `flop`, `auto_orient`, `grayscale`, `blur`, `sharpen`, `negate`, `trim`, `extend`, `flatten`, `modulate` |
| Composite | `composite` with `Overlay`, `Gravity`, `BlendMode`, and `opacity` |
| Metadata | `keep_metadata`, `with_exif` |
| Safety | `limit_input_pixels`, `limit_input_channels`, `limit_output_pixels`, `fail_on`, `allow_svg`, `timeout` |
| Run | `to_vec`, `to_writer`, `to_file`, `metadata`, and `*_async` / `to_async_writer` on Tokio |

Output keeps sharp's defaults: 8-bit sRGB with metadata stripped, and the same encoder settings.

### Streaming I/O & cancellation

Stream directly from `Read`/`AsyncRead` to `Write`/`AsyncWrite` without buffering the whole output in memory, and set a `timeout` (or drop a running async future) to abort `libvips` cooperatively:

```rust
use sharp_rs::{Fit, Sharp};
use std::time::Duration;

Sharp::from_async_reader(request_body)
    .limit_input_pixels(40_000_000)
    .auto_orient()
    .resize(1600, 1600)
    .fit(Fit::Inside)
    .timeout(Duration::from_secs(5))
    .webp()
    .to_async_writer(response_writer)
    .await?;
```

More runnable examples live in [`sharp-rs/examples/`](sharp-rs/examples) (`thumbnail`, `upload`, `srcset`, `streaming`, `cancellation`, `watermark`).

### Differences from sharp

- **Operations run in the order you call them**, apart from `auto_orient`, which always runs first. In sharp, `flip` and `flop` always happen before rotation, so `.rotate(90).flip()` gives a different image. Call `.flip().rotate(Angle::D90)` for sharp's result.
- **Rotating before a resize still decodes at reduced size.** sharp decodes at full size in that case. Dimensions are the same and this uses far less memory, but pixels differ: usually by a mean of under 2 out of 255 for JPEG, and up to about 7 for WebP on noisy images.
- **`auto_orient` turns the image before a resize**, where sharp resizes first for orientations 5-8. Dimensions are the same, and pixels differ by a mean of under 0.5 out of 255.
- **SVG is off by default, and only known formats are accepted.** Pipelines are limited to 64 operations, and inputs to 65535 pixels on a side. See [Untrusted input](#untrusted-input).
- `rotate` takes 90, 180 or 270 degrees; use `rotate_angle` for arbitrary angles.
- Without an output format, `to_vec` keeps the input format only for JPEG, PNG, WebP and AVIF, and returns an error for the others.

## Memory

Peak memory and time for a 24-megapixel image on an Apple Silicon Mac, median of 5 runs. See [`bench/`](bench/README.md) for all the results, including Linux, and how to read them fairly.

| | sharp-rs | [image-rs](https://github.com/image-rs/image) | Node sharp |
| :--- | ---: | ---: | ---: |
| JPEG to 800 px JPEG | 35 MB, 0.07 s | 137 MB, 0.23 s | 83 MB, 0.07 s |
| WebP to 800 px JPEG | 31 MB, 0.33 s | 181 MB, 0.78 s | 79 MB, 0.33 s |
| PNG to 800 px JPEG | 73 MB, 0.24 s | 130 MB, 0.30 s | 121 MB, 0.26 s |
| 64 JPEG thumbnails at once | 111 MB, 1.07 s | 520 MB, 4.54 s | 197 MB, 1.25 s |
| PNG to full-size JPEG | 181 MB, 0.25 s | 157 MB, 0.40 s | 226 MB, 0.25 s |

Node's figures include about 60 MB for the runtime. image-rs JPEGs are about 70% larger at the same quality number, so its output isn't directly comparable.

Most of this comes from decoding at a reduced size, which works for JPEG, WebP and SVG when the resize comes before any `extract`, and from reading pixels top to bottom instead of holding the whole image. Operations that need random access (`rotate`, `flip`, `auto_orient`) hold the image in memory, so put them after a `resize` where you can.

Three settings control memory further:

- **`set_max_pipelines(n)`** limits how many images are processed at once, and others wait their turn. The default is 4. This is the main lever: at 64 concurrent requests, 1 uses about 40 MB, 4 about 110 MB and 16 about 360 MB, while throughput stops improving at around 8.
- **`set_concurrency(n)`** sets libvips' threads per pipeline. The default is the number of cores, or 1 on Linux with glibc, which fragments memory with more threads. Large upscales and CMYK conversion run two to three times faster with 4 threads.
- **`limit_input_pixels(n)`** rejects oversized images from their header, before decoding. The default is 16383 x 16383, the same as sharp.

On Linux with glibc, sharp-rs also returns freed memory to the system after each pipeline. In a mixed server load this held about 150 MB instead of about 1 GB, with no measurable slowdown.

## Untrusted input

The defaults are meant to be safe for user uploads, but set limits that suit your service:

```rust
let bytes = Sharp::from_bytes(upload)
    .limit_input_pixels(40_000_000) // the default allows over 1 GB per image
    .auto_orient()
    .resize(1600, 1600)
    .fit(Fit::Inside)
    .webp()
    .to_vec_async()
    .await?;
```

- **Leave SVG off.** A few kilobytes of SVG can crash the whole process with deeply nested references, or occupy a thread for minutes, and this can't be prevented from here. Only call `allow_svg` for SVG you trust. Node's sharp has the same problem but accepts SVG by default.
- **Lower `limit_input_pixels`.** The default matches sharp, but a 600 byte progressive JPEG within it can use 500 MB, and rotating a large 16-bit PNG can use well over 1 GB.
- **Use `timeout()` for untrusted uploads.** Pipelines abort cooperatively via `vips_image_set_kill` when a timeout elapses or a running async future (`to_vec_async`, `to_file_async`, `to_async_writer`) is dropped.
- **Error messages are for your logs, and best-effort under load.** libvips has one error buffer per process, so at 8 concurrent failing pipelines about a third of messages lost some text or included another pipeline's. Don't send them to clients, as they could describe another user's upload. Whether a pipeline failed and which operation failed are always correct.
- **`fail_on` doesn't catch all damage when shrinking on load.** libvips can miss damage in a JPEG decoded at reduced size, and Node's sharp behaves the same way on the same files.

## Installation

```toml
[dependencies]
sharp-rs = "0.3"
```

`cargo build` doesn't need libvips installed. It looks for libvips in this order:

1. **`LIBVIPS_DIR`**: a directory holding the shared library (or its parent, with a `lib/` folder).
2. **The `bundled` feature** (on by default): downloads a checksum-pinned prebuilt libvips 8.18.7, the same binaries Node's `sharp` uses. This is the version that sharp-rs is tested and fuzzed against, so it's used even if libvips is installed on the machine.
3. **`pkg-config`**: a system install of libvips 8.15 or newer, used with `default-features = false` or on a target with no prebuilt. Format support depends on how it was built; on Debian and Ubuntu, AVIF also needs `libheif-plugin-aomenc` and `libheif-plugin-dav1d`.

| Prebuilt targets | |
| :--- | :--- |
| macOS | `aarch64-apple-darwin`, `x86_64-apple-darwin` |
| Linux (glibc) | `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu`, `armv7-unknown-linux-gnueabihf`, `riscv64gc-unknown-linux-gnu`, `powerpc64le-unknown-linux-gnu`, `s390x-unknown-linux-gnu` |
| Linux (musl) | `aarch64-unknown-linux-musl`, `x86_64-unknown-linux-musl` |
| Windows | `aarch64-pc-windows-msvc`, `x86_64-pc-windows-msvc`, `i686-pc-windows-msvc` |

musl builds must opt out of static linking, because libvips is a shared library:
`RUSTFLAGS="-C target-feature=-crt-static"`.

## Deployment

`cargo run` and `cargo test` find the bundled library automatically. A binary you run directly needs to find it too, so ship the library next to it. Cargo copies it to `target/<profile>/`.

On Linux and macOS, also add this to your application's `build.rs`, because a dependency can't set this flag for you:

```rust
fn main() {
    // Linux: use `$ORIGIN`. macOS: use `@executable_path`.
    println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
}
```

On Windows, keeping `libvips-42.dll` next to the `.exe` is enough.

```dockerfile
COPY target/release/app target/release/libvips-cpp.so.8.18.7 /app/
```

On Linux the library also needs `libstdc++` at runtime. Most glibc images include it; on Alpine, run `apk add libstdc++`.

## Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md), and [`DESIGN.md`](DESIGN.md) for how it works and why.

## License

sharp-rs is Apache-2.0. The prebuilt libvips it downloads is LGPL-3.0-or-later and is loaded as a separate shared library; if you distribute it, include its license and let users replace it.
