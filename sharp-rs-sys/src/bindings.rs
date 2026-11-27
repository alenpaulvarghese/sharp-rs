// Minimal `libvips` and GLib FFI declarations used by `sharp-rs`.

/// C `char` type used by GLib (`gchar`).
pub type gchar = ::std::os::raw::c_char;
/// C `int` type used by GLib (`gint`).
pub type gint = ::std::os::raw::c_int;
/// GLib boolean (`0` for false, non-zero for true).
pub type gboolean = gint;
/// GLib double-precision floating-point type (`gdouble`).
pub type gdouble = f64;
/// GLib runtime type identifier (`GType`).
pub type GType = usize;

/// Opaque GLib/libvips image structure.
#[repr(C)]
pub struct _VipsImage {
    _unused: [u8; 0],
}
/// Opaque `VipsImage` handle.
pub type VipsImage = _VipsImage;

/// Opaque libvips byte or file input source structure.
#[repr(C)]
pub struct _VipsSource {
    _unused: [u8; 0],
}
/// Opaque `VipsSource` handle.
pub type VipsSource = _VipsSource;

/// Opaque reference-counted libvips memory area structure.
#[repr(C)]
pub struct _VipsArea {
    _unused: [u8; 0],
}
/// Opaque `VipsArea` handle.
pub type VipsArea = _VipsArea;
/// Reference-counted binary blob backed by [`VipsArea`].
pub type VipsBlob = VipsArea;
/// Reference-counted `f64` array backed by [`VipsArea`].
pub type VipsArrayDouble = VipsArea;

/// Callback invoked by GLib when a log message is emitted for a registered domain.
pub type GLogFunc = unsafe extern "C" fn(
    log_domain: *const ::std::os::raw::c_char,
    log_level: ::std::os::raw::c_int,
    message: *const ::std::os::raw::c_char,
    user_data: *mut ::std::os::raw::c_void,
);

/// GLib log level flag for critical errors (`G_LOG_LEVEL_CRITICAL`).
pub const G_LOG_LEVEL_CRITICAL: ::std::os::raw::c_int = 1 << 3;
/// GLib log level flag for warnings (`G_LOG_LEVEL_WARNING`).
pub const G_LOG_LEVEL_WARNING: ::std::os::raw::c_int = 1 << 4;
/// GLib log level flag for messages (`G_LOG_LEVEL_MESSAGE`).
pub const G_LOG_LEVEL_MESSAGE: ::std::os::raw::c_int = 1 << 5;
/// GLib log level flag for informational logs (`G_LOG_LEVEL_INFO`).
pub const G_LOG_LEVEL_INFO: ::std::os::raw::c_int = 1 << 6;

/// `VipsAngle` constant for a 90-degree clockwise rotation.
pub const VIPS_ANGLE_D90: ::std::os::raw::c_int = 1;
/// `VipsAngle` constant for a 180-degree rotation.
pub const VIPS_ANGLE_D180: ::std::os::raw::c_int = 2;
/// `VipsAngle` constant for a 270-degree clockwise rotation.
pub const VIPS_ANGLE_D270: ::std::os::raw::c_int = 3;

/// `VipsDirection` constant for horizontal mirroring.
pub const VIPS_DIRECTION_HORIZONTAL: ::std::os::raw::c_int = 0;
/// `VipsDirection` constant for vertical mirroring.
pub const VIPS_DIRECTION_VERTICAL: ::std::os::raw::c_int = 1;

/// `VipsExtend` constant that pads borders with a fixed background colour.
pub const VIPS_EXTEND_BACKGROUND: ::std::os::raw::c_int = 5;

/// `VipsIntent` constant for perceptual ICC colour-profile rendering.
pub const VIPS_INTENT_PERCEPTUAL: ::std::os::raw::c_int = 0;

/// `VipsInterpretation` constant for CMYK colour space.
pub const VIPS_INTERPRETATION_CMYK: ::std::os::raw::c_int = 15;
/// `VipsInterpretation` constant for 16-bit signed CIELAB colour space.
pub const VIPS_INTERPRETATION_LABS: ::std::os::raw::c_int = 21;
/// `VipsInterpretation` constant for 8-bit sRGB colour space.
pub const VIPS_INTERPRETATION_sRGB: ::std::os::raw::c_int = 22;
/// `VipsInterpretation` constant for 16-bit RGB colour space.
pub const VIPS_INTERPRETATION_RGB16: ::std::os::raw::c_int = 25;
/// `VipsInterpretation` constant for 16-bit greyscale colour space.
pub const VIPS_INTERPRETATION_GREY16: ::std::os::raw::c_int = 26;

extern "C" {
    /// Decrements the reference count of a `GObject` and frees it when it reaches zero.
    ///
    /// # Safety
    ///
    /// `object` must be a valid pointer to a `GObject` (or null, which GLib ignores).
    pub fn g_object_unref(object: *mut ::std::os::raw::c_void);

    /// Frees memory allocated by GLib.
    ///
    /// # Safety
    ///
    /// `mem` must be null or a pointer previously allocated by GLib and not yet freed.
    pub fn g_free(mem: *mut ::std::os::raw::c_void);

    /// Initializes the `libvips` library, returning `0` on success.
    ///
    /// # Safety
    ///
    /// `argv0` must be a valid, NUL-terminated C string pointer.
    pub fn vips_init(argv0: *const ::std::os::raw::c_char) -> ::std::os::raw::c_int;

    /// Returns a component of the runtime `libvips` version (`0` = major, `1` = minor, `2` = micro).
    ///
    /// # Safety
    ///
    /// `flag` must be a valid version component selector (`0`, `1`, or `2`).
    pub fn vips_version(flag: ::std::os::raw::c_int) -> ::std::os::raw::c_int;

    /// Releases per-thread state allocated by `libvips` on the calling thread.
    ///
    /// # Safety
    ///
    /// [`vips_init`] must have succeeded, and no `libvips` operations may still be using this thread's state.
    pub fn vips_thread_shutdown();

    /// Sets the number of worker threads `libvips` uses per pipeline evaluation.
    ///
    /// # Safety
    ///
    /// [`vips_init`] must have succeeded before calling this function.
    pub fn vips_concurrency_set(concurrency: ::std::os::raw::c_int);

    /// Sets the maximum number of operations kept in `libvips`'s operation cache.
    ///
    /// # Safety
    ///
    /// [`vips_init`] must have succeeded before calling this function.
    pub fn vips_cache_set_max(max: ::std::os::raw::c_int);

    /// Sets the maximum memory in bytes kept by `libvips`'s operation cache.
    ///
    /// # Safety
    ///
    /// [`vips_init`] must have succeeded before calling this function.
    pub fn vips_cache_set_max_mem(max_mem: usize);

    /// Sets the maximum number of open files kept by `libvips`'s operation cache.
    ///
    /// # Safety
    ///
    /// [`vips_init`] must have succeeded before calling this function.
    pub fn vips_cache_set_max_files(max_files: ::std::os::raw::c_int);

    /// Looks up a GLib [`GType`] by its registered type name.
    ///
    /// # Safety
    ///
    /// `name` must be a valid, NUL-terminated C string pointer.
    pub fn g_type_from_name(name: *const ::std::os::raw::c_char) -> GType;

    /// Returns the `libvips` operation nickname for `type_`, or null if unknown.
    ///
    /// # Safety
    ///
    /// [`vips_init`] must have succeeded, and the returned string must not be freed by the caller.
    pub fn vips_nickname_find(type_: GType) -> *const ::std::os::raw::c_char;

    /// Registers a GLib log handler for `log_domain` and `log_levels`.
    ///
    /// # Safety
    ///
    /// `log_domain` must be null or a NUL-terminated C string, and `log_func` must be safe to invoke from any thread logging to that domain.
    pub fn g_log_set_handler(
        log_domain: *const ::std::os::raw::c_char,
        log_levels: ::std::os::raw::c_int,
        log_func: GLogFunc,
        user_data: *mut ::std::os::raw::c_void,
    ) -> ::std::os::raw::c_uint;

    /// Returns a newly allocated copy of the process-wide `libvips` error buffer.
    ///
    /// # Safety
    ///
    /// Any non-null pointer returned must be freed with [`g_free`].
    pub fn vips_error_buffer_copy() -> *mut ::std::os::raw::c_char;

    /// Clears the process-wide `libvips` error buffer.
    ///
    /// # Safety
    ///
    /// [`vips_init`] must have succeeded before calling this function.
    pub fn vips_error_clear();

    /// Decrements the reference count of a [`VipsArea`] and frees it when zero.
    ///
    /// # Safety
    ///
    /// `area` must be a valid pointer to a `VipsArea` (or null).
    pub fn vips_area_unref(area: *mut VipsArea);

    /// Allocates a [`VipsBlob`] holding a copy of `length` bytes from `data`.
    ///
    /// # Safety
    ///
    /// `data` must be readable for `length` bytes, and the returned blob must be released with [`vips_area_unref`].
    pub fn vips_blob_copy(data: *const ::std::os::raw::c_void, length: usize) -> *mut VipsBlob;

    /// Allocates a [`VipsArrayDouble`] containing `n` elements copied from `array`.
    ///
    /// # Safety
    ///
    /// `array` must point to at least `n` readable `f64` values, and the returned area must be released with [`vips_area_unref`].
    pub fn vips_array_double_new(
        array: *const f64,
        n: ::std::os::raw::c_int,
    ) -> *mut VipsArrayDouble;

    /// Detects the `libvips` loader class name for `source` without decoding the full image.
    ///
    /// # Safety
    ///
    /// `source` must be a valid [`VipsSource`] pointer and `libvips` must be initialized.
    pub fn vips_foreign_find_load_source(
        source: *mut VipsSource,
    ) -> *const ::std::os::raw::c_char;

    /// Opens a [`VipsSource`] backed by the file at `filename`.
    ///
    /// # Safety
    ///
    /// `filename` must be a valid, NUL-terminated C string and `libvips` must be initialized.
    pub fn vips_source_new_from_file(filename: *const ::std::os::raw::c_char) -> *mut VipsSource;

    /// Opens a [`VipsSource`] backed by the contents of `blob`.
    ///
    /// # Safety
    ///
    /// `blob` must be a valid [`VipsBlob`] pointer and `libvips` must be initialized.
    pub fn vips_source_new_from_blob(blob: *mut VipsBlob) -> *mut VipsSource;

    /// Opens a [`VipsImage`] from `source` using `option_string` and optional variadic properties.
    ///
    /// # Safety
    ///
    /// `source` must be a valid [`VipsSource`], `option_string` must be NUL-terminated, and the variadic argument list must end with a null pointer.
    pub fn vips_image_new_from_source(
        source: *mut VipsSource,
        option_string: *const ::std::os::raw::c_char,
        ...
    ) -> *mut VipsImage;

    /// Decodes `image` completely into a memory-backed [`VipsImage`].
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer.
    pub fn vips_image_copy_memory(image: *mut VipsImage) -> *mut VipsImage;

    /// Removes the metadata field `name` from `image`.
    ///
    /// # Safety
    ///
    /// `image` must be an unshared, valid [`VipsImage`] pointer and `name` must be a NUL-terminated C string.
    pub fn vips_image_remove(
        image: *mut VipsImage,
        name: *const ::std::os::raw::c_char,
    ) -> gboolean;

    /// Creates a shallow metadata-mutable copy of `in_` in `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_copy(in_: *mut VipsImage, out: *mut *mut VipsImage, ...) -> ::std::os::raw::c_int;

    /// Encodes `in_` according to `suffix` and writes the bytes to a GLib-allocated `out_buffer`.
    ///
    /// # Safety
    ///
    /// `in_`, `out_buffer`, and `out_len` must be valid, `suffix` must be NUL-terminated, the variadic list must end with a null pointer, and non-null `*out_buffer` must be freed with [`g_free`].
    pub fn vips_image_write_to_buffer(
        in_: *mut VipsImage,
        suffix: *const ::std::os::raw::c_char,
        out_buffer: *mut *mut ::std::os::raw::c_void,
        out_len: *mut usize,
        ...
    ) -> ::std::os::raw::c_int;

    /// Resizes `in_` by `scale` (and optional `vscale` property) into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_resize(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        scale: f64,
        ...
    ) -> ::std::os::raw::c_int;

    /// Extracts a `width` by `height` rectangle at `(left, top)` from `in_` into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_extract_area(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        left: ::std::os::raw::c_int,
        top: ::std::os::raw::c_int,
        width: ::std::os::raw::c_int,
        height: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    /// Places `in_` at `(x, y)` inside a `width` by `height` canvas in `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_embed(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        x: ::std::os::raw::c_int,
        y: ::std::os::raw::c_int,
        width: ::std::os::raw::c_int,
        height: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    /// Rotates `in_` by one of the `VIPS_ANGLE_*` constants into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_rot(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        angle: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    /// Mirrors `in_` along `direction` (`VIPS_DIRECTION_*`) into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_flip(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        direction: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    /// Applies EXIF orientation to `in_` and writes the upright image to `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_autorot(in_: *mut VipsImage, out: *mut *mut VipsImage, ...)
        -> ::std::os::raw::c_int;

    /// Appends an opaque alpha band to `in_` and writes the result to `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_addalpha(in_: *mut VipsImage, out: *mut *mut VipsImage, ...)
        -> ::std::os::raw::c_int;

    /// Premultiplies colour bands of `in_` by its alpha band into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_premultiply(in_: *mut VipsImage, out: *mut *mut VipsImage, ...)
        -> ::std::os::raw::c_int;

    /// Undoes alpha premultiplication on `in_` into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_unpremultiply(in_: *mut VipsImage, out: *mut *mut VipsImage, ...)
        -> ::std::os::raw::c_int;

    /// Casts pixel samples of `in_` to `format` (`VipsBandFormat`) into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_cast(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        format: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    /// Transforms `in_` to `output_profile` using an ICC profile into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, `output_profile` must be NUL-terminated, and the variadic argument list must end with a null pointer.
    pub fn vips_icc_transform(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        output_profile: *const ::std::os::raw::c_char,
        ...
    ) -> ::std::os::raw::c_int;

    /// Converts `in_` to colour `space` (`VIPS_INTERPRETATION_*`) into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_colourspace(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        space: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    /// Returns the width of `image` in pixels.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer.
    pub fn vips_image_get_width(image: *const VipsImage) -> ::std::os::raw::c_int;

    /// Returns the height of `image` in pixels.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer.
    pub fn vips_image_get_height(image: *const VipsImage) -> ::std::os::raw::c_int;

    /// Returns the number of bands (channels) in `image`.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer.
    pub fn vips_image_get_bands(image: *const VipsImage) -> ::std::os::raw::c_int;

    /// Returns the sample format enum (`VipsBandFormat`) of `image`.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer.
    pub fn vips_image_get_format(image: *const VipsImage) -> ::std::os::raw::c_int;

    /// Returns the colour interpretation (`VIPS_INTERPRETATION_*`) of `image`.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer.
    pub fn vips_image_get_interpretation(image: *const VipsImage) -> ::std::os::raw::c_int;

    /// Returns the number of pages or animation frames in `image`.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer.
    pub fn vips_image_get_n_pages(image: *mut VipsImage) -> ::std::os::raw::c_int;

    /// Returns the EXIF orientation tag (`1..=8`) of `image`.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer.
    pub fn vips_image_get_orientation(image: *mut VipsImage) -> ::std::os::raw::c_int;

    /// Returns non-zero if `image` has an alpha band.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer.
    pub fn vips_image_hasalpha(image: *mut VipsImage) -> gboolean;

    /// Returns the GLib [`GType`] of metadata field `name`, or `0` if absent.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer and `name` must be NUL-terminated.
    pub fn vips_image_get_typeof(
        image: *const VipsImage,
        name: *const ::std::os::raw::c_char,
    ) -> GType;

    /// Reads string metadata field `name` into `out`, returning `0` on success.
    ///
    /// # Safety
    ///
    /// `image` and `out` must be valid pointers, `name` must be NUL-terminated, and the returned string borrows from `image`.
    pub fn vips_image_get_string(
        image: *const VipsImage,
        name: *const ::std::os::raw::c_char,
        out: *mut *const ::std::os::raw::c_char,
    ) -> ::std::os::raw::c_int;

    /// Returns the number of currently active `libvips` tracked allocations.
    ///
    /// # Safety
    ///
    /// [`vips_init`] must have succeeded before calling this function.
    pub fn vips_tracked_get_allocs() -> ::std::os::raw::c_int;

    /// Returns the total bytes currently held by `libvips` tracked allocations.
    ///
    /// # Safety
    ///
    /// [`vips_init`] must have succeeded before calling this function.
    pub fn vips_tracked_get_mem() -> usize;
}
