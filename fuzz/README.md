# Fuzzing sharp-rs

Needs nightly Rust and `cargo install cargo-fuzz`.

```sh
cargo +nightly fuzz run pipeline_ops --sanitizer none -- -max_len=512
cargo +nightly fuzz run decode_bytes --sanitizer none corpus/decode_bytes seeds -- -max_len=262144
cargo +nightly fuzz run svg_input --sanitizer none corpus/svg_input seeds -- -max_len=4096 -dict=svg.dict
fuzz/docker/run.sh pipeline_ops 600 address    # Linux, with AddressSanitizer
```

| Target | What it checks |
| :--- | :--- |
| `pipeline_ops` | Random call sequences on valid seed images. Checks output against an independent model of its size and format, and that it decodes and is deterministic. Unexpected errors fail. **The most useful target.** |
| `decode_bytes` | Mutated image files: no crash, hang or runaway memory. |
| `svg_input` | Mutated and generated SVG, with `allow_svg`. |

List a writable corpus directory first: libFuzzer saves new inputs to the first directory it's given, which must not be `seeds`.

## What this can't see

libvips is an uninstrumented prebuilt library, so coverage only guides mutation through our Rust code. Mutation inside the C decoders is effectively blind, and AddressSanitizer misses most out-of-bounds accesses there. Those decoders are fuzzed upstream through OSS-Fuzz. The value here is in our wrapper and how operations combine.

Pixel values aren't compared, only size, format, decodability and determinism. `tests/parity.rs` compares pixels against Node's sharp.

## Checking the fuzzers still work

A clean run means nothing unless the target can find bugs, so break something in a copy and confirm that it does. Removing `prepare_random_access()` from `Op::Rotate` in `pipeline.rs` should be caught within a minute.

That only works because of `over-buffer.png` and `over-buffer.jpg`: libvips reports out of order reads only for images taller than its read buffer, about 1024 lines. Without these seeds that bug went unnoticed for 116,000 runs.

`regressions/` holds inputs from past findings. Replay them with `FUZZ_STRICT=1 <fuzz binary> regressions/<file>`.
