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
2. **Zero-Config Bundled Binaries** (`cargo build` auto-downloads or builds `libvips` static/dynamic binaries if system `libvips` isn't installed).
3. **First-Class Async Support** (seamless integration with Tokio, Axum, Actix-web via `spawn_blocking`).

---

## 2. Ecosystem Analysis & Comparison

| Feature / Metric | `sharp-rs` (Proposed) | Pure-Rust (`image-rs`) | Low-level Rust `vips` Crates |
| :--- | :--- | :--- | :--- |
| **Underlying Engine** | `libvips` (C/C++) | Pure Rust (`image`, `zune-image`) | `libvips` (C/C++) |
| **Execution Model** | Demand-driven scanline streaming | Eager, full in-memory pixel buffer | Demand-driven scanline streaming |
| **Memory Consumption** | **Low & Constant** (~20–50 MB) | **High** (Scales with total image resolution) | **Low & Constant** |
| **Developer Experience** | Fluent Builder (`.resize().webp().to_vec()`) | Function-based array transforms | Verbose struct options / C-like calls |
| **Async Execution** | Native `tokio::task::spawn_blocking` | Synchronous / Manual threads | Synchronous / Manual threads |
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

#### **Rust Implementation Blueprint:**

```rust
// 1. Fluent Builder (Deferred Execution - Zero Cost)
pub struct Sharp {
    input: InputSource,
    operations: Vec<Operation>,
    format: Option<FormatOptions>,
}

impl Sharp {
    pub fn from_path<P: AsRef<Path>>(path: P) -> Self {
        Self { input: InputSource::Path(path.as_ref().to_path_buf()), operations: vec![], format: None }
    }

    pub fn resize(mut self, width: u32, height: u32) -> Self {
        self.operations.push(Operation::Resize { width, height });
        self
    }

    pub fn webp(mut self, quality: u8) -> Self {
        self.format = Some(FormatOptions::WebP { quality });
        self
    }

    // 2. Async Terminal Method
    pub async fn to_vec_async(self) -> Result<(Vec<u8>, ImageInfo), SharpError> {
        tokio::task::spawn_blocking(move || {
            // Runs on background OS worker thread
            self.execute_libvips_pipeline()
        })
        .await
        .map_err(|_| SharpError::TaskCancelled)?
    }

    fn execute_libvips_pipeline(self) -> Result<(Vec<u8>, ImageInfo), SharpError> {
        // Safe FFI calls into libvips C library...
        todo!()
    }
}
```

### **Rust's Key Advantages Over Node.js `sharp`**
1. **Dynamic Thread Scaling:** Tokio’s blocking thread pool auto-scales (up to 512 threads) vs Node's fixed 4-thread `libuv` default.
2. **Zero-Copy Transfers:** Rust ownership semantics allow wrapping `libvips` C memory buffers directly into `Vec<u8>` without V8 garbage collection overhead.
3. **Compile-Time Safety:** Rust's `Send + Sync` guarantees thread safety when moving image pipelines across async tasks.

---

## 4. Key Differentiators to Implement in `sharp-rs`

1. **`libvips-sys-bundled` Crate**:
   - Automatically check for system-installed `libvips` via `pkg-config`.
   - If missing, auto-download pre-compiled static/dynamic `libvips` binaries during `cargo build` for standard targets (`x86_64-linux-gnu`, `aarch64-apple-darwin`, `x86_64-windows-msvc`).
2. **Ergonomic Web Defaults**:
   - Auto EXIF rotation (`rotate_from_exif()`).
   - Sensible default WebP/AVIF/JPEG quality and chroma subsampling settings.
3. **Web Framework Integrations**:
   - Provide middleware / extractors for Axum, Actix-web, and Poem for instant image resizing microservices.

---

## 5. Technical Roadmap & Next Steps

1. **Phase 1 (Foundation):** Build `libvips-sys-bundled` FFI crate + safe RAII `vips-core` wrapper (`vips_object_unref`).
2. **Phase 2 (Ergonomics):** Build the `Sharp` builder struct with basic transforms (`resize`, `crop`, `rotate`, `webp`, `jpeg`, `png`).
3. **Phase 3 (Async & Streaming):** Implement `to_vec_async()`, `to_file_async()`, and Tokio stream piping.
4. **Phase 4 (Ecosystem):** Benchmarks vs Node `sharp` & `image-rs`, documentation, and Axum microservice templates.
