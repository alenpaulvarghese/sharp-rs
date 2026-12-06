//! The only module that touches libvips directly. Everything here turns raw
//! pointers into owned values, so the rest of the crate is safe Rust.

use crate::error::{Result, SharpError};
use sharp_rs_sys::*;
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::marker::PhantomData;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// Terminates the variable argument list of a libvips call.
const END: *const c_char = null();

thread_local! {
    /// Depth of active `with_vips` frames on this thread so only application
    /// pipeline threads store/clear `LAST_LOG_MESSAGE` (libvips worker threads
    /// never read it) and nested calls only shut down at the outermost exit.
    static WITH_VIPS_DEPTH: Cell<usize> = const { Cell::new(0) };
    /// The last warning libvips logged on this thread. Some loaders only explain a
    /// bad header in a log message, and this one can't be taken by another pipeline.
    /// Decoding happens on libvips' own threads, so it doesn't cover those failures.
    static LAST_LOG_MESSAGE: RefCell<Option<String>> = const { RefCell::new(None) };
}

unsafe extern "C" fn remember_log_message(
    _domain: *const c_char,
    level: c_int,
    message: *const c_char,
    _user_data: *mut c_void,
) {
    unsafe {
        // Lower levels are routine, such as "threadpool completed", and explain nothing.
        if message.is_null() || level & (G_LOG_LEVEL_WARNING | G_LOG_LEVEL_CRITICAL) == 0 {
            return;
        }
        let in_pipeline = WITH_VIPS_DEPTH
            .try_with(|depth| depth.get() > 0)
            .unwrap_or(false);
        if !in_pipeline {
            return;
        }
        let message = CStr::from_ptr(message).to_string_lossy().into_owned();
        // `try_with` / `try_borrow_mut` because this runs inside an `extern "C"` callback.
        let _ = LAST_LOG_MESSAGE.try_with(|last| {
            if let Ok(mut slot) = last.try_borrow_mut() {
                *slot = Some(message);
            }
        });
    }
}

fn init() -> Result<()> {
    static INIT: OnceLock<std::result::Result<(), String>> = OnceLock::new();
    INIT.get_or_init(|| unsafe {
        if vips_init(c"sharp-rs".as_ptr()) != 0 {
            return Err(take_error());
        }
        // Options such as `keep=none` would otherwise fail on every single image.
        let (major, minor) = (vips_version(0), vips_version(1));
        if (major, minor) < (8, 15) {
            return Err(format!(
                "libvips {major}.{minor} is too old; 8.15 or newer is needed"
            ));
        }
        // Every pipeline opens a new source, so nothing in the operation cache
        // could ever be reused: it would only hold on to memory and open files.
        vips_cache_set_max(0);
        vips_cache_set_max_mem(0);
        vips_cache_set_max_files(0);

        // A library mustn't write to the application's stderr. These domains cover
        // libvips and the GLib code underneath it.
        let levels =
            G_LOG_LEVEL_CRITICAL | G_LOG_LEVEL_WARNING | G_LOG_LEVEL_MESSAGE | G_LOG_LEVEL_INFO;
        for domain in [c"VIPS", c"GLib", c"GLib-GObject", c"GLib-GIO"] {
            g_log_set_handler(domain.as_ptr(), levels, remember_log_message, null_mut());
        }

        // glibc's allocator fragments badly with many threads. In a mixed server
        // load, one thread held a third of the memory for the same throughput.
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        if std::env::var_os("VIPS_CONCURRENCY").is_none() {
            vips_concurrency_set(1);
        }
        Ok(())
    })
    .clone()
    .map_err(|message| SharpError::Vips {
        operation: "init",
        message,
    })
}

/// Sets the number of `libvips` worker threads used inside each pipeline.
///
/// Values below `1` are clamped to `1`. The default is `1` on Linux with glibc
/// (where additional threads increase allocator fragmentation) and the CPU core
/// count elsewhere, unless overridden by the `VIPS_CONCURRENCY` environment
/// variable.
///
/// Most pipelines spend their time in decoders and encoders, which this setting
/// does not accelerate. Large upscales and CMYK conversions run faster with
/// multiple threads at the cost of higher memory use.
///
/// # Examples
///
/// ```
/// # fn main() -> sharp_rs::Result<()> {
/// sharp_rs::set_concurrency(2)?;
/// # Ok(())
/// # }
/// ```
///
/// # Errors
///
/// Returns [`SharpError::Vips`] if `libvips` fails to initialize or is older
/// than version 8.15.
pub fn set_concurrency(threads: usize) -> Result<()> {
    init()?;
    let threads = c_int::try_from(threads.max(1)).unwrap_or(c_int::MAX);
    unsafe { vips_concurrency_set(threads) };
    Ok(())
}

/// Runs `work` with libvips ready on this thread, then frees its per-thread state.
pub(crate) fn with_vips<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    struct ThreadShutdown {
        outermost: bool,
    }
    impl Drop for ThreadShutdown {
        fn drop(&mut self) {
            let _ = WITH_VIPS_DEPTH.try_with(|depth| {
                depth.set(depth.get().saturating_sub(1));
            });
            if self.outermost {
                let _ = LAST_LOG_MESSAGE.try_with(|last| {
                    if let Ok(mut slot) = last.try_borrow_mut() {
                        *slot = None;
                    }
                });
                unsafe { vips_thread_shutdown() };
            }
        }
    }

    init()?;
    let outermost = WITH_VIPS_DEPTH.with(|depth| {
        let current = depth.get();
        depth.set(current + 1);
        current == 0
    });
    if outermost {
        LAST_LOG_MESSAGE.with(|last| *last.borrow_mut() = None);
    }
    let _shutdown = ThreadShutdown { outermost };
    work()
}

/// Returns memory freed by a finished pipeline to the operating system. glibc
/// otherwise keeps it, leaving a long-running process several times larger than
/// it needs to be. Other allocators give it back without being asked.
pub(crate) fn release_freed_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> c_int;
        }
        unsafe { malloc_trim(0) };
    }
}

/// Discards error text that a successful pipeline left behind, such as damage it
/// was told to tolerate, so that it can't appear in another pipeline's error.
pub(crate) fn clear_errors() {
    unsafe { vips_error_clear() };
    let _ = LAST_LOG_MESSAGE.try_with(|last| {
        if let Ok(mut slot) = last.try_borrow_mut() {
            *slot = None;
        }
    });
}

/// Takes libvips' error text. The buffer is shared by the whole process, so a
/// pipeline failing at the same moment may already have taken this one's text.
fn take_error() -> String {
    let message = unsafe {
        let buffer = vips_error_buffer_copy();
        if buffer.is_null() {
            String::new()
        } else {
            let message = CStr::from_ptr(buffer).to_string_lossy().trim().to_string();
            g_free(buffer as *mut c_void);
            message
        }
    };
    let logged = LAST_LOG_MESSAGE
        .try_with(|last| last.try_borrow_mut().ok().and_then(|mut s| s.take()))
        .ok()
        .flatten();
    if !message.is_empty() {
        return message;
    }
    logged.unwrap_or_else(|| "libvips gave no details".to_string())
}

fn vips_error(operation: &'static str) -> SharpError {
    SharpError::Vips {
        operation,
        message: take_error(),
    }
}

fn path_to_cstring(path: &Path) -> Result<CString> {
    #[cfg(unix)]
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()).to_vec();
    // libvips takes UTF-8 file names on Windows.
    #[cfg(not(unix))]
    let bytes = path
        .to_str()
        .ok_or_else(|| {
            SharpError::InvalidArgument(format!("path is not valid UTF-8: {}", path.display()))
        })?
        .as_bytes()
        .to_vec();

    CString::new(bytes).map_err(|_| {
        SharpError::InvalidArgument(format!("path contains a NUL byte: {}", path.display()))
    })
}

#[cfg(feature = "tokio")]
#[derive(Debug)]
struct AbortedByCancel;

#[cfg(feature = "tokio")]
impl std::fmt::Display for AbortedByCancel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("pipeline cancelled")
    }
}

#[cfg(feature = "tokio")]
impl std::error::Error for AbortedByCancel {}

#[cfg(feature = "tokio")]
pub(crate) fn cancelled_io_error() -> std::io::Error {
    std::io::Error::other(AbortedByCancel)
}

fn is_aborted_by_cancel(error: &std::io::Error) -> bool {
    #[cfg(feature = "tokio")]
    {
        error
            .get_ref()
            .is_some_and(|inner| inner.is::<AbortedByCancel>())
    }
    #[cfg(not(feature = "tokio"))]
    {
        let _ = error;
        false
    }
}

struct CustomReadState {
    reader: Box<dyn std::io::Read + Send>,
    error: Option<std::io::Error>,
    aborted: bool,
}

impl CustomReadState {
    fn set_error(&mut self, error: std::io::Error) {
        if is_aborted_by_cancel(&error) {
            self.aborted = true;
            return;
        }
        if self.error.is_none() {
            self.error = Some(error);
        }
    }
}

unsafe extern "C" fn drop_custom_read_state(data: *mut c_void, _closure: *mut c_void) {
    unsafe {
        if !data.is_null() {
            drop(Arc::from_raw(data as *const Mutex<CustomReadState>));
        }
    }
}

unsafe extern "C" fn custom_source_read(
    _source: *mut VipsSourceCustom,
    buffer: *mut c_void,
    length: gint64,
    user_data: *mut c_void,
) -> gint64 {
    unsafe {
        if length <= 0 {
            return 0;
        }
        if buffer.is_null() || user_data.is_null() {
            return -1;
        }
        let state = &*(user_data as *const Mutex<CustomReadState>);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.error.is_some() || guard.aborted {
                return -1;
            }
            let Ok(len) = isize::try_from(length) else {
                guard.set_error(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "read length exceeds isize",
                ));
                return -1;
            };
            let slice = std::slice::from_raw_parts_mut(buffer as *mut u8, len as usize);
            loop {
                match guard.reader.read(slice) {
                    Ok(n) => return n as gint64,
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(err) => {
                        guard.set_error(err);
                        return -1;
                    }
                }
            }
        }));
        match result {
            Ok(n) => n,
            Err(_) => {
                let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
                guard.set_error(std::io::Error::other("input reader panicked"));
                -1
            }
        }
    }
}

/// Where an image's encoded bytes come from.
///
/// Reading through a source treats the path as a plain file name, whereas
/// `vips_image_new_from_file` would parse `photo[Q=1].jpg` as load options.
pub(crate) struct Source {
    ptr: *mut VipsSource,
    seekable: bool,
    custom_state: Option<Arc<Mutex<CustomReadState>>>,
}

impl Drop for Source {
    fn drop(&mut self) {
        unsafe { g_object_unref(self.ptr as *mut c_void) };
    }
}

impl Source {
    pub(crate) fn from_path(path: &Path) -> Result<Self> {
        let c_path = path_to_cstring(path)?;
        // libvips' error for this wouldn't name the file, and may not survive
        // a concurrent failure, so check it here where the error is reliable.
        let metadata = std::fs::metadata(path).map_err(|source| SharpError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        // Opening a named pipe would block forever, holding a pipeline slot.
        if !metadata.is_file() {
            return Err(SharpError::InvalidArgument(format!(
                "{} is not a regular file",
                path.display()
            )));
        }
        let ptr = unsafe { vips_source_new_from_file(c_path.as_ptr()) };
        if ptr.is_null() {
            return Err(vips_error("open"));
        }
        Ok(Self {
            ptr,
            seekable: true,
            custom_state: None,
        })
    }

    /// Copies `bytes` into a blob libvips owns. Images and cached operations can
    /// outlive this call, so they mustn't borrow memory Rust is going to free.
    pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Self> {
        unsafe {
            let blob = vips_blob_copy(bytes.as_ptr() as *const c_void, bytes.len());
            if blob.is_null() {
                return Err(vips_error("open"));
            }
            let ptr = vips_source_new_from_blob(blob);
            vips_area_unref(blob);
            if ptr.is_null() {
                return Err(vips_error("open"));
            }
            Ok(Self {
                ptr,
                seekable: true,
                custom_state: None,
            })
        }
    }

    /// Streams input bytes from an arbitrary `std::io::Read` via `VipsSourceCustom`.
    ///
    /// The callback state is reference-counted with `Arc` and freed by GLib's
    /// `GClosureNotify` when the `VipsSourceCustom` is finalized, so it remains
    /// valid even if a `VipsImage` holds an internal reference to the source.
    pub(crate) fn from_reader(reader: Box<dyn std::io::Read + Send>) -> Result<Self> {
        let state = Arc::new(Mutex::new(CustomReadState {
            reader,
            error: None,
            aborted: false,
        }));
        unsafe {
            let custom = vips_source_custom_new();
            if custom.is_null() {
                return Err(vips_error("open"));
            }
            let source = Self {
                ptr: custom as *mut VipsSource,
                seekable: false,
                custom_state: Some(state),
            };
            let read_cb: GCallback = std::mem::transmute::<
                unsafe extern "C" fn(
                    *mut VipsSourceCustom,
                    *mut c_void,
                    gint64,
                    *mut c_void,
                ) -> gint64,
                GCallback,
            >(custom_source_read);
            let user_data = Arc::into_raw(Arc::clone(
                source
                    .custom_state
                    .as_ref()
                    .expect("custom_state initialized above"),
            )) as *mut c_void;
            let handler_id = g_signal_connect_data(
                custom as *mut c_void,
                c"read".as_ptr(),
                read_cb,
                user_data,
                Some(drop_custom_read_state),
                0,
            );
            if handler_id == 0 {
                // GLib did not register the closure, so `drop_custom_read_state` will never run.
                drop(Arc::from_raw(user_data as *const Mutex<CustomReadState>));
                return Err(vips_error("open"));
            }
            Ok(source)
        }
    }

    pub(crate) fn is_seekable(&self) -> bool {
        self.seekable
    }

    pub(crate) fn take_io_error(&self) -> Option<std::io::Error> {
        self.custom_state.as_ref().and_then(|state| {
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .error
                .take()
        })
    }

    /// The name of the loader libvips would use, such as `jpegload_source`. This
    /// only looks at the first bytes, so it's safe to call before deciding
    /// whether to let the loader's parser anywhere near the input.
    pub(crate) fn loader(&self, cancel: Option<&CancelToken>) -> Result<String> {
        unsafe {
            let class = vips_foreign_find_load_source(self.ptr);
            if class.is_null() {
                if let Some(error) = self.take_io_error() {
                    clear_errors();
                    return Err(SharpError::StreamIo(error));
                }
                if let Some(reason) = cancel.and_then(CancelToken::reason) {
                    clear_errors();
                    return Err(reason.into_error());
                }
                return Err(vips_error("load"));
            }
            // The lookup gives a class name such as `VipsForeignLoadNsgifSource`,
            // which depends on the decoder. Its nickname is stable.
            let nickname = vips_nickname_find(g_type_from_name(class));
            let name = if nickname.is_null() { class } else { nickname };
            Ok(CStr::from_ptr(name).to_string_lossy().into_owned())
        }
    }
}

/// Why an in-flight pipeline was stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CancelReason {
    #[cfg_attr(not(feature = "tokio"), allow(dead_code))]
    Cancelled,
    TimedOut,
}

impl CancelReason {
    pub(crate) fn into_error(self) -> SharpError {
        match self {
            Self::Cancelled => SharpError::Cancelled,
            Self::TimedOut => SharpError::TimedOut,
        }
    }
}

struct ActiveState {
    reason: Option<CancelReason>,
    /// Raw pointer to the `VipsImage` currently being evaluated on the worker
    /// thread. Cleared by [`KillGuard::drop`] before `Image::drop` calls
    /// `g_object_unref`, so it is always live while `Some`.
    image: Option<*mut VipsImage>,
}

// SAFETY: `image` is only passed to `vips_image_set_kill` while the mutex is
// held and while the worker thread's `KillGuard` is alive (which borrows
// `&Image`, guaranteeing `g_object_unref` cannot run until `KillGuard::drop`
// acquires the mutex and clears `image` to `None`). libvips explicitly permits
// calling `vips_image_set_kill` from another thread to abort evaluation.
unsafe impl Send for ActiveState {}

/// Thread-safe handle that can abort an in-flight `libvips` evaluation.
#[derive(Clone)]
pub(crate) struct CancelToken {
    state: Arc<Mutex<ActiveState>>,
    #[cfg(feature = "tokio")]
    notify: Arc<tokio::sync::Notify>,
}

impl CancelToken {
    pub(crate) fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(ActiveState {
                reason: None,
                image: None,
            })),
            #[cfg(feature = "tokio")]
            notify: Arc::new(tokio::sync::Notify::new()),
        }
    }

    /// Marks the token cancelled with `reason` and, if a `VipsImage` is
    /// currently evaluating, signals `libvips` to abort it immediately.
    pub(crate) fn cancel(&self, reason: CancelReason) {
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.reason.is_none() {
                state.reason = Some(reason);
            }
            if let Some(ptr) = state.image {
                // SAFETY: Holding the mutex prevents `KillGuard::drop` from
                // completing, which in turn prevents `Image::drop` from calling
                // `g_object_unref` on `ptr`.
                unsafe { vips_image_set_kill(ptr, 1) };
            }
        }
        #[cfg(feature = "tokio")]
        self.notify.notify_waiters();
    }

    #[cfg(feature = "tokio")]
    pub(crate) fn notified(&self) -> tokio::sync::futures::Notified<'_> {
        self.notify.notified()
    }

    /// Returns the cancellation error if this token has already been triggered.
    pub(crate) fn check(&self) -> Result<()> {
        match self.reason() {
            Some(reason) => Err(reason.into_error()),
            None => Ok(()),
        }
    }

    /// Returns the cancellation reason, if any.
    pub(crate) fn reason(&self) -> Option<CancelReason> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .reason
    }

    /// Registers `image` as the active target for `vips_image_set_kill` until
    /// the returned [`KillGuard`] is dropped.
    fn attach<'a>(&self, image: &'a Image) -> Result<KillGuard<'a>> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(reason) = state.reason {
            return Err(reason.into_error());
        }
        // Enable progress propagation on the worker thread before evaluation
        // begins so `vips_image_set_kill` propagates to upstream operations.
        unsafe { vips_image_set_progress(image.ptr, 1) };
        state.image = Some(image.ptr);
        Ok(KillGuard {
            token: self.clone(),
            _image: PhantomData,
        })
    }
}

/// RAII guard that unregisters a `VipsImage` from its [`CancelToken`] before
/// the `Image` can be dropped.
struct KillGuard<'a> {
    token: CancelToken,
    _image: PhantomData<&'a Image>,
}

impl Drop for KillGuard<'_> {
    fn drop(&mut self) {
        let mut state = self
            .token
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state.image = None;
    }
}

/// An owned reference to a libvips image. Images are never shared between
/// threads: each pipeline is built and dropped inside one blocking call.
pub(crate) struct Image {
    ptr: *mut VipsImage,
}

impl Drop for Image {
    fn drop(&mut self) {
        unsafe { g_object_unref(self.ptr as *mut c_void) };
    }
}

/// RAII owner for a [`VipsArrayDouble`] allocated by `vips_array_double_new`.
struct DoubleArray {
    ptr: *mut VipsArrayDouble,
}

impl DoubleArray {
    fn new(values: &[f64]) -> Result<Self> {
        let len = c_int::try_from(values.len())
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| {
                SharpError::InvalidArgument("colour array length is invalid".to_string())
            })?;
        let ptr = unsafe { vips_array_double_new(values.as_ptr(), len) };
        if ptr.is_null() {
            return Err(vips_error("array"));
        }
        Ok(Self { ptr })
    }
}

impl Drop for DoubleArray {
    fn drop(&mut self) {
        unsafe { vips_area_unref(self.ptr) };
    }
}

/// Runs an operation that produces an image through an out pointer.
fn operation(name: &'static str, call: impl FnOnce(*mut *mut VipsImage) -> c_int) -> Result<Image> {
    let mut out = null_mut();
    if call(&mut out) != 0 || out.is_null() {
        return Err(vips_error(name));
    }
    Ok(Image { ptr: out })
}

impl Image {
    /// Reads an image's header. Pixels aren't decoded until something needs them.
    /// `options` is a libvips option string such as `access=sequential,shrink=4`.
    pub(crate) fn load(
        source: &Source,
        options: &CStr,
        cancel: Option<&CancelToken>,
    ) -> Result<Self> {
        let ptr = unsafe { vips_image_new_from_source(source.ptr, options.as_ptr(), END) };
        if ptr.is_null() {
            if let Some(error) = source.take_io_error() {
                clear_errors();
                return Err(SharpError::StreamIo(error));
            }
            if let Some(reason) = cancel.and_then(CancelToken::reason) {
                clear_errors();
                return Err(reason.into_error());
            }
            return Err(vips_error("load"));
        }
        Ok(Self { ptr })
    }

    /// Decodes the whole image into memory, which allows random access to it.
    pub(crate) fn copy_memory(&self, cancel: Option<&CancelToken>) -> Result<Self> {
        let _guard = match cancel {
            Some(token) => Some(token.attach(self)?),
            None => None,
        };
        let ptr = unsafe { vips_image_copy_memory(self.ptr) };
        if ptr.is_null() {
            if let Some(reason) = cancel.and_then(CancelToken::reason) {
                clear_errors();
                return Err(reason.into_error());
            }
            return Err(vips_error("decode"));
        }
        Ok(Self { ptr })
    }

    pub(crate) fn width(&self) -> i32 {
        unsafe { vips_image_get_width(self.ptr) }
    }

    pub(crate) fn height(&self) -> i32 {
        unsafe { vips_image_get_height(self.ptr) }
    }

    pub(crate) fn bands(&self) -> i32 {
        unsafe { vips_image_get_bands(self.ptr) }
    }

    pub(crate) fn has_alpha(&self) -> bool {
        unsafe { vips_image_hasalpha(self.ptr) != 0 }
    }

    pub(crate) fn pages(&self) -> i32 {
        unsafe { vips_image_get_n_pages(self.ptr) }
    }

    pub(crate) fn page_height(&self) -> i32 {
        unsafe { vips_image_get_page_height(self.ptr) }
    }

    /// Sets the `page-height` metadata on a shallow copy (used for animated multi-page images).
    pub(crate) fn with_page_height(self, page_height: i32) -> Result<Self> {
        let copy = operation("copy", |out| unsafe { vips_copy(self.ptr, out, END) })?;
        unsafe { vips_image_set_int(copy.ptr, c"page-height".as_ptr(), page_height) };
        Ok(copy)
    }

    pub(crate) fn interpretation(&self) -> i32 {
        unsafe { vips_image_get_interpretation(self.ptr) }
    }

    pub(crate) fn is_16_bit(&self) -> bool {
        matches!(
            self.interpretation(),
            VIPS_INTERPRETATION_RGB16 | VIPS_INTERPRETATION_GREY16
        )
    }

    pub(crate) fn is_cmyk(&self) -> bool {
        self.interpretation() == VIPS_INTERPRETATION_CMYK
    }

    pub(crate) fn is_labs_or_grey16(&self) -> bool {
        matches!(
            self.interpretation(),
            VIPS_INTERPRETATION_LABS | VIPS_INTERPRETATION_GREY16
        )
    }

    pub(crate) fn has_icc_profile(&self) -> bool {
        unsafe { vips_image_get_typeof(self.ptr, c"icc-profile-data".as_ptr()) != 0 }
    }

    /// The EXIF orientation tag, if the image has one.
    pub(crate) fn orientation(&self) -> Option<u8> {
        unsafe {
            if vips_image_get_typeof(self.ptr, c"orientation".as_ptr()) == 0 {
                return None;
            }
            u8::try_from(vips_image_get_orientation(self.ptr)).ok()
        }
    }

    /// The name of the libvips loader that decoded this image, such as `jpegload_source`.
    pub(crate) fn loader(&self) -> Option<String> {
        let mut value = null();
        unsafe {
            if vips_image_get_string(self.ptr, c"vips-loader".as_ptr(), &mut value) != 0
                || value.is_null()
            {
                return None;
            }
            Some(CStr::from_ptr(value).to_string_lossy().into_owned())
        }
    }

    pub(crate) fn resize(&self, hscale: f64, vscale: f64) -> Result<Self> {
        operation("resize", |out| unsafe {
            vips_resize(self.ptr, out, hscale, c"vscale".as_ptr(), vscale, END)
        })
    }

    pub(crate) fn extract(&self, left: i32, top: i32, width: i32, height: i32) -> Result<Self> {
        operation("extract", |out| unsafe {
            vips_extract_area(self.ptr, out, left, top, width, height, END)
        })
    }

    pub(crate) fn embed(
        &self,
        left: i32,
        top: i32,
        width: i32,
        height: i32,
        background: &[f64],
    ) -> Result<Self> {
        let colour = DoubleArray::new(background)?;
        operation("embed", |out| unsafe {
            vips_embed(
                self.ptr,
                out,
                left,
                top,
                width,
                height,
                c"extend".as_ptr(),
                VIPS_EXTEND_BACKGROUND,
                c"background".as_ptr(),
                colour.ptr,
                END,
            )
        })
    }

    /// `angle` is one of the `VIPS_ANGLE_*` constants.
    pub(crate) fn rotate(&self, angle: c_int) -> Result<Self> {
        operation("rotate", |out| unsafe {
            vips_rot(self.ptr, out, angle, END)
        })
    }

    /// Rotates by an arbitrary clockwise angle in degrees, filling exposed corners
    /// with `background`.
    pub(crate) fn rotate_angle(&self, angle: f64, background: &[f64]) -> Result<Self> {
        let colour = DoubleArray::new(background)?;
        operation("rotate", |out| unsafe {
            vips_rotate(
                self.ptr,
                out,
                angle,
                c"background".as_ptr(),
                colour.ptr,
                END,
            )
        })
    }

    /// Finds the bounding box `(left, top, width, height)` of the non-background region.
    pub(crate) fn find_trim(
        &self,
        threshold: f64,
        background: Option<&[f64]>,
    ) -> Result<(i32, i32, i32, i32)> {
        let (mut left, mut top, mut width, mut height) = (0, 0, 0, 0);
        let status = match background {
            Some(bg) => {
                let colour = DoubleArray::new(bg)?;
                unsafe {
                    vips_find_trim(
                        self.ptr,
                        &mut left,
                        &mut top,
                        &mut width,
                        &mut height,
                        c"threshold".as_ptr(),
                        threshold,
                        c"background".as_ptr(),
                        colour.ptr,
                        END,
                    )
                }
            }
            None => unsafe {
                vips_find_trim(
                    self.ptr,
                    &mut left,
                    &mut top,
                    &mut width,
                    &mut height,
                    c"threshold".as_ptr(),
                    threshold,
                    END,
                )
            },
        };
        if status != 0 {
            return Err(vips_error("trim"));
        }
        Ok((left, top, width, height))
    }

    /// Flattens any alpha band onto a solid `background` colour.
    pub(crate) fn flatten(&self, background: &[f64]) -> Result<Self> {
        if !self.has_alpha() {
            return operation("copy", |out| unsafe { vips_copy(self.ptr, out, END) });
        }
        let colour = DoubleArray::new(background)?;
        operation("flatten", |out| unsafe {
            vips_flatten(self.ptr, out, c"background".as_ptr(), colour.ptr, END)
        })
    }

    /// Adjusts brightness (multiplier), saturation (multiplier), and hue (degrees) in LCh space,
    /// preserving any alpha band.
    pub(crate) fn modulate(self, brightness: f64, saturation: f64, hue: f64) -> Result<Self> {
        let srgb = self.into_srgb()?;
        let (colour, alpha) = if srgb.has_alpha() {
            let bands = srgb.bands();
            let c = operation("extract band", |out| unsafe {
                vips_extract_band(srgb.ptr, out, 0, c"n".as_ptr(), bands - 1, END)
            })?;
            let a = operation("extract band", |out| unsafe {
                vips_extract_band(srgb.ptr, out, bands - 1, c"n".as_ptr(), 1, END)
            })?;
            (c, Some(a))
        } else {
            (srgb, None)
        };

        let lch = operation("colourspace", |out| unsafe {
            vips_colourspace(colour.ptr, out, VIPS_INTERPRETATION_LCH, END)
        })?;
        let a = [brightness, saturation, 1.0];
        let b = [0.0, 0.0, hue];
        let adjusted = operation("modulate", |out| unsafe {
            vips_linear(lch.ptr, out, a.as_ptr(), b.as_ptr(), 3, END)
        })?;
        let back = operation("colourspace", |out| unsafe {
            vips_colourspace(
                adjusted.ptr,
                out,
                VIPS_INTERPRETATION_sRGB,
                c"source_space".as_ptr(),
                VIPS_INTERPRETATION_LCH,
                END,
            )
        })?;
        match alpha {
            Some(alpha) => operation("bandjoin", |out| unsafe {
                vips_bandjoin2(back.ptr, alpha.ptr, out, END)
            }),
            None => Ok(back),
        }
    }

    pub(crate) fn flip_vertical(&self) -> Result<Self> {
        operation("flip", |out| unsafe {
            vips_flip(self.ptr, out, VIPS_DIRECTION_VERTICAL, END)
        })
    }

    pub(crate) fn flip_horizontal(&self) -> Result<Self> {
        operation("flop", |out| unsafe {
            vips_flip(self.ptr, out, VIPS_DIRECTION_HORIZONTAL, END)
        })
    }

    pub(crate) fn auto_orient(&self) -> Result<Self> {
        operation("auto-orient", |out| unsafe {
            vips_autorot(self.ptr, out, END)
        })
    }

    pub(crate) fn add_alpha(&self) -> Result<Self> {
        operation("add alpha", |out| unsafe {
            vips_addalpha(self.ptr, out, END)
        })
    }

    /// Runs `work` with alpha premultiplied, so that transparent pixels don't
    /// bleed their colour into opaque neighbours when pixels are blended.
    pub(crate) fn premultiplied(&self, work: impl FnOnce(&Self) -> Result<Self>) -> Result<Self> {
        let format = unsafe { vips_image_get_format(self.ptr) };
        let premultiplied = operation("premultiply", |out| unsafe {
            vips_premultiply(self.ptr, out, END)
        })?
        .cast(format)?;
        let worked = work(&premultiplied)?;
        operation("unpremultiply", |out| unsafe {
            vips_unpremultiply(worked.ptr, out, END)
        })?
        .cast(format)
    }

    fn cast(&self, format: c_int) -> Result<Self> {
        operation("cast", |out| unsafe {
            vips_cast(self.ptr, out, format, END)
        })
    }

    /// Converts to `profile` using the image's embedded ICC profile.
    pub(crate) fn transform_embedded_profile(&self, profile: &CStr) -> Result<Self> {
        let depth: c_int = if self.is_16_bit() { 16 } else { 8 };
        operation("icc transform", |out| unsafe {
            vips_icc_transform(
                self.ptr,
                out,
                profile.as_ptr(),
                c"embedded".as_ptr(),
                1 as c_int,
                c"depth".as_ptr(),
                depth,
                c"intent".as_ptr(),
                VIPS_INTENT_PERCEPTUAL,
                END,
            )
        })
    }

    /// Converts CMYK to `profile` using libvips' built-in CMYK profile.
    pub(crate) fn transform_from_cmyk(&self, profile: &CStr) -> Result<Self> {
        operation("icc transform", |out| unsafe {
            vips_icc_transform(
                self.ptr,
                out,
                profile.as_ptr(),
                c"input_profile".as_ptr(),
                c"cmyk".as_ptr(),
                c"intent".as_ptr(),
                VIPS_INTENT_PERCEPTUAL,
                END,
            )
        })
    }

    /// Converts to 8-bit sRGB, which is what sharp outputs by default.
    pub(crate) fn into_srgb(self) -> Result<Self> {
        let source = self.interpretation();
        if source == VIPS_INTERPRETATION_sRGB {
            return Ok(self);
        }
        operation("colourspace", |out| unsafe {
            vips_colourspace(
                self.ptr,
                out,
                VIPS_INTERPRETATION_sRGB,
                c"source_space".as_ptr(),
                source,
                END,
            )
        })
    }

    /// Converts to single-band greyscale (`B_W`), preserving any alpha band.
    pub(crate) fn into_grayscale(self) -> Result<Self> {
        let source = self.interpretation();
        if source == VIPS_INTERPRETATION_B_W {
            return Ok(self);
        }
        operation("grayscale", |out| unsafe {
            vips_colourspace(
                self.ptr,
                out,
                VIPS_INTERPRETATION_B_W,
                c"source_space".as_ptr(),
                source,
                END,
            )
        })
    }

    /// Applies a Gaussian blur with standard deviation `sigma`.
    pub(crate) fn blur(&self, sigma: f64) -> Result<Self> {
        operation("blur", |out| unsafe {
            vips_gaussblur(self.ptr, out, sigma, END)
        })
    }

    /// Sharpens using an unsharp mask with standard deviation `sigma`.
    pub(crate) fn sharpen(&self, sigma: f64) -> Result<Self> {
        operation("sharpen", |out| unsafe {
            vips_sharpen(self.ptr, out, c"sigma".as_ptr(), sigma, END)
        })
    }

    /// Inverts colour channels while keeping any alpha channel intact.
    pub(crate) fn negate(&self) -> Result<Self> {
        if !self.has_alpha() {
            return operation("negate", |out| unsafe { vips_invert(self.ptr, out, END) });
        }
        let bands = self.bands();
        let colour = operation("extract band", |out| unsafe {
            vips_extract_band(self.ptr, out, 0, c"n".as_ptr(), bands - 1, END)
        })?;
        let alpha = operation("extract band", |out| unsafe {
            vips_extract_band(self.ptr, out, bands - 1, c"n".as_ptr(), 1, END)
        })?;
        let inverted = operation("negate", |out| unsafe { vips_invert(colour.ptr, out, END) })?;
        operation("bandjoin", |out| unsafe {
            vips_bandjoin2(inverted.ptr, alpha.ptr, out, END)
        })
    }

    /// Multiplies the alpha channel by `opacity` (`0.0..=1.0`), adding an alpha
    /// channel first if the image does not already have one.
    pub(crate) fn with_opacity(self, opacity: f32) -> Result<Self> {
        let image = if self.has_alpha() {
            self
        } else {
            self.add_alpha()?
        };
        let bands = image.bands();
        let format = unsafe { vips_image_get_format(image.ptr) };
        let colour = operation("extract band", |out| unsafe {
            vips_extract_band(image.ptr, out, 0, c"n".as_ptr(), bands - 1, END)
        })?;
        let alpha = operation("extract band", |out| unsafe {
            vips_extract_band(image.ptr, out, bands - 1, c"n".as_ptr(), 1, END)
        })?;
        let scaled = operation("opacity", |out| unsafe {
            vips_linear1(alpha.ptr, out, f64::from(opacity), 0.0, END)
        })?
        .cast(format)?;
        operation("bandjoin", |out| unsafe {
            vips_bandjoin2(colour.ptr, scaled.ptr, out, END)
        })
    }

    /// Composites `overlay` onto `self` at `(x, y)` using `blend_mode` (`VIPS_BLEND_MODE_*`).
    pub(crate) fn composite2(
        &self,
        overlay: &Self,
        blend_mode: c_int,
        x: i32,
        y: i32,
    ) -> Result<Self> {
        operation("composite", |out| unsafe {
            vips_composite2(
                self.ptr,
                overlay.ptr,
                out,
                blend_mode,
                c"x".as_ptr(),
                x as c_int,
                c"y".as_ptr(),
                y as c_int,
                c"compositing_space".as_ptr(),
                VIPS_INTERPRETATION_sRGB,
                c"premultiplied".as_ptr(),
                0 as gboolean,
                END,
            )
        })
    }

    /// Sets string metadata fields (such as `exif-ifd0-Copyright`) on a shallow copy.
    pub(crate) fn with_string_metadata(self, entries: &[(CString, CString)]) -> Result<Self> {
        if entries.is_empty() {
            return Ok(self);
        }
        let copy = operation("copy", |out| unsafe { vips_copy(self.ptr, out, END) })?;
        for (name, value) in entries {
            unsafe { vips_image_set_string(copy.ptr, name.as_ptr(), value.as_ptr()) };
        }
        Ok(copy)
    }

    /// Reads a string metadata field, if present.
    #[allow(dead_code)]
    pub(crate) fn get_string_metadata(&self, name: &CStr) -> Option<String> {
        let mut value = null();
        unsafe {
            if vips_image_get_string(self.ptr, name.as_ptr(), &mut value) != 0 || value.is_null() {
                return None;
            }
            Some(CStr::from_ptr(value).to_string_lossy().into_owned())
        }
    }

    /// Removes the EXIF orientation. `keep=none` doesn't stop the AVIF encoder from
    /// writing it, which would make decoders turn the image a second time.
    pub(crate) fn without_orientation(self) -> Result<Self> {
        if self.orientation().is_none() {
            return Ok(self);
        }
        // Metadata changes need a new image, as others may be sharing this one.
        let copy = operation("copy", |out| unsafe { vips_copy(self.ptr, out, END) })?;
        unsafe { vips_image_remove(copy.ptr, c"orientation".as_ptr()) };
        Ok(copy)
    }

    /// Encodes to a libvips save string such as `.jpg[Q=80]`. Pixels are computed as
    /// they're written, so this is also where decoding and resizing failures appear.
    pub(crate) fn encode(
        &self,
        save_string: &CStr,
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<u8>> {
        struct GMem(*mut c_void);
        impl Drop for GMem {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe { g_free(self.0) };
                }
            }
        }

        let _guard = match cancel {
            Some(token) => Some(token.attach(self)?),
            None => None,
        };
        let mut buffer = GMem(null_mut());
        let mut length = 0;
        unsafe {
            let status = vips_image_write_to_buffer(
                self.ptr,
                save_string.as_ptr(),
                &mut buffer.0,
                &mut length,
                END,
            );
            if status != 0 || buffer.0.is_null() {
                if let Some(reason) = cancel.and_then(CancelToken::reason) {
                    clear_errors();
                    return Err(reason.into_error());
                }
                return Err(vips_error("process"));
            }
            if let Some(reason) = cancel.and_then(CancelToken::reason) {
                clear_errors();
                return Err(reason.into_error());
            }
            Ok(std::slice::from_raw_parts(buffer.0 as *const u8, length).to_vec())
        }
    }

    /// Encodes to a libvips save string such as `.jpg[Q=80]` and streams the
    /// encoded bytes directly into `writer` via `VipsTargetCustom`.
    pub(crate) fn encode_to_writer(
        &self,
        save_string: &CStr,
        writer: &mut dyn std::io::Write,
        cancel: Option<&CancelToken>,
    ) -> Result<()> {
        let _guard = match cancel {
            Some(token) => Some(token.attach(self)?),
            None => None,
        };
        let mut state = Box::new(CustomWriteState {
            writer,
            error: None,
            aborted: false,
        });
        let state_ptr = (&mut *state) as *mut CustomWriteState<'_> as *mut c_void;
        let target = Target::new_custom(state_ptr)?;
        let status = unsafe {
            vips_image_write_to_target(
                self.ptr,
                save_string.as_ptr(),
                target.ptr as *mut VipsTarget,
                END,
            )
        };
        // Release the VipsTargetCustom before inspecting or dropping `state`
        // so libvips can never invoke callbacks after `state` is freed.
        drop(target);

        if let Some(error) = state.error.take() {
            clear_errors();
            return Err(SharpError::StreamIo(error));
        }
        if let Some(reason) = cancel.and_then(CancelToken::reason) {
            clear_errors();
            return Err(reason.into_error());
        }
        if status != 0 {
            return Err(vips_error("process"));
        }
        Ok(())
    }
}

struct CustomWriteState<'a> {
    writer: &'a mut dyn std::io::Write,
    error: Option<std::io::Error>,
    aborted: bool,
}

impl CustomWriteState<'_> {
    fn set_error(&mut self, error: std::io::Error) {
        if is_aborted_by_cancel(&error) {
            self.aborted = true;
            return;
        }
        if self.error.is_none() {
            self.error = Some(error);
        }
    }
}

unsafe extern "C" fn custom_target_write(
    _target: *mut VipsTargetCustom,
    data: *const c_void,
    length: gint64,
    user_data: *mut c_void,
) -> gint64 {
    unsafe {
        if length <= 0 {
            return 0;
        }
        if data.is_null() || user_data.is_null() {
            return -1;
        }
        let state = &mut *(user_data as *mut CustomWriteState<'_>);
        if state.error.is_some() || state.aborted {
            return -1;
        }
        let Ok(len) = isize::try_from(length) else {
            state.set_error(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "write length exceeds isize",
            ));
            return -1;
        };
        let slice = std::slice::from_raw_parts(data as *const u8, len as usize);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            state.writer.write_all(slice)
        }));
        match result {
            Ok(Ok(())) => length,
            Ok(Err(err)) => {
                state.set_error(err);
                -1
            }
            Err(_) => {
                state.set_error(std::io::Error::other("output writer panicked"));
                -1
            }
        }
    }
}

unsafe extern "C" fn custom_target_end(
    _target: *mut VipsTargetCustom,
    user_data: *mut c_void,
) -> c_int {
    unsafe {
        if user_data.is_null() {
            return -1;
        }
        let state = &mut *(user_data as *mut CustomWriteState<'_>);
        if state.error.is_some() || state.aborted {
            return -1;
        }
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| state.writer.flush()));
        match result {
            Ok(Ok(())) => 0,
            Ok(Err(err)) => {
                state.set_error(err);
                -1
            }
            Err(_) => {
                state.set_error(std::io::Error::other("output writer panicked on flush"));
                -1
            }
        }
    }
}

struct Target {
    ptr: *mut VipsTargetCustom,
}

impl Drop for Target {
    fn drop(&mut self) {
        unsafe { g_object_unref(self.ptr as *mut c_void) };
    }
}

impl Target {
    fn new_custom(state_ptr: *mut c_void) -> Result<Self> {
        unsafe {
            let ptr = vips_target_custom_new();
            if ptr.is_null() {
                return Err(vips_error("process"));
            }
            let target = Self { ptr };
            let write_cb: GCallback = std::mem::transmute::<
                unsafe extern "C" fn(
                    *mut VipsTargetCustom,
                    *const c_void,
                    gint64,
                    *mut c_void,
                ) -> gint64,
                GCallback,
            >(custom_target_write);
            if g_signal_connect_data(
                ptr as *mut c_void,
                c"write".as_ptr(),
                write_cb,
                state_ptr,
                None,
                0,
            ) == 0
            {
                return Err(vips_error("process"));
            }
            let end_cb: GCallback = std::mem::transmute::<
                unsafe extern "C" fn(*mut VipsTargetCustom, *mut c_void) -> c_int,
                GCallback,
            >(custom_target_end);
            if g_signal_connect_data(
                ptr as *mut c_void,
                c"end".as_ptr(),
                end_cb,
                state_ptr,
                None,
                0,
            ) == 0
            {
                return Err(vips_error("process"));
            }
            Ok(target)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_array_rejects_empty_slice_without_calling_vips_area_unref_on_null() {
        init().unwrap();
        let err = DoubleArray::new(&[]);
        assert!(matches!(err, Err(SharpError::InvalidArgument(_))));
        let valid = DoubleArray::new(&[0.0, 128.0, 255.0]).unwrap();
        assert!(!valid.ptr.is_null());
    }

    #[test]
    fn with_vips_clears_log_tls_on_panic_and_ignores_logs_outside_pipeline() {
        init().unwrap();
        LAST_LOG_MESSAGE.with(|last| *last.borrow_mut() = None);

        unsafe {
            remember_log_message(
                c"VIPS".as_ptr(),
                G_LOG_LEVEL_WARNING,
                c"outside pipeline".as_ptr(),
                null_mut(),
            );
        }
        assert!(LAST_LOG_MESSAGE.with(|last| last.borrow().is_none()));

        let panicked = std::panic::catch_unwind(|| {
            let _ = with_vips::<()>(|| {
                unsafe {
                    remember_log_message(
                        c"VIPS".as_ptr(),
                        G_LOG_LEVEL_WARNING,
                        c"inside pipeline".as_ptr(),
                        null_mut(),
                    );
                }
                assert_eq!(
                    LAST_LOG_MESSAGE.with(|last| last.borrow().clone()),
                    Some("inside pipeline".to_string())
                );
                panic!("simulated unwind");
            });
        });
        assert!(panicked.is_err());
        assert_eq!(WITH_VIPS_DEPTH.with(|d| d.get()), 0);
        assert!(LAST_LOG_MESSAGE.with(|last| last.borrow().is_none()));
    }
}
