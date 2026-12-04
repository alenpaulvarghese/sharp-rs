// Minimal `libvips` and GLib FFI declarations used by `sharp-rs`.

/// C `char` type used by GLib (`gchar`).
pub type gchar = ::std::os::raw::c_char;
/// C `int` type used by GLib (`gint`).
pub type gint = ::std::os::raw::c_int;
/// 64-bit signed integer type used by GLib (`gint64`).
pub type gint64 = i64;
/// GLib boolean (`0` for false, non-zero for true).
pub type gboolean = gint;
/// GLib double-precision floating-point type (`gdouble`).
pub type gdouble = f64;
/// GLib runtime type identifier (`GType`).
pub type GType = usize;
/// Generic GLib signal callback function pointer (`GCallback`).
pub type GCallback = unsafe extern "C" fn();
/// Destructor callback invoked by GLib when a signal closure's user data is released (`GClosureNotify`).
pub type GClosureNotify = Option<
    unsafe extern "C" fn(data: *mut ::std::os::raw::c_void, closure: *mut ::std::os::raw::c_void),
>;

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

/// Opaque custom callback-driven libvips input source structure (`VipsSource` subclass).
#[repr(C)]
pub struct _VipsSourceCustom {
    _unused: [u8; 0],
}
/// Opaque `VipsSourceCustom` handle.
pub type VipsSourceCustom = _VipsSourceCustom;

/// Opaque libvips output target structure.
#[repr(C)]
pub struct _VipsTarget {
    _unused: [u8; 0],
}
/// Opaque `VipsTarget` handle.
pub type VipsTarget = _VipsTarget;

/// Opaque custom callback-driven libvips output target structure (`VipsTarget` subclass).
#[repr(C)]
pub struct _VipsTargetCustom {
    _unused: [u8; 0],
}
/// Opaque `VipsTargetCustom` handle.
pub type VipsTargetCustom = _VipsTargetCustom;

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

/// `VipsInterpretation` constant for single-band greyscale (`B_W`).
pub const VIPS_INTERPRETATION_B_W: ::std::os::raw::c_int = 1;
/// `VipsInterpretation` constant for CMYK colour space.
pub const VIPS_INTERPRETATION_CMYK: ::std::os::raw::c_int = 15;
/// `VipsInterpretation` constant for CIELCh colour space.
pub const VIPS_INTERPRETATION_LCH: ::std::os::raw::c_int = 19;
/// `VipsInterpretation` constant for 16-bit signed CIELAB colour space.
pub const VIPS_INTERPRETATION_LABS: ::std::os::raw::c_int = 21;
/// `VipsInterpretation` constant for 8-bit sRGB colour space.
pub const VIPS_INTERPRETATION_sRGB: ::std::os::raw::c_int = 22;
/// `VipsInterpretation` constant for 16-bit RGB colour space.
pub const VIPS_INTERPRETATION_RGB16: ::std::os::raw::c_int = 25;
/// `VipsInterpretation` constant for 16-bit greyscale colour space.
pub const VIPS_INTERPRETATION_GREY16: ::std::os::raw::c_int = 26;

/// `VipsBlendMode` constant for Porter-Duff `clear`.
pub const VIPS_BLEND_MODE_CLEAR: ::std::os::raw::c_int = 0;
/// `VipsBlendMode` constant for Porter-Duff `source`.
pub const VIPS_BLEND_MODE_SOURCE: ::std::os::raw::c_int = 1;
/// `VipsBlendMode` constant for Porter-Duff `over`.
pub const VIPS_BLEND_MODE_OVER: ::std::os::raw::c_int = 2;
/// `VipsBlendMode` constant for Porter-Duff `in`.
pub const VIPS_BLEND_MODE_IN: ::std::os::raw::c_int = 3;
/// `VipsBlendMode` constant for Porter-Duff `out`.
pub const VIPS_BLEND_MODE_OUT: ::std::os::raw::c_int = 4;
/// `VipsBlendMode` constant for Porter-Duff `atop`.
pub const VIPS_BLEND_MODE_ATOP: ::std::os::raw::c_int = 5;
/// `VipsBlendMode` constant for Porter-Duff `dest`.
pub const VIPS_BLEND_MODE_DEST: ::std::os::raw::c_int = 6;
/// `VipsBlendMode` constant for Porter-Duff `dest-over`.
pub const VIPS_BLEND_MODE_DEST_OVER: ::std::os::raw::c_int = 7;
/// `VipsBlendMode` constant for Porter-Duff `dest-in`.
pub const VIPS_BLEND_MODE_DEST_IN: ::std::os::raw::c_int = 8;
/// `VipsBlendMode` constant for Porter-Duff `dest-out`.
pub const VIPS_BLEND_MODE_DEST_OUT: ::std::os::raw::c_int = 9;
/// `VipsBlendMode` constant for Porter-Duff `dest-atop`.
pub const VIPS_BLEND_MODE_DEST_ATOP: ::std::os::raw::c_int = 10;
/// `VipsBlendMode` constant for Porter-Duff `xor`.
pub const VIPS_BLEND_MODE_XOR: ::std::os::raw::c_int = 11;
/// `VipsBlendMode` constant for additive blending.
pub const VIPS_BLEND_MODE_ADD: ::std::os::raw::c_int = 12;
/// `VipsBlendMode` constant for saturate blending.
pub const VIPS_BLEND_MODE_SATURATE: ::std::os::raw::c_int = 13;
/// `VipsBlendMode` constant for multiply blending.
pub const VIPS_BLEND_MODE_MULTIPLY: ::std::os::raw::c_int = 14;
/// `VipsBlendMode` constant for screen blending.
pub const VIPS_BLEND_MODE_SCREEN: ::std::os::raw::c_int = 15;
/// `VipsBlendMode` constant for overlay blending.
pub const VIPS_BLEND_MODE_OVERLAY: ::std::os::raw::c_int = 16;
/// `VipsBlendMode` constant for darken blending.
pub const VIPS_BLEND_MODE_DARKEN: ::std::os::raw::c_int = 17;
/// `VipsBlendMode` constant for lighten blending.
pub const VIPS_BLEND_MODE_LIGHTEN: ::std::os::raw::c_int = 18;
/// `VipsBlendMode` constant for colour-dodge blending.
pub const VIPS_BLEND_MODE_COLOUR_DODGE: ::std::os::raw::c_int = 19;
/// `VipsBlendMode` constant for colour-burn blending.
pub const VIPS_BLEND_MODE_COLOUR_BURN: ::std::os::raw::c_int = 20;
/// `VipsBlendMode` constant for hard-light blending.
pub const VIPS_BLEND_MODE_HARD_LIGHT: ::std::os::raw::c_int = 21;
/// `VipsBlendMode` constant for soft-light blending.
pub const VIPS_BLEND_MODE_SOFT_LIGHT: ::std::os::raw::c_int = 22;
/// `VipsBlendMode` constant for difference blending.
pub const VIPS_BLEND_MODE_DIFFERENCE: ::std::os::raw::c_int = 23;
/// `VipsBlendMode` constant for exclusion blending.
pub const VIPS_BLEND_MODE_EXCLUSION: ::std::os::raw::c_int = 24;

unsafe extern "C" {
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

    /// Creates a new custom callback-driven [`VipsSourceCustom`] input source.
    ///
    /// # Safety
    ///
    /// `libvips` must be initialized, and the returned object must be released with [`g_object_unref`].
    pub fn vips_source_custom_new() -> *mut VipsSourceCustom;

    /// Creates a new custom callback-driven [`VipsTargetCustom`] output target.
    ///
    /// # Safety
    ///
    /// `libvips` must be initialized, and the returned object must be released with [`g_object_unref`].
    pub fn vips_target_custom_new() -> *mut VipsTargetCustom;

    /// Connects a GLib signal handler `c_handler` to `detailed_signal` on `instance`.
    ///
    /// # Safety
    ///
    /// `instance` must be a valid `GObject` pointer, `detailed_signal` must be a NUL-terminated C string,
    /// `c_handler` must match the signal's C ABI signature, and `data` must remain valid until `destroy_data`
    /// is called or `instance` is finalized.
    pub fn g_signal_connect_data(
        instance: *mut ::std::os::raw::c_void,
        detailed_signal: *const ::std::os::raw::c_char,
        c_handler: GCallback,
        data: *mut ::std::os::raw::c_void,
        destroy_data: GClosureNotify,
        connect_flags: ::std::os::raw::c_int,
    ) -> ::std::os::raw::c_ulong;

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

    /// Encodes `in_` according to `suffix` and streams the bytes directly to `target`.
    ///
    /// # Safety
    ///
    /// `in_` and `target` must be valid pointers, `suffix` must be NUL-terminated, and the variadic argument list must end with a null pointer.
    pub fn vips_image_write_to_target(
        in_: *mut VipsImage,
        suffix: *const ::std::os::raw::c_char,
        target: *mut VipsTarget,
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

    /// Sets string metadata field `name` to `str` on an unshared `image`.
    ///
    /// # Safety
    ///
    /// `image` must be an unshared, valid [`VipsImage`] pointer, and `name` and `str` must be NUL-terminated C strings.
    pub fn vips_image_set_string(
        image: *mut VipsImage,
        name: *const ::std::os::raw::c_char,
        str: *const ::std::os::raw::c_char,
    );

    /// Applies a Gaussian blur with standard deviation `sigma` to `in_` into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_gaussblur(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        sigma: f64,
        ...
    ) -> ::std::os::raw::c_int;

    /// Sharpens `in_` using an unsharp mask into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_sharpen(in_: *mut VipsImage, out: *mut *mut VipsImage, ...)
        -> ::std::os::raw::c_int;

    /// Inverts pixel values of `in_` into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_invert(in_: *mut VipsImage, out: *mut *mut VipsImage, ...)
        -> ::std::os::raw::c_int;

    /// Extracts one or more bands starting at `band` from `in_` into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_extract_band(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        band: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    /// Joins bands of `in1` and `in2` into `out`.
    ///
    /// # Safety
    ///
    /// `in1`, `in2`, and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_bandjoin2(
        in1: *mut VipsImage,
        in2: *mut VipsImage,
        out: *mut *mut VipsImage,
        ...
    ) -> ::std::os::raw::c_int;

    /// Computes `in_ * a + b` for every pixel sample into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_linear1(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        a: f64,
        b: f64,
        ...
    ) -> ::std::os::raw::c_int;

    /// Composites `overlay` over `base` using `mode` (`VIPS_BLEND_MODE_*`) into `out`.
    ///
    /// # Safety
    ///
    /// `base`, `overlay`, and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_composite2(
        base: *mut VipsImage,
        overlay: *mut VipsImage,
        out: *mut *mut VipsImage,
        mode: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    /// Rotates `in_` by an arbitrary clockwise `angle` in degrees into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_rotate(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        angle: f64,
        ...
    ) -> ::std::os::raw::c_int;

    /// Finds the bounding box of the non-background region of `in_`.
    ///
    /// # Safety
    ///
    /// `in_`, `left`, `top`, `width`, and `height` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_find_trim(
        in_: *mut VipsImage,
        left: *mut ::std::os::raw::c_int,
        top: *mut ::std::os::raw::c_int,
        width: *mut ::std::os::raw::c_int,
        height: *mut ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    /// Removes the alpha band from `in_` by compositing over a solid background into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, and the variadic argument list must end with a null pointer.
    pub fn vips_flatten(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        ...
    ) -> ::std::os::raw::c_int;

    /// Computes per-band `in_[i] * a[i] + b[i]` for `n` bands into `out`.
    ///
    /// # Safety
    ///
    /// `in_` and `out` must be valid pointers, `a` and `b` must point to at least `n` readable `f64` values, and the variadic argument list must end with a null pointer.
    pub fn vips_linear(
        in_: *mut VipsImage,
        out: *mut *mut VipsImage,
        a: *const f64,
        b: *const f64,
        n: ::std::os::raw::c_int,
        ...
    ) -> ::std::os::raw::c_int;

    /// Returns the height in pixels of a single page/frame in a multi-page `image`.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer.
    pub fn vips_image_get_page_height(image: *mut VipsImage) -> ::std::os::raw::c_int;

    /// Sets integer metadata field `name` to `i` on an unshared `image`.
    ///
    /// # Safety
    ///
    /// `image` must be an unshared, valid [`VipsImage`] pointer and `name` must be a NUL-terminated C string.
    pub fn vips_image_set_int(
        image: *mut VipsImage,
        name: *const ::std::os::raw::c_char,
        i: ::std::os::raw::c_int,
    );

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

    /// Sets or clears the kill flag on `image`, requesting that any in-flight evaluation abort.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer that remains alive for the duration of this call.
    pub fn vips_image_set_kill(image: *mut VipsImage, kill: gboolean);

    /// Returns non-zero if `image` has been marked killed.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer.
    pub fn vips_image_iskilled(image: *mut VipsImage) -> gboolean;

    /// Enables or disables progress signalling on `image`, propagating kill state to upstream images.
    ///
    /// # Safety
    ///
    /// `image` must be a valid [`VipsImage`] pointer.
    pub fn vips_image_set_progress(image: *mut VipsImage, progress: gboolean);
}
