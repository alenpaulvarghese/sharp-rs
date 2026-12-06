//! Turns a [`Sharp`] builder into libvips calls. The order of steps and the
//! sizing rules follow Node's `sharp`.

use crate::Metadata;
use crate::error::{Result, SharpError};
use crate::limits::acquire_pipeline;
use crate::sharp::{Angle, Color, Fit, Format, Input, Op, Overlay, Resize, Sharp};
use crate::vips::{
    CancelReason, CancelToken, Image, Source, clear_errors, release_freed_memory, with_vips,
};
use std::ffi::{CStr, CString};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Sequential access decodes pixels top to bottom as they're needed, rather than
/// holding the whole image in memory. Operations that can't work this way call
/// `prepare_random_access`.
fn load_options(sharp: &Sharp) -> String {
    format!("access=sequential,fail_on={}", sharp.fail_on.to_vips())
}

/// The largest image libvips' SVG loader is asked to rasterize when scaling up.
const MAX_SVG_DIMENSION: f64 = 32767.0;

/// The image being worked on, and whether it can only be read from top to bottom.
struct Stream {
    image: Image,
    sequential: bool,
    keep_grayscale: bool,
}

impl Stream {
    /// Decodes into memory if needed. Resizing first means there's less to hold.
    fn prepare_random_access(&mut self, cancel: Option<&CancelToken>) -> Result<()> {
        if self.sequential {
            self.image = self.image.copy_memory(cancel)?;
            self.sequential = false;
        }
        Ok(())
    }
}

/// Background timer that triggers `token` if the pipeline does not finish
/// before `duration` elapses. Dropping the guard wakes and joins the thread
/// immediately so finished pipelines never leak threads.
struct Watchdog {
    state: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Watchdog {
    fn start(duration: Duration, token: CancelToken) -> Self {
        let state = Arc::new((Mutex::new(false), Condvar::new()));
        let thread_state = Arc::clone(&state);
        let handle = std::thread::Builder::new()
            .name("sharp-timeout".into())
            .spawn(move || {
                let (lock, cvar) = &*thread_state;
                let mut done = lock.lock().unwrap_or_else(PoisonError::into_inner);
                let Some(deadline) = Instant::now().checked_add(duration) else {
                    return;
                };
                while !*done {
                    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                        break;
                    };
                    if remaining.is_zero() {
                        break;
                    }
                    let (guard, wait_result) = cvar
                        .wait_timeout(done, remaining)
                        .unwrap_or_else(PoisonError::into_inner);
                    done = guard;
                    if wait_result.timed_out() && !*done {
                        break;
                    }
                }
                if !*done {
                    token.cancel(CancelReason::TimedOut);
                }
            })
            .ok();
        Self { state, handle }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.state;
        {
            let mut done = lock.lock().unwrap_or_else(PoisonError::into_inner);
            *done = true;
            cvar.notify_one();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn check_cancel(cancel: Option<&CancelToken>) -> Result<()> {
    if let Some(token) = cancel {
        token.check()?;
    }
    Ok(())
}

/// Runs the pipeline. `preferred` is the format to use if the builder didn't
/// set one; with neither, the image is re-encoded in its input format.
pub(crate) fn run(sharp: &Sharp, preferred: Option<Format>) -> Result<Vec<u8>> {
    run_cancellable(sharp, preferred, None)
}

/// Runs the pipeline with an optional external [`CancelToken`] (used by async
/// futures to abort `libvips` when dropped) in addition to any configured
/// [`Sharp::timeout`].
pub(crate) fn run_cancellable(
    sharp: &Sharp,
    preferred: Option<Format>,
    external_cancel: Option<CancelToken>,
) -> Result<Vec<u8>> {
    run_with_encoder(
        sharp,
        preferred,
        external_cancel,
        |image, save_string, cancel| image.encode(save_string, cancel),
    )
}

/// Runs the pipeline and streams encoded bytes directly into `writer`.
pub(crate) fn run_to_writer(
    sharp: &Sharp,
    preferred: Option<Format>,
    writer: &mut dyn std::io::Write,
) -> Result<()> {
    run_to_writer_cancellable(sharp, preferred, writer, None)
}

/// Runs the pipeline with an optional external [`CancelToken`] and streams
/// encoded bytes directly into `writer`.
pub(crate) fn run_to_writer_cancellable(
    sharp: &Sharp,
    preferred: Option<Format>,
    writer: &mut dyn std::io::Write,
    external_cancel: Option<CancelToken>,
) -> Result<()> {
    run_with_encoder(
        sharp,
        preferred,
        external_cancel,
        |image, save_string, cancel| image.encode_to_writer(save_string, writer, cancel),
    )
}

fn run_with_encoder<T>(
    sharp: &Sharp,
    preferred: Option<Format>,
    external_cancel: Option<CancelToken>,
    encode: impl FnOnce(&Image, &CStr, Option<&CancelToken>) -> Result<T>,
) -> Result<T> {
    validate(sharp)?;
    check_cancel(external_cancel.as_ref())?;

    let deadline = sharp
        .timeout
        .and_then(|duration| Instant::now().checked_add(duration));
    let _permit = acquire_pipeline(deadline).ok_or(SharpError::TimedOut)?;
    check_cancel(external_cancel.as_ref())?;

    let cancel = match (external_cancel, deadline) {
        (Some(token), _) => Some(token),
        (None, Some(_)) => Some(CancelToken::new()),
        (None, None) => None,
    };

    let watchdog = match (deadline, cancel.as_ref()) {
        (Some(deadline), Some(token)) => {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
                .ok_or(SharpError::TimedOut)?;
            Some(Watchdog::start(remaining, token.clone()))
        }
        _ => None,
    };

    let output = with_vips(|| {
        let cancel_ref = cancel.as_ref();
        check_cancel(cancel_ref)?;
        let Opened { source, _svg_lock } = open(sharp, cancel_ref)?;
        let result = (|| {
            let mut base_options = load_options(sharp);
            if sharp.animated
                && let Ok(loader) = source.loader(cancel_ref)
                && matches!(format_name(&loader), "gif" | "webp")
            {
                base_options.push_str(",n=-1");
            }
            let input = Image::load(
                &source,
                &CString::new(base_options.as_str()).expect("no NUL bytes"),
                cancel_ref,
            )?;
            check_input_limits(&input, sharp)?;
            let format = match sharp.format.or(preferred) {
                Some(format) => format,
                None => input_format(&input)?,
            };
            let save_string = save_string(format, sharp.quality, sharp)?;
            let exif_entries = prepare_exif(&sharp.exif)?;
            let base_has_svg_lock = _svg_lock.is_some();

            let orientation = input
                .orientation()
                .filter(|_| sharp.auto_orient)
                .filter(|o| *o > 1);
            // Non-seekable streams (VipsSourceCustom) cannot be rewound for a
            // second Image::load; libvips buffers the header for format detection
            // plus the first load, so skip the shrink-on-load reload here.
            // Also skip reload for multi-page animations so frame heights stay aligned.
            let input = if source.is_seekable() && !(sharp.animated && input.pages() > 1) {
                match shrink_on_load_option(&input, orientation, sharp)? {
                    Some(shrink) => {
                        check_cancel(cancel_ref)?;
                        drop(input);
                        let options = format!("{base_options},{shrink}");
                        let reloaded = Image::load(
                            &source,
                            &CString::new(options).expect("no NUL bytes"),
                            cancel_ref,
                        )?;
                        // SVG is rendered at the new scale, which can make it larger.
                        check_input_limits(&reloaded, sharp)?;
                        reloaded
                    }
                    None => input,
                }
            } else {
                input
            };

            let mut stream = Stream {
                image: input,
                sequential: true,
                keep_grayscale: false,
            };
            if orientation.is_some() {
                stream.prepare_random_access(cancel_ref)?;
                stream.image = stream.image.auto_orient()?;
            }
            stream.image = to_working_colourspace(stream.image)?;
            for op in &sharp.ops {
                check_cancel(cancel_ref)?;
                stream = apply(stream, op, sharp, base_has_svg_lock, cancel_ref)?;
            }
            // A local rather than a temporary, because temporaries in a block's final
            // expression outlive its locals, and this must be released before the SVG lock.
            let mut image = if stream.keep_grayscale {
                stream.image
            } else {
                stream.image.into_srgb()?
            };
            if !sharp.keep_metadata || sharp.auto_orient {
                image = image.without_orientation()?;
            }
            let image = image.with_string_metadata(&exif_entries)?;
            encode(&image, &save_string, cancel_ref)
        })();
        if let Some(error) = source.take_io_error() {
            clear_errors();
            return Err(SharpError::StreamIo(error));
        }
        if result.is_err()
            && let Some(reason) = cancel_ref.and_then(CancelToken::reason)
        {
            clear_errors();
            return Err(reason.into_error());
        }
        result
    });
    drop(watchdog);
    if output.is_ok() {
        clear_errors();
    }
    release_freed_memory();
    output
}

pub(crate) fn metadata(sharp: &Sharp) -> Result<Metadata> {
    metadata_cancellable(sharp, None)
}

#[cfg_attr(not(feature = "tokio"), allow(dead_code))]
pub(crate) fn metadata_cancellable(
    sharp: &Sharp,
    external_cancel: Option<CancelToken>,
) -> Result<Metadata> {
    let cancel_ref = external_cancel.as_ref();
    let output = with_vips(|| {
        check_cancel(cancel_ref)?;
        let Opened { source, _svg_lock } = open(sharp, cancel_ref)?;
        let result = (|| {
            let image = Image::load(&source, c"", cancel_ref)?;
            Ok(Metadata {
                format: image
                    .loader()
                    .as_deref()
                    .map(format_name)
                    .unwrap_or_default()
                    .to_string(),
                width: image.width() as u32,
                height: image.height() as u32,
                channels: image.bands() as u32,
                has_alpha: image.has_alpha(),
                orientation: image.orientation(),
                pages: image.pages() as u32,
            })
        })();
        if let Some(error) = source.take_io_error() {
            clear_errors();
            return Err(SharpError::StreamIo(error));
        }
        if result.is_err()
            && let Some(reason) = cancel_ref.and_then(CancelToken::reason)
        {
            clear_errors();
            return Err(reason.into_error());
        }
        result
    });
    if output.is_ok() {
        clear_errors();
    }
    output
}

fn check_input_limits(image: &Image, sharp: &Sharp) -> Result<()> {
    let (channels, channel_limit) = (image.bands() as u32, sharp.limit_input_channels);
    if channel_limit > 0 && channels > channel_limit {
        return Err(SharpError::TooManyChannels {
            channels,
            limit: channel_limit,
        });
    }

    let limit = sharp.limit_input_pixels;
    if limit == 0 {
        return Ok(());
    }
    let (width, height) = (image.width() as u32, image.height() as u32);
    if width.max(height) > MAX_INPUT_DIMENSION {
        return Err(SharpError::InputDimensionsTooLarge {
            width,
            height,
            limit: MAX_INPUT_DIMENSION,
        });
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > limit {
        return Err(SharpError::InputTooLarge { pixels, limit });
    }
    Ok(())
}

/// Checks the size a resize would reach, including before any crop and after any
/// padding, as both of those stages have to be computed.
fn check_output_limit(
    (width, height): (i32, i32),
    (hshrink, vshrink): (f64, f64),
    (target_width, target_height): (Option<i32>, Option<i32>),
    sharp: &Sharp,
) -> Result<()> {
    if sharp.limit_output_pixels == 0 {
        return Ok(());
    }
    let scaled_width = (f64::from(width) / hshrink).round();
    let scaled_height = (f64::from(height) / vshrink).round();
    let canvas_width = f64::from(target_width.unwrap_or(0)).max(scaled_width);
    let canvas_height = f64::from(target_height.unwrap_or(0)).max(scaled_height);
    let largest = if sharp.fit == Fit::Contain {
        canvas_width * canvas_height
    } else {
        scaled_width * scaled_height
    };
    if largest > sharp.limit_output_pixels as f64 {
        return Err(SharpError::OutputTooLarge {
            pixels: largest as u64,
            limit: sharp.limit_output_pixels,
        });
    }
    Ok(())
}

/// Formats that may reach a decoder. A system libvips can have many more loaders
/// (ImageMagick, PDF and others), which shouldn't be reachable by a crafted upload.
const ACCEPTED_FORMATS: [&str; 6] = ["jpeg", "png", "webp", "heif", "gif", "tiff"];

/// Held while an SVG is being parsed and rendered. libvips' parser reports errors
/// through global state, so concurrent failures corrupt the heap and abort the process.
static SVG_LOCK: Mutex<()> = Mutex::new(());

struct Opened {
    source: Source,
    _svg_lock: Option<MutexGuard<'static, ()>>,
}

/// Opens the input, checking its format before any parser runs.
fn open(sharp: &Sharp, cancel: Option<&CancelToken>) -> Result<Opened> {
    open_input(&sharp.input, sharp.allow_svg, false, cancel)
}

fn open_input(
    input: &Input,
    allow_svg: bool,
    svg_locked: bool,
    cancel: Option<&CancelToken>,
) -> Result<Opened> {
    let source = match input {
        Input::Path(path) => Source::from_path(path)?,
        Input::Bytes(bytes) if bytes.is_empty() => {
            return Err(SharpError::InvalidArgument(
                "input buffer is empty".to_string(),
            ));
        }
        Input::Bytes(bytes) => Source::from_bytes(bytes)?,
        Input::Reader(slot) => {
            let reader = slot.take(cancel)?;
            Source::from_reader(reader)?
        }
    };

    let loader = source.loader(cancel)?;
    let format = format_name(&loader);
    let _svg_lock = if format == "svg" && allow_svg {
        if svg_locked {
            None
        } else {
            Some(SVG_LOCK.lock().unwrap_or_else(PoisonError::into_inner))
        }
    } else if ACCEPTED_FORMATS.contains(&format) {
        None
    } else {
        clear_errors();
        return Err(SharpError::UnsupportedInput {
            format: format.to_string(),
        });
    };
    Ok(Opened { source, _svg_lock })
}

/// More than this overflows the stack, as libvips evaluates and frees a pipeline
/// recursively. That happens at around 1,400 operations, and nothing useful needs 64.
const MAX_OPERATIONS: usize = 64;

/// Decoders allocate buffers based on width, so a file of a few hundred bytes
/// claiming to be 16,000,000 x 16 can use gigabytes, despite passing a pixel limit.
const MAX_INPUT_DIMENSION: u32 = 65535;

fn validate(sharp: &Sharp) -> Result<()> {
    let invalid = |message: String| Err(SharpError::InvalidArgument(message));

    if sharp.ops.len() > MAX_OPERATIONS {
        return invalid(format!(
            "a pipeline can have at most {MAX_OPERATIONS} operations, got {}",
            sharp.ops.len()
        ));
    }

    for op in &sharp.ops {
        match op {
            Op::Resize(Resize { width, height }) => {
                if *width == Some(0) || *height == Some(0) {
                    return invalid("resize dimensions must be greater than zero".to_string());
                }
                check_coordinates(&[width.unwrap_or(1), height.unwrap_or(1)])?;
            }
            Op::Extract {
                left,
                top,
                width,
                height,
            } => {
                if *width == 0 || *height == 0 {
                    return invalid("extract dimensions must be greater than zero".to_string());
                }
                check_coordinates(&[*left, *top, *width, *height])?;
            }
            Op::Blur(sigma) => {
                if !sigma.is_finite() || !(0.3..=1000.0).contains(sigma) {
                    return invalid(format!(
                        "blur sigma must be between 0.3 and 1000.0, got {sigma}"
                    ));
                }
            }
            Op::Sharpen(sigma) => {
                if !sigma.is_finite() || !(0.01..=1000.0).contains(sigma) {
                    return invalid(format!(
                        "sharpen sigma must be between 0.01 and 1000.0, got {sigma}"
                    ));
                }
            }
            Op::RotateAngle(degrees) => {
                if !degrees.is_finite() {
                    return invalid(format!("rotation angle must be finite, got {degrees}"));
                }
            }
            Op::Trim(threshold) => {
                if !threshold.is_finite() || *threshold < 0.0 {
                    return invalid(format!(
                        "trim threshold must be finite and non-negative, got {threshold}"
                    ));
                }
            }
            Op::Extend {
                top,
                right,
                bottom,
                left,
            } => {
                check_coordinates(&[*top, *right, *bottom, *left])?;
            }
            Op::Modulate {
                brightness,
                saturation,
                hue,
            } => {
                if !brightness.is_finite() || *brightness <= 0.0 {
                    return invalid(format!(
                        "modulate brightness must be finite and greater than zero, got {brightness}"
                    ));
                }
                if !saturation.is_finite() || *saturation < 0.0 {
                    return invalid(format!(
                        "modulate saturation must be finite and non-negative, got {saturation}"
                    ));
                }
                if !hue.is_finite() {
                    return invalid(format!("modulate hue must be finite, got {hue}"));
                }
            }
            Op::Composite(overlay) => {
                if let Some(opacity) = overlay.opacity
                    && (!opacity.is_finite() || !(0.0..=1.0).contains(&opacity))
                {
                    return invalid(format!(
                        "overlay opacity must be between 0.0 and 1.0, got {opacity}"
                    ));
                }
            }
            Op::Rotate(_) | Op::Flip | Op::Flop | Op::Grayscale | Op::Negate | Op::Flatten(_) => {}
        }
    }

    prepare_exif(&sharp.exif)?;

    if let Some(quality) = sharp.quality
        && !(1..=100).contains(&quality)
    {
        return invalid(format!("quality must be between 1 and 100, got {quality}"));
    }
    if let Some(timeout) = sharp.timeout
        && timeout.is_zero()
    {
        return invalid("timeout must be greater than zero".to_string());
    }
    Ok(())
}

fn prepare_exif(entries: &[(String, String)]) -> Result<Vec<(CString, CString)>> {
    let mut prepared = Vec::with_capacity(entries.len());
    for (tag, value) in entries {
        let normalized = if tag.starts_with("exif-") {
            tag.clone()
        } else if tag.starts_with("ifd") {
            format!("exif-{tag}")
        } else {
            return Err(SharpError::InvalidArgument(format!(
                "EXIF tag `{tag}` must start with `exif-` or `ifd` (for example `exif-ifd0-Copyright`)"
            )));
        };
        let c_name = CString::new(normalized).map_err(|_| {
            SharpError::InvalidArgument(format!("EXIF tag `{tag}` contains a NUL byte"))
        })?;
        let c_value = CString::new(value.as_str()).map_err(|_| {
            SharpError::InvalidArgument(format!("EXIF value for `{tag}` contains a NUL byte"))
        })?;
        prepared.push((c_name, c_value));
    }
    Ok(prepared)
}

fn check_coordinates(values: &[u32]) -> Result<()> {
    match values.iter().find(|value| i32::try_from(**value).is_err()) {
        Some(value) => Err(SharpError::InvalidArgument(format!("{value} is too large"))),
        None => Ok(()),
    }
}

/// `jpegload_source` -> `jpeg`.
fn format_name(loader: &str) -> &str {
    loader.split("load").next().unwrap_or(loader)
}

fn input_format(image: &Image) -> Result<Format> {
    let loader = image.loader().unwrap_or_default();
    match format_name(&loader) {
        "jpeg" => Ok(Format::Jpeg),
        "png" => Ok(Format::Png),
        "webp" => Ok(Format::Webp),
        "heif" => Ok(Format::Avif),
        other => Err(SharpError::InvalidArgument(format!(
            "`{other}` can't be written back; choose an output format such as .png()"
        ))),
    }
}

/// The encoder defaults match Node's `sharp`, rather than libvips' own.
fn save_string(format: Format, quality: Option<u8>, sharp: &Sharp) -> Result<CString> {
    let quality_or = |default: u8| quality.unwrap_or(default);
    let keep = if sharp.keep_metadata {
        "all"
    } else if !sharp.exif.is_empty() {
        "exif"
    } else {
        "none"
    };
    let save_string = match format {
        Format::Jpeg => format!(
            ".jpg[Q={},subsample-mode=on,optimize-coding=true,keep={keep}]",
            quality_or(80)
        ),
        Format::Webp => format!(".webp[Q={},keep={keep}]", quality_or(80)),
        Format::Avif => format!(".avif[Q={},subsample-mode=off,keep={keep}]", quality_or(50)),
        Format::Png if quality.is_some() => {
            return Err(SharpError::InvalidArgument(
                "PNG is lossless and has no quality setting".to_string(),
            ));
        }
        Format::Png => format!(".png[keep={keep}]"),
        Format::Gif if quality.is_some() => {
            return Err(SharpError::InvalidArgument(
                "GIF is palette-based and has no quality setting".to_string(),
            ));
        }
        Format::Gif => format!(".gif[keep={keep}]"),
    };
    Ok(CString::new(save_string).expect("save strings contain no NUL bytes"))
}

/// Metadata isn't written to the output, so pixels must be converted to sRGB
/// (or P3 for 16-bit images) while the embedded profile is still known.
fn to_working_colourspace(image: Image) -> Result<Image> {
    let profile = if image.is_16_bit() { c"p3" } else { c"srgb" };
    if image.has_icc_profile() && !image.is_labs_or_grey16() {
        // Like sharp, a corrupt profile isn't fatal: the pixels are still usable.
        return Ok(image.transform_embedded_profile(profile).unwrap_or(image));
    }
    if image.is_cmyk() {
        return image.transform_from_cmyk(profile);
    }
    Ok(image)
}

/// JPEG, WebP and SVG decoders can produce a smaller image directly. That's far
/// cheaper than decoding at full size and then resizing, so when the first size
/// change in the pipeline is the resize, returns the option to reload the image with.
/// The factors follow sharp, and the resize then finishes the job as usual.
fn shrink_on_load_option(
    image: &Image,
    orientation: Option<u8>,
    sharp: &Sharp,
) -> Result<Option<String>> {
    // Orientations 5-8 swap the axes, as do quarter turns.
    let mut axes_swapped = matches!(orientation, Some(5..=8));
    let mut first_resize = None;
    for op in &sharp.ops {
        match op {
            Op::Resize(resize) => {
                first_resize = Some(*resize);
                break;
            }
            Op::Extract { .. }
            | Op::Composite(_)
            | Op::Blur(_)
            | Op::Sharpen(_)
            | Op::RotateAngle(_)
            | Op::Trim(_)
            | Op::Extend { .. } => {
                return Ok(None);
            }
            Op::Rotate(Angle::D90 | Angle::D270) => axes_swapped = !axes_swapped,
            Op::Rotate(Angle::D180)
            | Op::Flip
            | Op::Flop
            | Op::Grayscale
            | Op::Negate
            | Op::Flatten(_)
            | Op::Modulate { .. } => {}
        }
    }
    let Some(resize) = first_resize else {
        return Ok(None);
    };

    let (width, height) = if axes_swapped {
        (image.height(), image.width())
    } else {
        (image.width(), image.height())
    };
    let (hshrink, vshrink) = resolve_shrink(
        width,
        height,
        resize.width.map(|width| width as i32),
        resize.height.map(|height| height as i32),
        sharp.fit,
        sharp.without_enlargement,
    );
    let shrink = hshrink.min(vshrink);

    let loader = image.loader().unwrap_or_default();
    Ok(match format_name(&loader) {
        "jpeg" => {
            let factor = if shrink >= 8.0 {
                8
            } else if shrink >= 4.0 {
                4
            } else if shrink >= 2.0 {
                2
            } else {
                1
            };
            // libjpeg has rounding errors when shrinking by exactly the factor.
            let factor = if factor > 1 && shrink as i32 == factor {
                factor / 2
            } else {
                factor
            };
            (factor > 1).then(|| format!("shrink={factor}"))
        }
        "webp" => (shrink > 1.0).then(|| format!("scale={}", 1.0 / shrink)),
        "svg" => {
            if (image.width().max(image.height()) as f64) / shrink > MAX_SVG_DIMENSION {
                return Err(SharpError::InvalidArgument(format!(
                    "SVG can't be scaled beyond {MAX_SVG_DIMENSION}x{MAX_SVG_DIMENSION} pixels"
                )));
            }
            (shrink != 1.0).then(|| format!("scale={}", 1.0 / shrink))
        }
        _ => None,
    })
}

fn apply(
    mut stream: Stream,
    op: &Op,
    sharp: &Sharp,
    base_has_svg_lock: bool,
    cancel: Option<&CancelToken>,
) -> Result<Stream> {
    match op {
        Op::Resize(resize) => {
            stream.image = apply_resize(stream.image, *resize, sharp)?;
        }
        Op::Extract {
            left,
            top,
            width,
            height,
        } => {
            let image = &stream.image;
            // Checked here because libvips' error text is unreliable under concurrency.
            if u64::from(*left) + u64::from(*width) > image.width() as u64
                || u64::from(*top) + u64::from(*height) > image.height() as u64
            {
                return Err(SharpError::InvalidArgument(format!(
                    "extract region {width}x{height} at ({left}, {top}) is outside the {}x{} image",
                    image.width(),
                    image.height()
                )));
            }
            stream.image =
                image.extract(*left as i32, *top as i32, *width as i32, *height as i32)?;
        }
        Op::Rotate(angle) => {
            stream.prepare_random_access(cancel)?;
            stream.image = stream.image.rotate(angle.to_vips())?;
        }
        Op::RotateAngle(degrees) => {
            let rem = degrees.rem_euclid(360.0);
            if rem != 0.0 {
                stream.prepare_random_access(cancel)?;
                stream.image = if rem == 90.0 {
                    stream.image.rotate(Angle::D90.to_vips())?
                } else if rem == 180.0 {
                    stream.image.rotate(Angle::D180.to_vips())?
                } else if rem == 270.0 {
                    stream.image.rotate(Angle::D270.to_vips())?
                } else {
                    let (img, colour) = apply_background(stream.image, sharp.background)?;
                    img.rotate_angle(rem, &colour)?
                };
            }
        }
        Op::Flip => {
            stream.prepare_random_access(cancel)?;
            stream.image = stream.image.flip_vertical()?;
        }
        Op::Flop => {
            stream.image = stream.image.flip_horizontal()?;
        }
        Op::Grayscale => {
            stream.image = stream.image.into_grayscale()?;
            stream.keep_grayscale = true;
        }
        Op::Blur(sigma) => {
            let sigma = *sigma;
            stream.image = if stream.image.has_alpha() {
                stream.image.premultiplied(|img| img.blur(sigma))?
            } else {
                stream.image.blur(sigma)?
            };
        }
        Op::Sharpen(sigma) => {
            stream.image = stream.image.sharpen(*sigma)?;
        }
        Op::Negate => {
            stream.image = stream.image.negate()?;
        }
        Op::Trim(threshold) => {
            stream.prepare_random_access(cancel)?;
            let (left, top, width, height) = stream.image.find_trim(*threshold, None)?;
            if width > 0
                && height > 0
                && (left != 0
                    || top != 0
                    || width != stream.image.width()
                    || height != stream.image.height())
            {
                stream.image = stream.image.extract(left, top, width, height)?;
            }
        }
        Op::Extend {
            top,
            right,
            bottom,
            left,
        } => {
            let new_w =
                u64::from(stream.image.width() as u32) + u64::from(*left) + u64::from(*right);
            let new_h =
                u64::from(stream.image.height() as u32) + u64::from(*top) + u64::from(*bottom);
            let (Ok(w), Ok(h)) = (i32::try_from(new_w), i32::try_from(new_h)) else {
                return Err(SharpError::InvalidArgument(
                    "extended dimensions exceed i32::MAX".to_string(),
                ));
            };
            if sharp.limit_output_pixels > 0 && new_w * new_h > sharp.limit_output_pixels {
                return Err(SharpError::OutputTooLarge {
                    pixels: new_w * new_h,
                    limit: sharp.limit_output_pixels,
                });
            }
            let (img, colour) = apply_background(stream.image, sharp.background)?;
            stream.image = img.embed(*left as i32, *top as i32, w, h, &colour)?;
        }
        Op::Flatten(background) => {
            let multiplier = if stream.image.is_16_bit() { 256.0 } else { 1.0 };
            let (r, g, b) = (
                f64::from(background.r),
                f64::from(background.g),
                f64::from(background.b),
            );
            let colour = if stream.image.bands() > 2 {
                vec![multiplier * r, multiplier * g, multiplier * b]
            } else {
                vec![multiplier * (0.2126 * r + 0.7152 * g + 0.0722 * b)]
            };
            stream.image = stream.image.flatten(&colour)?;
        }
        Op::Modulate {
            brightness,
            saturation,
            hue,
        } => {
            stream.image = stream.image.modulate(*brightness, *saturation, *hue)?;
            stream.keep_grayscale = false;
        }
        Op::Composite(overlay) => {
            stream = apply_composite(stream, overlay, sharp, base_has_svg_lock, cancel)?;
        }
    }
    Ok(stream)
}

fn apply_composite(
    mut stream: Stream,
    overlay: &Overlay,
    sharp: &Sharp,
    base_has_svg_lock: bool,
    cancel: Option<&CancelToken>,
) -> Result<Stream> {
    let Opened {
        source,
        _svg_lock: _ov_svg_lock,
    } = open_input(&overlay.input, sharp.allow_svg, base_has_svg_lock, cancel)?;
    let options = load_options(sharp);
    let ov = Image::load(
        &source,
        &CString::new(options).expect("no NUL bytes"),
        cancel,
    )?;
    check_input_limits(&ov, sharp)?;
    let mut ov = to_working_colourspace(ov)?.into_srgb()?;
    if let Some(opacity) = overlay.opacity
        && opacity < 1.0
    {
        ov = ov.with_opacity(opacity)?;
    }

    stream.image = stream.image.into_srgb()?;
    stream.prepare_random_access(cancel)?;
    let (x, y) = overlay.position.unwrap_or_else(|| {
        overlay.gravity.offset(
            stream.image.width(),
            stream.image.height(),
            ov.width(),
            ov.height(),
        )
    });
    stream.image = stream
        .image
        .composite2(&ov, overlay.blend.to_vips(), x, y)?;
    stream.keep_grayscale = false;
    // Drop the overlay image before `_ov_svg_lock` is released.
    drop(ov);
    Ok(stream)
}

fn apply_resize(image: Image, resize: Resize, sharp: &Sharp) -> Result<Image> {
    let target_width = resize.width.map(|width| width as i32);
    let target_height = resize.height.map(|height| height as i32);

    // Multi-page animations are stacked vertically in libvips as `pages * page_height`.
    // Scale relative to a single frame and update `page-height` so WebP/GIF encoders
    // split the resized frames cleanly.
    if sharp.animated && image.pages() > 1 {
        let pages = image.pages();
        let page_h = image.page_height();
        let (hshrink, vshrink) = resolve_shrink(
            image.width(),
            page_h,
            target_width,
            target_height,
            sharp.fit,
            sharp.without_enlargement,
        );
        let new_page_h = (f64::from(page_h) / vshrink).round().max(1.0) as i32;
        let exact_vscale = f64::from(new_page_h) / f64::from(page_h);
        check_output_limit(
            (image.width(), image.height()),
            (hshrink, 1.0 / exact_vscale),
            (target_width, Some(new_page_h * pages)),
            sharp,
        )?;
        let scale = |img: &Image| img.resize(1.0 / hshrink, exact_vscale);
        let resized = if hshrink == 1.0 && new_page_h == page_h {
            image
        } else if image.has_alpha() {
            image.premultiplied(scale)?
        } else {
            scale(&image)?
        };
        return resized.with_page_height(new_page_h);
    }

    let (hshrink, vshrink) = resolve_shrink(
        image.width(),
        image.height(),
        target_width,
        target_height,
        sharp.fit,
        sharp.without_enlargement,
    );
    check_output_limit(
        (image.width(), image.height()),
        (hshrink, vshrink),
        (target_width, target_height),
        sharp,
    )?;

    let scale = |image: &Image| image.resize(1.0 / hshrink, 1.0 / vshrink);
    let resized = if hshrink == 1.0 && vshrink == 1.0 {
        image
    } else if image.has_alpha() {
        image.premultiplied(scale)?
    } else {
        scale(&image)?
    };

    let width = target_width.unwrap_or_else(|| resized.width());
    let height = target_height.unwrap_or_else(|| resized.height());
    if (resized.width(), resized.height()) == (width, height) {
        return Ok(resized);
    }
    match sharp.fit {
        Fit::Cover => {
            let (crop_width, crop_height) =
                (resized.width().min(width), resized.height().min(height));
            let left = (resized.width() - crop_width + 1) / 2;
            let top = (resized.height() - crop_height + 1) / 2;
            resized.extract(left, top, crop_width, crop_height)
        }
        Fit::Contain => embed(resized, width, height, sharp.background),
        Fit::Fill | Fit::Inside | Fit::Outside => Ok(resized),
    }
}

fn embed(image: Image, width: i32, height: i32, background: Color) -> Result<Image> {
    let (image, colour) = apply_background(image, background)?;
    let left = (width - image.width()) / 2;
    let top = (height - image.height()) / 2;
    image.embed(
        left,
        top,
        width.max(image.width()),
        height.max(image.height()),
        &colour,
    )
}

/// Adds an alpha channel if `background` needs one, and returns the background
/// with one value per band of the returned image.
fn apply_background(image: Image, background: Color) -> Result<(Image, Vec<f64>)> {
    let multiplier = if image.is_16_bit() { 256.0 } else { 1.0 };
    let (red, green, blue) = (
        background.r as f64,
        background.g as f64,
        background.b as f64,
    );

    let mut colour = if image.bands() > 2 {
        vec![multiplier * red, multiplier * green, multiplier * blue]
    } else {
        vec![multiplier * (0.2126 * red + 0.7152 * green + 0.0722 * blue)]
    };

    let needs_alpha = background.a < 255 || image.has_alpha();
    let image = if needs_alpha && !image.has_alpha() {
        image.add_alpha()?
    } else {
        image
    };
    if needs_alpha {
        colour.push(multiplier * background.a as f64);
    }
    Ok((image, colour))
}

/// How much to shrink each axis to reach the target size, following sharp's
/// `ResolveShrink`. Values below 1 enlarge.
fn resolve_shrink(
    width: i32,
    height: i32,
    target_width: Option<i32>,
    target_height: Option<i32>,
    fit: Fit,
    without_enlargement: bool,
) -> (f64, f64) {
    let hratio = target_width.map(|target| width as f64 / target as f64);
    let vratio = target_height.map(|target| height as f64 / target as f64);

    let (mut hshrink, mut vshrink) = match (hratio, vratio) {
        (Some(hratio), Some(vratio)) => match fit {
            Fit::Cover | Fit::Outside => (hratio.min(vratio), hratio.min(vratio)),
            Fit::Contain | Fit::Inside => (hratio.max(vratio), hratio.max(vratio)),
            Fit::Fill => (hratio, vratio),
        },
        (Some(hratio), None) if fit == Fit::Fill => (hratio, 1.0),
        (Some(hratio), None) => (hratio, hratio),
        (None, Some(vratio)) if fit == Fit::Fill => (1.0, vratio),
        (None, Some(vratio)) => (vratio, vratio),
        (None, None) => (1.0, 1.0),
    };

    if without_enlargement {
        hshrink = hshrink.max(1.0);
        vshrink = vshrink.max(1.0);
    }

    // Never shrink an axis down to nothing.
    (hshrink.min(width as f64), vshrink.min(height as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_and_outside_scale_by_the_smaller_shrink() {
        for fit in [Fit::Cover, Fit::Outside] {
            assert_eq!(
                resolve_shrink(400, 300, Some(100), Some(100), fit, false),
                (3.0, 3.0)
            );
        }
    }

    #[test]
    fn contain_and_inside_scale_by_the_larger_shrink() {
        for fit in [Fit::Contain, Fit::Inside] {
            assert_eq!(
                resolve_shrink(400, 300, Some(100), Some(100), fit, false),
                (4.0, 4.0)
            );
        }
    }

    #[test]
    fn fill_scales_each_axis_independently() {
        assert_eq!(
            resolve_shrink(400, 300, Some(100), Some(100), Fit::Fill, false),
            (4.0, 3.0)
        );
        assert_eq!(
            resolve_shrink(400, 300, Some(100), None, Fit::Fill, false),
            (4.0, 1.0)
        );
        assert_eq!(
            resolve_shrink(400, 300, None, Some(100), Fit::Fill, false),
            (1.0, 3.0)
        );
    }

    #[test]
    fn a_single_dimension_keeps_the_aspect_ratio() {
        assert_eq!(
            resolve_shrink(400, 300, Some(100), None, Fit::Cover, false),
            (4.0, 4.0)
        );
        assert_eq!(
            resolve_shrink(400, 300, None, Some(100), Fit::Cover, false),
            (3.0, 3.0)
        );
    }

    #[test]
    fn without_enlargement_never_scales_up() {
        assert_eq!(
            resolve_shrink(100, 50, Some(400), Some(400), Fit::Cover, true),
            (1.0, 1.0)
        );
    }

    #[test]
    fn shrink_is_capped_so_an_axis_cannot_reach_zero() {
        assert_eq!(
            resolve_shrink(1000, 1, Some(10), None, Fit::Cover, false),
            (100.0, 1.0)
        );
    }
}
