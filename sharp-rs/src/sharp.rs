use crate::error::{Result, SharpError};
use crate::pipeline;
use sharp_rs_sys::{VIPS_ANGLE_D180, VIPS_ANGLE_D270, VIPS_ANGLE_D90};
use std::fmt;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// The same default as Node's `sharp` uses for input, which is 16383 x 16383.
const DEFAULT_PIXEL_LIMIT: u64 = 268_402_689;

/// The same default as Node's `sharp`, which is CMYK with alpha.
const DEFAULT_CHANNEL_LIMIT: u32 = 5;

/// How an image is fitted to the dimensions given to [`Sharp::resize`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// Keep the aspect ratio and crop to cover both dimensions, centred.
    #[default]
    Cover,
    /// Keep the aspect ratio and pad with [`Sharp::background`] to fill both dimensions.
    Contain,
    /// Ignore the aspect ratio and stretch to both dimensions.
    Fill,
    /// Keep the aspect ratio and make the image as large as possible within both dimensions.
    Inside,
    /// Keep the aspect ratio and make the image as small as possible while covering both dimensions.
    Outside,
}

/// How much damage in an input image is tolerated before giving up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FailOn {
    /// Decode as much as possible. Missing areas are filled in rather than reported.
    None,
    /// Fail if the file is cut short.
    Truncated,
    /// Fail on decoding errors, including truncation.
    Error,
    /// Fail on anything suspicious, including recoverable problems. This is the
    /// default, matching Node's `sharp`.
    #[default]
    Warning,
}

impl FailOn {
    pub(crate) fn to_vips(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Truncated => "truncated",
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// A clockwise rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Angle {
    /// 90 degrees.
    D90,
    /// 180 degrees.
    D180,
    /// 270 degrees.
    D270,
}

impl Angle {
    pub(crate) fn to_vips(self) -> i32 {
        match self {
            Self::D90 => VIPS_ANGLE_D90,
            Self::D180 => VIPS_ANGLE_D180,
            Self::D270 => VIPS_ANGLE_D270,
        }
    }
}

/// An image format that can be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Format {
    /// JPEG. Default quality 80.
    Jpeg,
    /// PNG. Always lossless.
    Png,
    /// WebP. Default quality 80.
    Webp,
    /// AVIF. Default quality 50.
    Avif,
}

/// An sRGB colour with alpha, where each channel is 0-255.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha: 0 is fully transparent and 255 is opaque.
    pub a: u8,
}

impl Color {
    /// Opaque black.
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    /// Opaque white.
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    /// Fully transparent.
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);

    /// An opaque colour.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }

    /// A colour with alpha.
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

/// Information about an input image, from [`Sharp::metadata`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Metadata {
    /// The decoder's format name: `jpeg`, `png`, `webp`, `heif` (which includes AVIF),
    /// `gif`, `tiff` or `svg`.
    pub format: String,
    /// Width in pixels, before any EXIF orientation is applied.
    pub width: u32,
    /// Height in pixels of the first page, before any EXIF orientation is applied.
    pub height: u32,
    /// Number of bands, including alpha.
    pub channels: u32,
    /// Whether the image has an alpha channel.
    pub has_alpha: bool,
    /// The EXIF orientation tag (1-8), if present.
    pub orientation: Option<u8>,
    /// Number of pages or animation frames.
    pub pages: u32,
}

#[derive(Clone)]
pub(crate) enum Input {
    Path(PathBuf),
    Bytes(Arc<Vec<u8>>),
}

impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(path) => f.debug_tuple("Path").field(path).finish(),
            Self::Bytes(bytes) => write!(f, "Bytes({} bytes)", bytes.len()),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Resize {
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    Resize(Resize),
    Extract {
        left: u32,
        top: u32,
        width: u32,
        height: u32,
    },
    Rotate(Angle),
    Flip,
    Flop,
}

/// An image processing pipeline.
///
/// Builder methods only record what to do. Nothing is read or decoded until a
/// terminal method runs: [`to_vec`](Self::to_vec), [`to_file`](Self::to_file),
/// or their async versions. Cloning is cheap, so one input can produce several outputs.
///
/// ```no_run
/// use sharp_rs::{Fit, Sharp};
///
/// # fn main() -> sharp_rs::Result<()> {
/// Sharp::from_path("input.jpg")
///     .auto_orient()
///     .resize(800, 600)
///     .fit(Fit::Inside)
///     .to_file("output.webp")?;
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
#[must_use = "a pipeline does nothing until a terminal method such as `to_vec` is called"]
pub struct Sharp {
    pub(crate) input: Input,
    pub(crate) ops: Vec<Op>,
    pub(crate) auto_orient: bool,
    pub(crate) fit: Fit,
    pub(crate) background: Color,
    pub(crate) without_enlargement: bool,
    pub(crate) format: Option<Format>,
    pub(crate) quality: Option<u8>,
    pub(crate) limit_input_pixels: u64,
    pub(crate) limit_output_pixels: u64,
    pub(crate) limit_input_channels: u32,
    pub(crate) fail_on: FailOn,
    pub(crate) allow_svg: bool,
}

impl Sharp {
    fn new(input: Input) -> Self {
        Self {
            input,
            ops: Vec::new(),
            auto_orient: false,
            fit: Fit::default(),
            background: Color::BLACK,
            without_enlargement: false,
            format: None,
            quality: None,
            limit_input_pixels: DEFAULT_PIXEL_LIMIT,
            limit_output_pixels: DEFAULT_PIXEL_LIMIT,
            limit_input_channels: DEFAULT_CHANNEL_LIMIT,
            fail_on: FailOn::default(),
            allow_svg: false,
        }
    }

    /// Reads the input from a file, which must be a regular file. The format is
    /// worked out from its contents and not its name.
    pub fn from_path(path: impl AsRef<Path>) -> Self {
        Self::new(Input::Path(path.as_ref().to_path_buf()))
    }

    /// Reads the input from encoded image bytes.
    ///
    /// ```no_run
    /// # fn main() -> sharp_rs::Result<()> {
    /// # let upload: Vec<u8> = Vec::new();
    /// let metadata = sharp_rs::Sharp::from_bytes(upload).metadata()?;
    /// println!("{}x{} {}", metadata.width, metadata.height, metadata.format);
    /// # Ok(())
    /// # }
    /// ```
    pub fn from_bytes(bytes: impl Into<Vec<u8>>) -> Self {
        Self::new(Input::Bytes(Arc::new(bytes.into())))
    }

    fn set_resize(mut self, resize: Resize) -> Self {
        self.ops.retain(|op| !matches!(op, Op::Resize(_)));
        self.ops.push(Op::Resize(resize));
        self
    }

    /// Resizes to `width` x `height`, as decided by [`fit`](Self::fit).
    ///
    /// A pipeline has one resize, so calling this again replaces the earlier one, at
    /// the new position in the pipeline. Decoding at a reduced size only happens when
    /// the resize comes before any [`extract`](Self::extract).
    ///
    /// ```no_run
    /// use sharp_rs::{Color, Fit, Sharp};
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// Sharp::from_path("input.jpg")
    ///     .resize(800, 600)
    ///     .fit(Fit::Contain)
    ///     .background(Color::WHITE)
    ///     .to_file("letterboxed.png")?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn resize(self, width: u32, height: u32) -> Self {
        self.set_resize(Resize {
            width: Some(width),
            height: Some(height),
        })
    }

    /// Resizes to `width`, keeping the aspect ratio.
    pub fn resize_width(self, width: u32) -> Self {
        self.set_resize(Resize {
            width: Some(width),
            height: None,
        })
    }

    /// Resizes to `height`, keeping the aspect ratio.
    pub fn resize_height(self, height: u32) -> Self {
        self.set_resize(Resize {
            width: None,
            height: Some(height),
        })
    }

    /// Sets how the image fits the resize dimensions. The default is [`Fit::Cover`].
    pub fn fit(mut self, fit: Fit) -> Self {
        self.fit = fit;
        self
    }

    /// Sets the padding colour for [`Fit::Contain`]. The default is opaque black.
    pub fn background(mut self, color: Color) -> Self {
        self.background = color;
        self
    }

    /// Never scales the image up, so the output can be smaller than the resize dimensions.
    pub fn without_enlargement(mut self) -> Self {
        self.without_enlargement = true;
        self
    }

    /// Extracts a region of the image.
    ///
    /// Operations run in the order they're called, so this crops the image as
    /// it is at this point in the pipeline.
    pub fn extract(mut self, left: u32, top: u32, width: u32, height: u32) -> Self {
        self.ops.push(Op::Extract {
            left,
            top,
            width,
            height,
        });
        self
    }

    /// Rotates the image clockwise.
    ///
    /// Operations run in the order they're called. This differs from Node's
    /// `sharp`, where `flip` and `flop` always happen before rotation.
    pub fn rotate(mut self, angle: Angle) -> Self {
        self.ops.push(Op::Rotate(angle));
        self
    }

    /// Mirrors the image vertically, so the top becomes the bottom.
    pub fn flip(mut self) -> Self {
        self.ops.push(Op::Flip);
        self
    }

    /// Mirrors the image horizontally, so the left becomes the right.
    pub fn flop(mut self) -> Self {
        self.ops.push(Op::Flop);
        self
    }

    /// Rotates the image upright using its EXIF orientation tag.
    ///
    /// This always runs first, wherever it's called. Output images don't keep
    /// metadata, so without it an image with an orientation tag will appear sideways.
    pub fn auto_orient(mut self) -> Self {
        self.auto_orient = true;
        self
    }

    /// Sets the output format.
    ///
    /// Without one, [`to_file`](Self::to_file) uses the file extension and
    /// [`to_vec`](Self::to_vec) keeps the input format.
    pub fn format(mut self, format: Format) -> Self {
        self.format = Some(format);
        self
    }

    /// Writes JPEG.
    pub fn jpeg(self) -> Self {
        self.format(Format::Jpeg)
    }

    /// Writes PNG.
    pub fn png(self) -> Self {
        self.format(Format::Png)
    }

    /// Writes WebP.
    pub fn webp(self) -> Self {
        self.format(Format::Webp)
    }

    /// Writes AVIF.
    pub fn avif(self) -> Self {
        self.format(Format::Avif)
    }

    /// Sets the encoding quality from 1 to 100 for JPEG, WebP or AVIF.
    pub fn quality(mut self, quality: u8) -> Self {
        self.quality = Some(quality);
        self
    }

    /// Rejects inputs with more than this many pixels (width x height), checked
    /// from the header before any pixels are decoded. This protects against
    /// small files that decode to huge images.
    ///
    /// The default is 268,402,689, or 16383 x 16383. Inputs wider or taller than
    /// 65535 are also rejected, however few pixels they have. Zero removes both
    /// limits.
    ///
    /// The default allows an image to use over 1 GB while decoding, so services
    /// accepting uploads should set a limit that suits them.
    pub fn limit_input_pixels(mut self, pixels: u64) -> Self {
        self.limit_input_pixels = pixels;
        self
    }

    /// Rejects inputs with more than this many channels, checked from the header.
    /// TIFF can claim up to 10,000, which lets a 416 byte file use gigabytes,
    /// whatever its size in pixels.
    ///
    /// The default is 5, enough for CMYK with alpha. Zero removes the limit.
    pub fn limit_input_channels(mut self, channels: u32) -> Self {
        self.limit_input_channels = channels;
        self
    }

    /// Rejects a resize that would produce more than this many pixels (width x
    /// height), before doing the work. This stops a small image being turned into
    /// a huge one.
    ///
    /// The default is 268,402,689, or 16383 x 16383. Zero removes the limit.
    pub fn limit_output_pixels(mut self, pixels: u64) -> Self {
        self.limit_output_pixels = pixels;
        self
    }

    /// Sets how much damage in the input is tolerated. The default is
    /// [`FailOn::Warning`]; use [`FailOn::None`] to salvage damaged photos.
    ///
    /// Pixels are decoded as they're needed, so this error comes from running
    /// the pipeline and not from [`metadata`](Self::metadata).
    pub fn fail_on(mut self, fail_on: FailOn) -> Self {
        self.fail_on = fail_on;
        self
    }

    /// Accepts SVG input, which is rejected by default.
    ///
    /// **Only use this for SVG you trust.** A few kilobytes of SVG can crash the
    /// whole process through deeply nested references, or tie up a thread for a
    /// long time, and neither can be prevented from here. Don't enable it for
    /// user uploads. SVG files also can't read local files or the network.
    ///
    /// SVG pipelines run one at a time, because libvips' SVG parser corrupts
    /// memory if two threads hit a malformed file at once.
    pub fn allow_svg(mut self) -> Self {
        self.allow_svg = true;
        self
    }

    /// Reads the input's header without decoding its pixels or running the pipeline.
    pub fn metadata(&self) -> Result<Metadata> {
        pipeline::metadata(self)
    }

    /// Runs the pipeline and returns the encoded image.
    pub fn to_vec(self) -> Result<Vec<u8>> {
        pipeline::run(&self, None)
    }

    /// Runs the pipeline and writes the encoded image to `path`.
    ///
    /// `path` may be the same file as the input. It's replaced in one step, so a
    /// failure leaves any existing file untouched, unless the file is writable but
    /// its directory isn't. It's then overwritten in place, without that guarantee.
    pub fn to_file(self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let preferred = if self.format.is_none() {
            Some(format_from_extension(path)?)
        } else {
            None
        };
        let bytes = pipeline::run(&self, preferred)?;
        write_atomically(path, &bytes).map_err(|source| SharpError::Io {
            path: path.to_path_buf(),
            source,
        })
    }
}

/// Writes through a temporary file, so a failure part-way (such as a full disk)
/// can't destroy an existing image or leave a truncated one behind.
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);

    // Writing through a symlink replaces what it points to, not the link.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let temporary = target.with_file_name(format!(".{name}.{}.{unique}.tmp", std::process::id()));

    // Renaming over a file ignores its permissions, so a read-only file must be
    // refused here. This doesn't change the file: nothing is written or truncated.
    match std::fs::OpenOptions::new().write(true).open(&target) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    // The temporary file holds the same data, so it mustn't be readable by anyone
    // who can't read the file it's replacing.
    #[cfg(unix)]
    if let Ok(existing) = std::fs::metadata(&target) {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(existing.permissions().mode() & 0o777);
    }
    let mut file = match options.open(&temporary) {
        Ok(file) => file,
        // A file can be writable in a directory that isn't.
        Err(error) if error.kind() == ErrorKind::PermissionDenied && target.is_file() => {
            return std::fs::write(&target, bytes);
        }
        Err(error) => return Err(error),
    };
    let written = file.write_all(bytes).and_then(|()| {
        drop(file);
        if let Ok(existing) = std::fs::metadata(&target) {
            std::fs::set_permissions(&temporary, existing.permissions())?;
        }
        std::fs::rename(&temporary, &target)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

fn format_from_extension(path: &Path) -> Result<Format> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    match extension.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Ok(Format::Jpeg),
        "png" => Ok(Format::Png),
        "webp" => Ok(Format::Webp),
        "avif" => Ok(Format::Avif),
        _ => Err(SharpError::InvalidArgument(format!(
            "can't choose a format from the file name {}; use .format() or a \
             .jpg, .png, .webp or .avif extension",
            path.display()
        ))),
    }
}

/// Async versions of the terminal methods, for use inside a Tokio runtime.
///
/// Image work runs on Tokio's blocking thread pool, so it doesn't stall async
/// tasks. Requests beyond [`set_max_pipelines`](crate::set_max_pipelines) wait
/// without using a thread. Dropping a waiting future cancels it, but work that
/// has already started runs to completion.
#[cfg(feature = "tokio")]
impl Sharp {
    /// See [`metadata`](Self::metadata).
    pub async fn metadata_async(&self) -> Result<Metadata> {
        let sharp = self.clone();
        run_blocking(move || sharp.metadata()).await
    }

    /// See [`to_vec`](Self::to_vec).
    pub async fn to_vec_async(self) -> Result<Vec<u8>> {
        run_blocking(move || self.to_vec()).await
    }

    /// See [`to_file`](Self::to_file).
    pub async fn to_file_async(self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref().to_path_buf();
        run_blocking(move || self.to_file(path)).await
    }
}

#[cfg(feature = "tokio")]
async fn run_blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let permit = crate::limits::ASYNC_PIPELINES.acquire().await;
    // Held by the work rather than this future, as cancelling the future doesn't
    // stop work that has started.
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(|error| SharpError::TaskFailed(error.to_string()))?
}
