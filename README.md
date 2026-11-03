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

## License

Apache-2.0
