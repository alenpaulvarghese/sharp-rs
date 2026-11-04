# PRD 04: Packaging and Workspaces

> **Historical.** This is the original plan, written before the code. Names and code samples here don't match what was built (for example `sharp-core`, `wrapper.h` and bindgen-generated bindings). See [`DESIGN.md`](../../DESIGN.md) for how it works now.

## 1. Goal
To organize `sharp-rs` into a professional, publishable Rust project using Cargo Workspaces, and to set up feature flags for opt-in functionality (like web framework integration).

## 2. Core Concepts to Learn

### Cargo Workspaces
A workspace is a collection of one or more packages, called workspace members, that share common dependency resolution, a single `Cargo.lock`, and an output directory (`target/`).
This is crucial for C-bindings because we want:
1. `libvips-sys`: A completely generic crate that *anyone* can use if they just want raw C bindings.
2. `sharp-rs`: Our highly opinionated, ergonomic builder API that depends on `libvips-sys`.

By splitting them, we can publish them as two separate crates on `crates.io`.

### Cargo Features
We don't want to force every user of `sharp-rs` to download `axum` or `actix-web` if they are just building a CLI tool. We use Cargo Features to make web integrations *opt-in*.

---

## 3. Step-by-Step Implementation Guide

### Step 3.1: Finalizing the Workspace Structure
Your root directory should look like this:

```text
sharp-rs/
├── Cargo.toml          (Workspace manifest)
├── libvips-sys/
│   ├── Cargo.toml
│   ├── build.rs
│   ├── wrapper.h
│   └── src/lib.rs
└── sharp-rs/           (Renamed from sharp-core for the final public crate name)
    ├── Cargo.toml
    └── src/lib.rs
```

Root `Cargo.toml`:
```toml
[workspace]
members = [
    "libvips-sys",
    "sharp-rs"
]
resolver = "2"
```

### Step 3.2: Setting up `sharp-rs` dependencies
In `sharp-rs/Cargo.toml`:

```toml
[package]
name = "sharp-rs"
version = "0.1.0"
edition = "2021"
description = "High-performance, libvips-based image processing library"

[dependencies]
# Depend on our local sys crate
libvips-sys = { path = "../libvips-sys" }

# For Async/Await
tokio = { version = "1.35", features = ["rt", "macros"] }

[features]
default = []
axum = ["dep:axum"]

[dependencies.axum]
version = "0.7"
optional = true
```

### Step 3.3: Exposing the Builder API
Now we bring together everything we learned in PRD 02 into the final ergonomic `Sharp` struct that users will actually interact with.

In `sharp-rs/src/lib.rs`:

```rust
// Re-export the VipsImageWrapper we built internally (often kept private, but we'll use it internally)
mod internals; 
use internals::VipsImageWrapper;

pub struct Sharp {
    path: String,
    resize_scale: Option<f64>,
}

impl Sharp {
    pub fn from_path(path: &str) -> Self {
        // Ensure vips is initialized once!
        internals::init_vips();
        
        Self {
            path: path.to_string(),
            resize_scale: None,
        }
    }

    pub fn resize(mut self, scale: f64) -> Self {
        self.resize_scale = Some(scale);
        self
    }

    /// The terminal async method that offloads to Tokio
    pub async fn execute(self) -> Result<(), String> {
        tokio::task::spawn_blocking(move || {
            // 1. Load
            let image = VipsImageWrapper::from_file(&self.path)?;
            
            // 2. Process
            let final_image = if let Some(scale) = self.resize_scale {
                image.resize(scale)?
            } else {
                image
            };
            
            // 3. (Future) Save to buffer/file...
            
            // When this scope ends, `final_image` and `image` are Dropped.
            // RAII cleans up the C memory automatically!
            Ok(())
        }).await.map_err(|_| "Task panicked".to_string())?
    }
}
```

### Step 3.4: Publishing Prep
To publish to `crates.io`, you must publish `libvips-sys` *first*, wait for it to be available, update `sharp-rs/Cargo.toml` to depend on the published version instead of the `{ path }`, and then publish `sharp-rs`.

---

## 4. Conclusion
Congratulations! By following these 4 PRDs, you have:
1. Written a `build.rs` script to link a C library.
2. Used `bindgen` to generate FFI bindings.
3. Created safe Rust abstractions using `*mut` pointers and the `Drop` trait.
4. Tested your code mathematically to prove it doesn't leak memory.
5. Packaged it behind an ergonomic, async-friendly Builder API using Tokio.

You are now ready to expand the library with more `libvips` functions!
