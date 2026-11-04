# 🚀 Project Brief & Technical Specification: `sharp-rs`
*(A High-Performance, `libvips`-Based Image Processing Library for Rust)*

---

## 1. Executive Summary & Objective

### **Goal**
To design and build a high-performance, developer-friendly image processing library for the Rust ecosystem modeled after Node.js’s popular **[`sharp`](https://github.com/lovell/sharp)** library, powered by the C-based **[`libvips`](https://github.com/libvips/libvips)** engine.

### **The Market Gap**
- **In Node.js:** `sharp` is the undisputed industry standard for image processing because of its **fluent builder API**, **streaming/demand-driven memory efficiency**, and **zero-config prebuilt binaries**.
- **In Rust currently:** No direct equivalent to `sharp` exists.
  - Existing `libvips` Rust crates (`libvips`, `vips`, `rs-vips`, `libvips-sys`) are low-to-mid-level FFI bindings. They require manual C library installation on host machines, lack a chainable builder API, and lack native Tokio async support.
  - Pure-Rust image libraries (like `image-rs`) are 100% safe and portable, but execute eagerly in memory, causing high memory spikes (500MB+ for large files) and slower execution compared to `libvips`.

### **The Solution (`sharp-rs`)**
Build a modern Rust crate providing:
1. A **Fluent Builder API** (`Sharp::from_path(...).resize(...).webp(...).to_vec_async().await?`).
2. **Zero-Config Bundled Binaries** (`cargo build` downloads a checksum-pinned prebuilt `libvips`, with no system packages needed).
3. **First-Class Async Support** (seamless integration with Tokio, Axum, Actix-web via `spawn_blocking`).

---

## 2. Ecosystem Analysis & Comparison

| Feature / Metric | `sharp-rs` (Proposed) | Pure-Rust (`image-rs`) | Low-level Rust `vips` Crates |
| :--- | :--- | :--- | :--- |
| **Underlying Engine** | `libvips` (C/C++) | Pure Rust (`image`, `zune-image`) | `libvips` (C/C++) |
| **Execution Model** | Demand-driven scanline streaming | Eager, full in-memory pixel buffer | Demand-driven scanline streaming |
| **Memory Consumption** | **Low** for thumbnails (~35 MB for a 24 MP JPEG); up to the size of the image when an operation needs random access | **High** (Scales with total image resolution) | **Low**, if used carefully |
| **Developer Experience** | Fluent Builder (`.resize().webp().to_vec()`) | Function-based array transforms | Verbose struct options / C-like calls |
| **Async Execution** | `tokio::task::spawn_blocking`, with a limit on concurrent pipelines | Synchronous / Manual threads | Synchronous / Manual threads |
| **Binary Setup** | Auto-bundled prebuilts / `pkg-config` | Pure Rust (`cargo build` default) | Manual `apt-get` / `brew install vips` required |

---

## 3. How `sharp`'s Async Architecture Works & Rust Translation

### **Node.js `sharp` Architecture**
1. **Deferred Execution (Builder Pattern):** Calling `.resize().webp()` does **not** process images. It only configures a C++ struct pipeline.
2. **Event Loop Offloading:** Terminal methods (`.toBuffer()`, `.toFile()`) return a JS Promise and delegate blocking `libvips` C calls to the **`libuv` worker thread pool** (default `UV_THREADPOOL_SIZE = 4`).
3. **Dual Thread Pools:**
   - **`libuv` pool**: Handles concurrent image requests across the server.
   - **`libvips` internal pool**: Handles intra-image parallel scanline rendering across CPU cores (`sharp.concurrency(n)`).

### **How We Replicate & Improve This in Rust**
In Rust, CPU-bound C FFI calls must not block Tokio’s async worker threads. We use **`tokio::task::spawn_blocking`**, which is the Rust equivalent of `libuv`.

#### **Rust Execution Flow:**
```
[ Axum / Tokio Async Task ] ──(.to_vec_async().await)──► [ Tokio Blocking Thread Pool ] ──► [ libvips C Engine ]
          │                                                          │                                   │
          │ (Yields control to Tokio event loop)                     │ (Runs blocking FFI C call)        │ (Renders scanlines 
          ▼                                                          ▼                                     in parallel)
    Returns Future                                        Blocks 1 worker thread
```

The blocking pool isn't enough on its own. It allows 512 threads by default, and libvips runs its own thread pool inside each one, so unbounded requests multiply memory. Before there was a limit, 64 concurrent thumbnails used 5 GB. Requests now wait for a turn without occupying a blocking thread: see `sharp-rs/src/limits.rs`.

---

## 4. How It's Built

| Part | Role |
| :--- | :--- |
| `sharp-rs-sys` | Hand-written FFI declarations and the build script that finds libvips. |
| `sharp-rs/src/sharp.rs` | The public builder, which only records what to do. |
| `sharp-rs/src/pipeline.rs` | Turns a builder into libvips calls, following sharp's rules for sizing, alpha and colour. |
| `sharp-rs/src/vips.rs` | The only module that touches libvips directly, so the rest of the crate is safe Rust. |
| `sharp-rs/src/limits.rs` | Limits how many pipelines run at once. |

### Decisions Worth Knowing

- **Bundled libvips is preferred to a system install.** It's the version everything was tested and fuzzed against. A system library is used with `default-features = false`.
- **Input goes through `VipsSource`, not file names.** `vips_image_new_from_file` parses `photo[page=9].jpg` as load options. Sources treat paths as paths, and also can't return stale cached pixels.
- **libvips owns a copy of input bytes.** Images and cached operations can outlive the call, so they mustn't borrow memory that Rust will free. It costs one copy of the compressed input.
- **Output is copied into a `Vec`.** libvips allocates with GLib, so its buffer can't become a `Vec` without a copy. It's small next to decoding, so avoiding it isn't worth the extra unsafe code.
- **The operation cache is off.** Every pipeline opens a new source, so nothing in it could ever be reused. It only held on to memory, about 150 MB in a loop.
- **On Linux with glibc, there's one libvips thread per pipeline, and `malloc_trim` runs after each.** glibc fragments badly with more threads. Together these held about 150 MB instead of 1 GB under load, with the same throughput. Upscaling and CMYK conversion do lose speed, and `set_concurrency` is there for them.
- **Image wrappers aren't `Send`.** A pipeline is built and dropped inside one blocking call, so the compiler can enforce that it never crosses threads.
- **SVG is opt-in.** libvips' SVG parser corrupts the heap if two threads hit a malformed file at once, and a few kilobytes of nested SVG can overflow a worker thread's stack. The first is handled with a lock. The second can't be prevented from here, so SVG isn't accepted by default, unlike sharp.
- **Only known formats reach a decoder.** The format is checked from the first bytes, before any parser runs, so a system libvips with ImageMagick or PDF support can't be reached by a crafted upload.
- **Limits are checked from the header.** Width times height isn't enough: 16,000,000 x 16 passes a pixel limit but uses gigabytes in decoder buffers, and a 416 byte TIFF claiming 10,000 channels got processes killed.

---

## 5. Status

| Phase | State |
| :--- | :--- |
| Foundation: FFI crate, safe wrappers, bundled binaries | Done |
| Ergonomics: builder, transforms, formats | Done |
| Async and memory | Done, except streaming |
| Hardening: comparison with sharp, hostile input, fuzzing, FFI review | Done |
| Ecosystem: CI, benchmarks, docs | Done, but CI hasn't run on GitHub or Windows yet |

`TODO.md` lists what's left, including web framework integrations and cancelling running pipelines.
