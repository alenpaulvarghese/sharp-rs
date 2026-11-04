/*
 * This is a manually pre-generated bindings file for libvips.
 * In a real-world scenario, this is generated once using `bindgen` and committed.
 * We include the bare minimum needed for our PRDs to avoid a massive file.
 */

pub type gchar = ::std::os::raw::c_char;
pub type gint = ::std::os::raw::c_int;
pub type gboolean = gint;
pub type gdouble = f64;
pub type GType = usize;

#[repr(C)]
pub struct _VipsImage {
    _unused: [u8; 0],
}
pub type VipsImage = _VipsImage;

#[repr(C)]
pub struct _VipsSource {
    _unused: [u8; 0],
}
pub type VipsSource = _VipsSource;

#[repr(C)]
pub struct _VipsArea {
    _unused: [u8; 0],
}
pub type VipsArea = _VipsArea;
pub type VipsBlob = VipsArea;
pub type VipsArrayDouble = VipsArea;

pub type GLogFunc = unsafe extern "C" fn(
    log_domain: *const ::std::os::raw::c_char,
    log_level: ::std::os::raw::c_int,
    message: *const ::std::os::raw::c_char,
    user_data: *mut ::std::os::raw::c_void,
);

// GLogLevelFlags
pub const G_LOG_LEVEL_CRITICAL: ::std::os::raw::c_int = 1 << 3;
pub const G_LOG_LEVEL_WARNING: ::std::os::raw::c_int = 1 << 4;
pub const G_LOG_LEVEL_MESSAGE: ::std::os::raw::c_int = 1 << 5;
pub const G_LOG_LEVEL_INFO: ::std::os::raw::c_int = 1 << 6;

// VipsAngle
pub const VIPS_ANGLE_D90: ::std::os::raw::c_int = 1;
pub const VIPS_ANGLE_D180: ::std::os::raw::c_int = 2;
pub const VIPS_ANGLE_D270: ::std::os::raw::c_int = 3;

// VipsDirection
pub const VIPS_DIRECTION_HORIZONTAL: ::std::os::raw::c_int = 0;
pub const VIPS_DIRECTION_VERTICAL: ::std::os::raw::c_int = 1;

// VipsExtend
pub const VIPS_EXTEND_BACKGROUND: ::std::os::raw::c_int = 5;

// VipsIntent
pub const VIPS_INTENT_PERCEPTUAL: ::std::os::raw::c_int = 0;

// VipsInterpretation
pub const VIPS_INTERPRETATION_CMYK: ::std::os::raw::c_int = 15;
pub const VIPS_INTERPRETATION_LABS: ::std::os::raw::c_int = 21;
pub const VIPS_INTERPRETATION_sRGB: ::std::os::raw::c_int = 22;
pub const VIPS_INTERPRETATION_RGB16: ::std::os::raw::c_int = 25;
pub const VIPS_INTERPRETATION_GREY16: ::std::os::raw::c_int = 26;

extern "C" {
    // GLib Memory Management
    pub fn g_object_unref(object: *mut ::std::os::raw::c_void);
    pub fn g_free(mem: *mut ::std::os::raw::c_void);

    // Initialization
    pub fn vips_init(argv0: *const ::std::os::raw::c_char) -> ::std::os::raw::c_int;
    pub fn vips_version(flag: ::std::os::raw::c_int) -> ::std::os::raw::c_int;
    pub fn vips_thread_shutdown();
    pub fn vips_concurrency_set(concurrency: ::std::os::raw::c_int);
    pub fn vips_cache_set_max(max: ::std::os::raw::c_int);
    pub fn vips_cache_set_max_mem(max_mem: usize);
    pub fn vips_cache_set_max_files(max_files: ::std::os::raw::c_int);

    pub fn g_type_from_name(name: *const ::std::os::raw::c_char) -> GType;
    pub fn vips_nickname_find(type_: GType) -> *const ::std::os::raw::c_char;

    pub fn g_log_set_handler(
        log_domain: *const ::std::os::raw::c_char,
        log_levels: ::std::os::raw::c_int,
        log_func: GLogFunc,
        user_data: *mut ::std::os::raw::c_void,
    ) -> ::std::os::raw::c_uint;

    // Errors
    pub fn vips_error_buffer_copy() -> *mut ::std::os::raw::c_char;
    pub fn vips_error_clear();

    // Reference-counted memory areas
    pub fn vips_area_unref(area: *mut VipsArea);
    pub fn vips_blob_copy(data: *const ::std::os::raw::c_void, length: usize) -> *mut VipsBlob;
    pub fn vips_array_double_new(
        array: *const f64,
        n: ::std::os::raw::c_int,
    ) -> *mut VipsArrayDouble;

    // Image Loading
    pub fn vips_foreign_find_load_source(
        source: *mut VipsSource,
    ) -> *const ::std::os::raw::c_char;
    pub fn vips_source_new_from_file(filename: *const ::std::os::raw::c_char) -> *mut VipsSource;
    pub fn vips_source_new_from_blob(blob: *mut VipsBlob) -> *mut VipsSource;
    pub fn vips_image_new_from_source(
        source: *mut VipsSource,
        option_string: *const ::std::os::raw::c_char,
        ...
    ) -> *mut VipsImage;

    pub fn vips_image_copy_memory(image: *mut VipsImage) -> *mut VipsImage;

    pub fn vips_image_remove(
        image: *mut VipsImage,
        name: *const ::std::os::raw::c_char,
    ) -> gboolean;
    pub fn vips_copy(in_: *mut VipsImage, out: *mut *mut VipsImage, ...) -> ::std::os::raw::c_int;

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
    pub fn vips_embed(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        x: ::std::os::raw::c_int,
        y: ::std::os::raw::c_int,
        width: ::std::os::raw::c_int,
        height: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    // Image Orientation
    pub fn vips_rot(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        angle: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;
    pub fn vips_flip(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        direction: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;
    pub fn vips_autorot(in_: *mut VipsImage, out: *mut *mut VipsImage, ...)
        -> ::std::os::raw::c_int;

    // Alpha
    pub fn vips_addalpha(in_: *mut VipsImage, out: *mut *mut VipsImage, ...)
        -> ::std::os::raw::c_int;
    pub fn vips_premultiply(in_: *mut VipsImage, out: *mut *mut VipsImage, ...)
        -> ::std::os::raw::c_int;
    pub fn vips_unpremultiply(in_: *mut VipsImage, out: *mut *mut VipsImage, ...)
        -> ::std::os::raw::c_int;
    pub fn vips_cast(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        format: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    // Colour
    pub fn vips_icc_transform(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        output_profile: *const ::std::os::raw::c_char,
        ...
    ) -> ::std::os::raw::c_int;
    pub fn vips_colourspace(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        space: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    // Image Properties
    pub fn vips_image_get_width(image: *const VipsImage) -> ::std::os::raw::c_int;
    pub fn vips_image_get_height(image: *const VipsImage) -> ::std::os::raw::c_int;
    pub fn vips_image_get_bands(image: *const VipsImage) -> ::std::os::raw::c_int;
    pub fn vips_image_get_format(image: *const VipsImage) -> ::std::os::raw::c_int;
    pub fn vips_image_get_interpretation(image: *const VipsImage) -> ::std::os::raw::c_int;
    pub fn vips_image_get_n_pages(image: *mut VipsImage) -> ::std::os::raw::c_int;
    pub fn vips_image_get_orientation(image: *mut VipsImage) -> ::std::os::raw::c_int;
    pub fn vips_image_hasalpha(image: *mut VipsImage) -> gboolean;
    pub fn vips_image_get_typeof(
        image: *const VipsImage,
        name: *const ::std::os::raw::c_char,
    ) -> GType;
    pub fn vips_image_get_string(
        image: *const VipsImage,
        name: *const ::std::os::raw::c_char,
        out: *mut *const ::std::os::raw::c_char,
    ) -> ::std::os::raw::c_int;

    // Memory Tracking (For Testing PRD 03)
    pub fn vips_tracked_get_allocs() -> ::std::os::raw::c_int;
    pub fn vips_tracked_get_mem() -> usize;
}
