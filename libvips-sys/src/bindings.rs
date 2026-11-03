/* 
 * This is a manually pre-generated bindings file for libvips.
 * In a real-world scenario, this is generated once using `bindgen` and committed.
 * We include the bare minimum needed for our PRDs to avoid a massive file.
 */

pub type gchar = ::std::os::raw::c_char;
pub type gint = ::std::os::raw::c_int;
pub type gboolean = gint;
pub type gdouble = f64;

#[repr(C)]
pub struct _VipsImage {
    _unused: [u8; 0],
}
pub type VipsImage = _VipsImage;

extern "C" {
    // GLib Memory Management
    pub fn g_object_unref(object: *mut ::std::os::raw::c_void);
    pub fn g_free(mem: *mut ::std::os::raw::c_void);

    // Initialization
    pub fn vips_init(argv0: *const ::std::os::raw::c_char) -> ::std::os::raw::c_int;
    pub fn vips_version(flag: ::std::os::raw::c_int) -> ::std::os::raw::c_int;
    
    // Image Loading
    pub fn vips_image_new_from_file(
        name: *const ::std::os::raw::c_char,
        ...
    ) -> *mut VipsImage;

    // Image Output
    pub fn vips_image_write_to_buffer(
        in_: *mut VipsImage,
        suffix: *const ::std::os::raw::c_char,
        out_buffer: *mut *mut ::std::os::raw::c_void,
        out_len: *mut usize,
        ...
    ) -> ::std::os::raw::c_int;

    // Image Resizing
    pub fn vips_resize(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        scale: f64,
        ...
    ) -> ::std::os::raw::c_int;

    // Image Cropping
    pub fn vips_extract_area(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        left: ::std::os::raw::c_int,
        top: ::std::os::raw::c_int,
        width: ::std::os::raw::c_int,
        height: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    // Image Properties
    pub fn vips_image_get_width(image: *const VipsImage) -> ::std::os::raw::c_int;
    pub fn vips_image_get_height(image: *const VipsImage) -> ::std::os::raw::c_int;

    // Memory Tracking (For Testing PRD 03)
    pub fn vips_tracked_get_allocs() -> ::std::os::raw::c_int;
    pub fn vips_tracked_get_mem() -> usize;
}
