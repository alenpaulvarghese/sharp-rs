use libvips_sys::{
    g_free, g_object_unref, vips_extract_area, vips_image_get_height, vips_image_get_width,
    vips_image_new_from_file, vips_image_write_to_buffer, vips_init, vips_resize, VipsImage,
};
use std::ffi::CString;
use std::sync::Once;

static VIPS_INIT: Once = Once::new();

pub fn init_vips() {
    VIPS_INIT.call_once(|| {
        let name = CString::new("sharp-rs").unwrap();
        unsafe {
            assert_eq!(vips_init(name.as_ptr()), 0, "Failed to initialize libvips");
        }
    });
}

// Our safe RAII wrapper
pub struct VipsImageWrapper {
    pub(crate) ptr: *mut VipsImage,
}

unsafe impl Send for VipsImageWrapper {}
unsafe impl Sync for VipsImageWrapper {}

impl Drop for VipsImageWrapper {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                g_object_unref(self.ptr as *mut _);
            }
        }
    }
}

impl VipsImageWrapper {
    pub fn from_file(path: &str) -> Result<Self, String> {
        let c_path = CString::new(path).map_err(|_| "Invalid path")?;

        unsafe {
            let ptr = vips_image_new_from_file(c_path.as_ptr(), std::ptr::null::<std::os::raw::c_char>());
            if ptr.is_null() {
                return Err(format!("Failed to load image from path: {}", path));
            }
            Ok(Self { ptr })
        }
    }

    pub fn resize(&self, scale: f64) -> Result<Self, String> {
        let mut out_ptr: *mut VipsImage = std::ptr::null_mut();

        unsafe {
            let result = vips_resize(
                self.ptr,
                &mut out_ptr,
                scale,
                std::ptr::null::<std::os::raw::c_char>(),
            );
            if result != 0 || out_ptr.is_null() {
                return Err("Failed to resize image".to_string());
            }
            Ok(Self { ptr: out_ptr })
        }
    }

    pub fn crop(&self, left: i32, top: i32, width: i32, height: i32) -> Result<Self, String> {
        let mut out_ptr: *mut VipsImage = std::ptr::null_mut();

        unsafe {
            let result = vips_extract_area(
                self.ptr,
                &mut out_ptr,
                left,
                top,
                width,
                height,
                std::ptr::null::<std::os::raw::c_char>(),
            );
            if result != 0 || out_ptr.is_null() {
                return Err("Failed to crop image".to_string());
            }
            Ok(Self { ptr: out_ptr })
        }
    }

    /// Encodes the image to a memory buffer based on the given libvips format string (e.g. ".jpg[Q=90]")
    pub fn write_to_buffer(&self, suffix_string: &str) -> Result<Vec<u8>, String> {
        let c_suffix = CString::new(suffix_string).map_err(|_| "Invalid suffix string")?;
        
        let mut out_buf: *mut std::os::raw::c_void = std::ptr::null_mut();
        let mut out_len: usize = 0;

        unsafe {
            let result = vips_image_write_to_buffer(
                self.ptr,
                c_suffix.as_ptr(),
                &mut out_buf,
                &mut out_len,
                std::ptr::null::<std::os::raw::c_char>(),
            );

            if result != 0 || out_buf.is_null() || out_len == 0 {
                return Err("Failed to write image to buffer".to_string());
            }

            // Copy the C buffer into a Rust Vec<u8> safely
            let slice = std::slice::from_raw_parts(out_buf as *const u8, out_len);
            let vec = slice.to_vec();

            // We MUST free the buffer allocated by libvips using g_free
            g_free(out_buf);

            Ok(vec)
        }
    }

    pub fn width(&self) -> i32 {
        unsafe { vips_image_get_width(self.ptr) }
    }

    pub fn height(&self) -> i32 {
        unsafe { vips_image_get_height(self.ptr) }
    }
}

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
