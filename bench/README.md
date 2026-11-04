# Benchmarks

Compares sharp-rs with [image-rs](https://github.com/image-rs/image) and Node's [sharp](https://sharp.pixelplumbing.com/). Each run is a fresh process, peak memory comes from the operating system, and each figure is the median of 5 runs.

```sh
cargo build --release
npm install sharp@0.35.5 && node generate.cjs
python3 run.py                          # or --engines sharp-rs,image-rs without Node
```

## Results

Peak memory in MB and time in seconds. The input is a 24 megapixel image with photo-like noise, in `images/`.

### macOS arm64 (10 cores)

| Scenario | sharp-rs | image-rs | Node sharp |
| :--- | ---: | ---: | ---: |
| JPEG to 800 px JPEG | 35 MB, 0.07 s | 137 MB, 0.23 s | 83 MB, 0.07 s |
| PNG to 800 px JPEG | 73 MB, 0.24 s | 130 MB, 0.30 s | 121 MB, 0.26 s |
| WebP to 800 px JPEG | 31 MB, 0.33 s | 181 MB, 0.78 s | 79 MB, 0.33 s |
| JPEG to 3000 px JPEG | 101 MB, 0.11 s | 304 MB, 0.35 s | 149 MB, 0.12 s |
| JPEG, rotate, 800 px JPEG | 36 MB, 0.07 s | 234 MB, 0.33 s | 149 MB, 0.10 s |
| PNG to full-size JPEG | 181 MB, 0.25 s | 157 MB, 0.40 s | 226 MB, 0.25 s |
| 16 JPEG thumbnails at once | 112 MB, 0.31 s | 518 MB, 1.00 s | 193 MB, 0.33 s |
| 64 JPEG thumbnails at once | 111 MB, 1.07 s | 520 MB, 4.54 s | 197 MB, 1.25 s |

Node's figures include about 60 MB for the runtime with sharp loaded.

### Linux arm64 with glibc (Docker on the same machine)

| Scenario | sharp-rs | image-rs |
| :--- | ---: | ---: |
| JPEG to 800 px JPEG | 28 MB, 0.07 s | 127 MB, 0.22 s |
| PNG to 800 px JPEG | 49 MB, 0.30 s | 127 MB, 0.33 s |
| WebP to 800 px JPEG | 27 MB, 0.47 s | 129 MB, 0.78 s |
| JPEG to 3000 px JPEG | 78 MB, 0.17 s | 277 MB, 0.36 s |
| JPEG, rotate, 800 px JPEG | 27 MB, 0.08 s | 221 MB, 0.43 s |
| PNG to full-size JPEG | 164 MB, 0.33 s | 155 MB, 0.43 s |
| 16 JPEG thumbnails at once | 81 MB, 0.39 s | 510 MB, 1.19 s |
| 64 JPEG thumbnails at once | 89 MB, 1.42 s | 511 MB, 5.28 s |

## Reading these fairly

- **image-rs JPEGs are about 70% larger at the same quality number**, 40 KB against 23 KB for the thumbnail. Quality numbers don't mean the same thing across encoders, and visual quality wasn't compared, so the time and size differences aren't between equivalent images.
- **image-rs has less memory at full-size conversion**, when there's nothing for sharp-rs to save by decoding small. image-rs also needs no C library and is memory-safe, which can matter more than any of these numbers.
- **This is one synthetic image on one machine.** Real results depend on image content, size and hardware.
- **sharp-rs and Node's sharp run the same libvips**, so their speed is close by design. Their output is the same size apart from rotate-then-resize, where sharp-rs decodes at reduced size.
- **image-rs concurrency uses 4 worker threads**, the same as the others' defaults, though its Lanczos resize doesn't use libvips' optimizations such as shrinking on load.
