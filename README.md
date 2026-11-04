# sharp-rs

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
| Input | `from_path`, `from_bytes`: JPEG, PNG, WebP, AVIF, GIF, TIFF, SVG |
| Output | `jpeg`, `png`, `webp`, `avif`, `format`, with `quality` |
| Resize | `resize`, `resize_width`, `resize_height`, `fit`, `background`, `without_enlargement` |
| Transform | `extract`, `rotate`, `flip`, `flop`, `auto_orient` |
| Run | `to_vec`, `to_file`, `metadata`, and `*_async` versions on Tokio |

Output keeps sharp's defaults: 8-bit sRGB with metadata stripped, and the same encoder settings.

### Differences from sharp

- **Operations run in the order you call them**, apart from `auto_orient`, which always runs first. In sharp, `flip` and `flop` always happen before rotation, so `.rotate(90).flip()` gives a different image. Call `.flip().rotate(Angle::D90)` for sharp's result.
- `rotate` takes 90, 180 or 270 degrees.
- Without an output format, `to_vec` keeps the input format only for JPEG, PNG, WebP and AVIF, and returns an error for the others.

## Installation

sharp-rs isn't on crates.io yet, so depend on it from Git:

```toml
[dependencies]
sharp-rs = { git = "https://github.com/alenpaulvarghese/sharp-rs" }
```

`cargo build` doesn't need libvips installed. It looks for libvips in this order:

1. **`LIBVIPS_DIR`**: a directory holding the shared library (or its parent, with a `lib/` folder).
2. **`pkg-config`**: a system install of libvips 8.15 or newer. Format support depends on how it was built; on Debian and Ubuntu, AVIF also needs `libheif-plugin-aomenc` and `libheif-plugin-dav1d`.
3. **The `bundled` feature** (on by default): downloads a checksum-pinned prebuilt libvips 8.18.7, the same binaries Node's `sharp` uses. To forbid downloads, use `default-features = false`.

| Prebuilt targets | |
| :--- | :--- |
| macOS | `aarch64-apple-darwin`, `x86_64-apple-darwin` |
| Linux (glibc) | `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu` |
| Linux (musl) | `aarch64-unknown-linux-musl`, `x86_64-unknown-linux-musl` |
| Windows | `aarch64-pc-windows-msvc`, `x86_64-pc-windows-msvc` |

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

## License

sharp-rs is Apache-2.0. The prebuilt libvips it downloads is LGPL-3.0-or-later and is loaded as a separate shared library; if you distribute it, include its license and let users replace it.
