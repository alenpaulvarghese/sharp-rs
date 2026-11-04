# PRD 01: Zero-Config Building & FFI (The Foundation)

> **Historical.** This is the original plan, written before the code. Names and code samples here don't match what was built (for example `sharp-core`, `wrapper.h` and bindgen-generated bindings). See [`DESIGN.md`](../../DESIGN.md) for how it works now.

## 1. Goal
To build a **zero-config** C-FFI crate (`libvips-sys`) for `libvips`. 

The user should **NOT** need to install `clang`, `libvips-dev`, or C header files on their host system. `cargo build` will work out of the box by using **pre-generated Rust bindings** and **auto-downloading / bundling pre-compiled libvips binaries**.

---

## 2. Core Concepts & Architecture

### The Zero-Config Pipeline Architecture

```text
                  ┌────────────────────────────────────────┐
                  │              cargo build               │
                  └───────────────────┬────────────────────┘
                                      │
                         Is system libvips installed?
                         (Checked via pkg-config in build.rs)
                                      │
                    ┌─────────────────┴─────────────────┐
                 YES│                                   │NO
                    ▼                                   ▼
        Link System libvips             Download / Use Vendored Prebuilt
      (-lvips from system path)             libvips Dynamic Binaries
                    │                                   │
                    └─────────────────┬─────────────────┘
                                      │
                                      ▼
                        Use Pre-generated bindings.rs
                    (No Clang / C headers needed on host!)
```

### 1. Pre-Generated `bindings.rs` (No `clang` required)
Instead of forcing every user's machine to have LLVM/Clang installed to run `bindgen` during build time, we generate `bindings.rs` once and commit it to git under `libvips-sys/src/bindings.rs`.
- **At Build Time:** `libvips-sys/src/lib.rs` simply includes the pre-generated `bindings.rs`.

### 2. Auto-Bundled / Downloaded `libvips` Binaries (No `libvips-dev` required)
`build.rs` will:
1. First, attempt to find a system-installed `libvips` using `pkg-config`.
2. If `pkg-config` fails, fall back to downloading pre-compiled static/dynamic `libvips` binaries from GitHub releases (matching the host architecture: `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu`, `aarch64-apple-darwin`) or pointing cargo to a local `vendor/` folder.
3. Emit cargo link directives (`cargo:rustc-link-search` and `cargo:rustc-link-lib=vips`).

---

## 3. Step-by-Step Implementation Guide

### Step 3.1: Workspace Setup
Create the cargo workspace structure:

```bash
cargo new sharp-rs
cd sharp-rs
```

Top-level `Cargo.toml`:
```toml
[workspace]
members = [
    "libvips-sys",
    "sharp-core"
]
resolver = "2"
```

Create inner crates:
```bash
cargo new libvips-sys --lib
cargo new sharp-core --lib
```

---

### Step 3.2: Setting up `libvips-sys` with Pre-generated Bindings

#### 1. Directory Structure inside `libvips-sys`:
```text
libvips-sys/
├── Cargo.toml
├── build.rs
├── src/
│   ├── lib.rs
│   └── bindings.rs  <-- Pre-generated FFI bindings file
```

#### 2. `libvips-sys/src/lib.rs`:
```rust
#![allow(non_upper_case_globals)]
#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(dead_code)]

// Include the committed pre-generated bindings directly!
// No bindgen or libclang required at runtime/buildtime!
include!("bindings.rs");
```

---

### Step 3.3: Writing the Zero-Config `build.rs`

In `libvips-sys/build.rs`:

```rust
use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    // 1. Try system pkg-config first
    if pkg_config::Config::new().atleast_version("8.10").probe("vips").is_ok() {
        println!("cargo:warning=Using system-installed libvips via pkg-config");
        return;
    }

    // 2. Fallback: Zero-Config Prebuilt Binary Loader
    println!("cargo:warning=System libvips not found. Using prebuilt bundled libvips...");

    let target = env::var("TARGET").unwrap();
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    // Locate or download target prebuilts (e.g. for Windows/macOS/Linux)
    let vendor_dir = setup_prebuilt_libvips(&target, &out_dir);

    // Tell rustc where to find the libvips library files
    println!("cargo:rustc-link-search=native={}", vendor_dir.join("lib").display());
    println!("cargo:rustc-link-lib=vips");
}

fn setup_prebuilt_libvips(target: &str, out_dir: &std::path::Path) -> PathBuf {
    // In production: Auto-download the target prebuilt tarball from GitHub releases
    // and unpack into `out_dir` if not present.
    // For local dev: returns a path to vendor/<target>
    out_dir.join("libvips-vendor")
}
```

---

### Step 3.4: Generating `bindings.rs` (Maintainer Step)

As a crate maintainer, whenever you update `libvips`, you can regenerate `bindings.rs` on your dev machine using a dedicated cargo feature or CLI script:

```bash
# Run bindgen locally and output directly to src/bindings.rs
bindgen wrapper.h -o libvips-sys/src/bindings.rs --allowlist-function "vips_.*" --allowlist-type "Vips.*"
```

---

## 4. Verification & Benefits

By following this approach:
1. Any user can clone `sharp-rs` and run `cargo build` or `cargo test`.
2. **Zero external system dependencies:** No need for `apt-get install libvips-dev`, `brew install vips`, or `LLVM/clang`.
3. **Lightning-fast compilation:** Cargo doesn't need to run `bindgen` during `cargo build`, saving 5–10 seconds on every clean build.

Next up, in **PRD 02**, we will build safe RAII wrappers around these pre-generated FFI functions!
