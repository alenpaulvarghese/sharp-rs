# PRD 02: Internals, RAII, and Lifetimes

> **Historical.** This is the original plan, written before the code. Names and code samples here don't match what was built (for example `sharp-core`, `wrapper.h` and bindgen-generated bindings). See [`DESIGN.md`](../../DESIGN.md) for how it works now.

## 1. Goal
To safely wrap a few core `unsafe` C functions from `libvips-sys` into idiomatic Rust structs. We will learn how to manage C memory manually using Rust's `Drop` trait (RAII) and lifetimes to guarantee zero memory leaks.

## 2. Core Concepts to Learn

### RAII (Resource Acquisition Is Initialization) and the `Drop` Trait
In C, when you create an image with `vips_image_new_from_file`, it allocates memory. You are responsible for calling `g_object_unref` when you are done. If you forget, you get a memory leak. If you call it twice, you get a segmentation fault.

In Rust, we solve this with **RAII**. We will create a Rust `struct` that holds the C pointer. Then, we implement the `Drop` trait for that struct. Rust *guarantees* that `Drop::drop()` is called exactly once when the struct goes out of scope. 
- Inside our `Drop` implementation, we will place the `unsafe { g_object_unref(...) }` call.
- Result: You **cannot** leak memory or double-free in safe Rust!

### Lifetimes and Ownership
Rust needs to know who "owns" a piece of memory. When we pass our image struct to Tokio's `spawn_blocking` (for async execution), Rust will ensure that the image is moved (transferred ownership) into the background thread safely.

### The Scope of this PRD
We will implement safe wrappers for exactly three C operations:
1. **Initialize `libvips`:** `vips_init()`
2. **Load an Image:** `vips_image_new_from_file()`
3. **Resize an Image:** `vips_resize()`

---

## 3. Step-by-Step Implementation Guide

### Step 3.1: Initializing `libvips`
`libvips` requires you to call `vips_init(argv[0])` before calling any other functions.
In `sharp-core/src/lib.rs`, create a safe initializer:

```rust
use std::sync::Once;
use libvips_sys::vips_init;
use std::ffi::CString;

static VIPS_INIT: Once = Once::new();

pub fn init_vips() {
    VIPS_INIT.call_once(|| {
        let name = CString::new("sharp-rs").unwrap();
        unsafe {
            // vips_init returns 0 on success
            assert_eq!(vips_init(name.as_ptr()), 0, "Failed to initialize libvips");
        }
    });
}
```
*Learning point:* We use `std::sync::Once` to guarantee `vips_init` is only ever called exactly once across the entire application, even if multiple threads try to initialize it simultaneously.

### Step 3.2: Wrapping the VipsImage Pointer
Create a struct to hold the raw C pointer.
```rust
use libvips_sys::{VipsImage, g_object_unref};

// Our safe wrapper
pub struct VipsImageWrapper {
    // Keep the pointer private so users can't mess with it!
    ptr: *mut VipsImage,
}
```

### Step 3.3: Implementing RAII (The Magic of `Drop`)
Now, we implement `Drop` to automatically clean up the C memory.
```rust
impl Drop for VipsImageWrapper {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                // libvips objects are GObjects. We unref them to free memory.
                g_object_unref(self.ptr as *mut _);
            }
        }
    }
}
```

### Step 3.4: Loading an Image safely
Now we create a safe constructor that takes a Rust `&str`, converts it to a C string, and calls the C function.

```rust
use std::ffi::CString;
use libvips_sys::vips_image_new_from_file;

impl VipsImageWrapper {
    pub fn from_file(path: &str) -> Result<Self, String> {
        let c_path = CString::new(path).map_err(|_| "Invalid path")?;
        
        unsafe {
            // Note: vips_image_new_from_file takes extra varargs for options. 
            // We pass std::ptr::null() to signify the end of arguments.
            let ptr = vips_image_new_from_file(
                c_path.as_ptr(),
                std::ptr::null::<std::os::raw::c_char>()
            );
            
            if ptr.is_null() {
                return Err("Failed to load image".to_string());
            }
            
            // Return our safe wrapper. The memory is now managed by Rust!
            Ok(VipsImageWrapper { ptr })
        }
    }
}
```

### Step 3.5: Implementing Resize
Resize takes an input image pointer and gives back a *new* image pointer.

```rust
use libvips_sys::vips_resize;

impl VipsImageWrapper {
    pub fn resize(&self, scale: f64) -> Result<VipsImageWrapper, String> {
        let mut out_ptr: *mut VipsImage = std::ptr::null_mut();
        
        unsafe {
            // libvips functions typically return 0 on success.
            // The output pointer is passed by reference (&mut out_ptr).
            let result = vips_resize(
                self.ptr, 
                &mut out_ptr, 
                scale, 
                std::ptr::null::<std::os::raw::c_char>()
            );
            
            if result != 0 || out_ptr.is_null() {
                return Err("Failed to resize image".to_string());
            }
            
            Ok(VipsImageWrapper { ptr: out_ptr })
        }
    }
}
```

---

## 4. Summary
You have now seen the fundamental pattern for safe Rust FFI:
1. Create a struct holding a private `*mut C_Struct`.
2. Implement `Drop` to call the C-free function.
3. Expose safe methods that handle CString conversions and null-checking internally.

In the next PRD, we will cover how to test this code to guarantee we haven't made any subtle memory errors!
