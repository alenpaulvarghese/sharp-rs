# sharp-rs

High-performance image processing for Rust, powered by [libvips](https://www.libvips.org/).

```rust
use sharp_rs::Sharp;

let bytes = Sharp::from_path("input.jpg")
    .resize(0.5)
    .jpeg(80)
    .to_vec_async()
    .await?;
```

## Installation

sharp-rs isn't on crates.io yet, so depend on it from Git:

```toml
[dependencies]
sharp-rs = { git = "https://github.com/alenpaulvarghese/sharp-rs" }
```

`cargo build` doesn't need libvips installed. It looks for libvips in this order:

1. **`LIBVIPS_DIR`**: a directory holding the shared library (or its parent, with a `lib/` folder).
2. **`pkg-config`**: a system install of libvips 8.10 or newer.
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
