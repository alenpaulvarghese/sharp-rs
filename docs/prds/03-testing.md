# PRD 03: Testing FFI and Detecting Memory Leaks

> **Historical.** This is the original plan, written before the code. Names and code samples here don't match what was built (for example `sharp-core`, `wrapper.h` and bindgen-generated bindings). See [`DESIGN.md`](../../DESIGN.md) for how it works now.

## 1. Goal
To build a robust testing strategy for our `unsafe` FFI bindings. Since we are calling C code, standard Rust tests aren't always enough to catch things like memory leaks or segmentation faults. We need to learn how to test these specific edge cases safely.

## 2. Core Concepts to Learn

### Why is Testing FFI Hard?
When you write pure Rust, the compiler guarantees memory safety. When you write FFI, the compiler trusts you. If your `Drop` implementation is wrong, your tests might pass, but your application will leak memory and crash in production.

### How to Test for Memory Leaks
`libvips` actually has an internal leak checker! It tracks how many objects have been allocated vs. freed. We can use this to our advantage.
*   `vips_tracked_get_allocs()`: Returns the number of active memory allocations.
*   By checking this number before and after a test, we can mathematically prove that our RAII wrapper is working perfectly.

### Visual / Output Testing
Image processing libraries must be visually tested. We need to verify that when we call `resize(0.5)`, the output image is actually half the width and height of the input image.

---

## 3. Step-by-Step Implementation Guide

### Step 3.1: Exposing the Vips Leak Tracker
First, we need to bind a few more functions in `libvips-sys/wrapper.h` (or ensure they are generated) and then expose them in our safe wrapper for testing.

In `sharp-core/src/lib.rs`, add a utility for tests:
```rust
#[cfg(test)]
pub mod testing {
    use libvips_sys::{vips_tracked_get_allocs, vips_tracked_get_mem};

    pub fn get_active_allocations() -> i32 {
        unsafe { vips_tracked_get_allocs() }
    }
    
    pub fn get_active_memory_bytes() -> usize {
        unsafe { vips_tracked_get_mem() }
    }
}
```

### Step 3.2: Writing a Memory Leak Test
We will create a test that loads an image in a loop, lets it go out of scope, and verifies that the allocation count remains flat.

In `sharp-core/src/lib.rs` (at the bottom):
```rust
#[cfg(test)]
mod tests {
    use super::*;
    use super::testing::get_active_allocations;

    #[test]
    fn test_no_memory_leaks_on_load() {
        init_vips();
        
        let initial_allocs = get_active_allocations();
        
        // Create an inner scope.
        // The image is created, and then immediately dropped at the end of the block.
        {
            let _image = VipsImageWrapper::from_file("test_assets/sample.jpg")
                .expect("Failed to load test image");
                
            // Inside the scope, allocations should increase!
            assert!(get_active_allocations() > initial_allocs);
        }
        
        // The image has now gone out of scope. Drop was called.
        // Allocations must be exactly equal to the start!
        let final_allocs = get_active_allocations();
        assert_eq!(initial_allocs, final_allocs, "MEMORY LEAK DETECTED!");
    }
}
```
*Learning Point:* This is a bulletproof way to test RAII. If you comment out the `unsafe { g_object_unref(...) }` inside your `Drop` implementation, this test will immediately fail.

### Step 3.3: Testing Image Transformation Logic
Let's test if the `resize` function works. To do this, we need to read the width and height of an image.

First, add safe getters to `VipsImageWrapper`:
```rust
use libvips_sys::{vips_image_get_width, vips_image_get_height};

impl VipsImageWrapper {
    pub fn width(&self) -> i32 {
        unsafe { vips_image_get_width(self.ptr) }
    }
    
    pub fn height(&self) -> i32 {
        unsafe { vips_image_get_height(self.ptr) }
    }
}
```

Now, write the test:
```rust
#[test]
fn test_image_resize() {
    init_vips();
    
    let original = VipsImageWrapper::from_file("test_assets/sample.jpg").unwrap();
    let original_width = original.width();
    
    // Resize by 0.5 (half size)
    let resized = original.resize(0.5).unwrap();
    
    // Verify the math
    assert_eq!(resized.width(), original_width / 2);
}
```

---

## 4. Summary
You now know how to prove your `unsafe` code is actually safe. By writing tests that monitor underlying C memory allocations, you can be 100% confident in your `Drop` implementations.

In the final PRD, we will look at how to package this up cleanly so others can use it, dealing with Cargo features and workspace publication.
