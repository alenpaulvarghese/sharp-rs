# Design

How `sharp-rs` is structured and why key decisions were made.

## Architecture

`sharp-rs` wraps `libvips` with a lazy builder API modeled on Node's `sharp`:

| Part | Role |
| :--- | :--- |
| `sharp-rs-sys` | Hand-written FFI declarations and `build.rs` that locates or downloads `libvips`. |
| `sharp-rs/src/sharp.rs` | Public builder types and sync/async entry points (only records operations). |
| `sharp-rs/src/pipeline.rs` | Validation, shrink-on-load, sizing/colour rules, and pipeline execution. |
| `sharp-rs/src/vips.rs` | The only module that touches `libvips` directly, keeping the rest of the crate safe Rust. |
| `sharp-rs/src/limits.rs` | Process-wide concurrency gate (`set_max_pipelines`). |

### Async execution

CPU-bound C FFI calls must not block Tokio's async worker threads, so async terminal methods offload work to `tokio::task::spawn_blocking`. Because Tokio's blocking pool allows up to 512 threads by default and `libvips` runs its own thread pool inside each call, unbounded concurrency multiplies memory use (64 concurrent thumbnails used ~5 GB before capping). Requests wait asynchronously on `ASYNC_PIPELINES` (`sharp-rs/src/limits.rs`) without occupying a blocking thread.

## Decisions Worth Knowing

- **Bundled `libvips` is preferred over a system install.** It is the exact version tested and fuzzed against. Use `default-features = false` for `pkg-config` or set `LIBVIPS_DIR` for a custom library.
- **Input goes through `VipsSource`, not file names.** `vips_image_new_from_file` parses `photo[page=9].jpg` as load options. Sources treat paths as literal file names and avoid serving stale cached pixels.
- **`libvips` owns a copy of in-memory input bytes.** Images and internal operations can outlive a single call, so they must not borrow Rust slices. Streaming inputs use `VipsSourceCustom` / `VipsTargetCustom` to avoid buffering full inputs or outputs.
- **The operation cache is off.** Every pipeline opens a fresh source, so nothing in the cache is reused; leaving it on retained ~150 MB in loops.
- **On Linux with glibc, `libvips` defaults to 1 thread per pipeline and calls `malloc_trim(0)` after each run.** glibc fragments heavily with multiple threads under mixed load; together these held RSS around ~150 MB instead of ~1 GB at the same throughput. Call `set_concurrency` if your workload is dominated by large upscales or CMYK conversion.
- **Image handles are not `Send`.** A pipeline is built and dropped inside one blocking call so the compiler enforces thread confinement.
- **Cooperative cancellation uses a mutex-guarded pointer.** `vips_image_set_kill` is called only while holding a lock that is cleared before `g_object_unref`, preventing use-after-free when a timeout fires or an async future is dropped.
- **SVG is opt-in.** `libvips`'s SVG parser is not thread-safe on malformed input (handled with a global lock), and small nested SVGs can still overflow a worker stack.
- **Only known formats reach a decoder.** Format detection runs on the first bytes before any parser runs, preventing crafted uploads from reaching extra loaders (e.g. ImageMagick or PDF) on a system `libvips`.
- **Limits are checked from the header.** Area alone is not enough: `16,000,000 x 16` passes a pixel cap while allocating gigabytes in line buffers, and a 416-byte TIFF claiming 10,000 channels can OOM a process.

See [`TODO.md`](TODO.md) for remaining roadmap items.
