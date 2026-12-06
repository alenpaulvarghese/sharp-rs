//! Public builder types, options, and synchronous or async pipeline entry points.

use crate::error::{Result, SharpError};
use crate::pipeline;
use crate::vips::CancelToken;
#[cfg(feature = "tokio")]
use crate::vips::{CancelReason, cancelled_io_error};
use sharp_rs_sys::{
    VIPS_ANGLE_D90, VIPS_ANGLE_D180, VIPS_ANGLE_D270, VIPS_BLEND_MODE_ADD, VIPS_BLEND_MODE_ATOP,
    VIPS_BLEND_MODE_CLEAR, VIPS_BLEND_MODE_COLOUR_BURN, VIPS_BLEND_MODE_COLOUR_DODGE,
    VIPS_BLEND_MODE_DARKEN, VIPS_BLEND_MODE_DEST, VIPS_BLEND_MODE_DEST_ATOP,
    VIPS_BLEND_MODE_DEST_IN, VIPS_BLEND_MODE_DEST_OUT, VIPS_BLEND_MODE_DEST_OVER,
    VIPS_BLEND_MODE_DIFFERENCE, VIPS_BLEND_MODE_EXCLUSION, VIPS_BLEND_MODE_HARD_LIGHT,
    VIPS_BLEND_MODE_IN, VIPS_BLEND_MODE_LIGHTEN, VIPS_BLEND_MODE_MULTIPLY, VIPS_BLEND_MODE_OUT,
    VIPS_BLEND_MODE_OVER, VIPS_BLEND_MODE_OVERLAY, VIPS_BLEND_MODE_SATURATE,
    VIPS_BLEND_MODE_SCREEN, VIPS_BLEND_MODE_SOFT_LIGHT, VIPS_BLEND_MODE_SOURCE,
    VIPS_BLEND_MODE_XOR,
};
use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Matches Node `sharp`'s default input limit (`16383 * 16383` pixels) so
/// decompression bombs are rejected from header dimensions alone.
const DEFAULT_PIXEL_LIMIT: u64 = 268_402_689;

/// Matches Node `sharp`'s default channel limit (CMYK plus an alpha channel),
/// rejecting malformed TIFF headers that claim thousands of channels.
const DEFAULT_CHANNEL_LIMIT: u32 = 5;

/// Strategy used to fit an image into target dimensions passed to [`Sharp::resize`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// Keep the aspect ratio and crop centred to cover both dimensions.
    #[default]
    Cover,
    /// Keep the aspect ratio and pad with [`Sharp::background`] to fill both dimensions.
    Contain,
    /// Ignore the aspect ratio and stretch to both dimensions.
    Fill,
    /// Keep the aspect ratio and scale as large as possible within both dimensions.
    Inside,
    /// Keep the aspect ratio and scale as small as possible while covering both dimensions.
    Outside,
}

/// Severity threshold at which corrupt or truncated input causes decoding to fail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FailOn {
    /// Decode as much as possible, filling missing areas instead of failing.
    None,
    /// Fail if the input file is truncated.
    Truncated,
    /// Fail on decoding errors, including truncation.
    Error,
    /// Fail on any recoverable warning or error, matching Node's `sharp`.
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

/// Clockwise rotation angle in 90-degree increments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Angle {
    /// 90 degrees clockwise.
    D90,
    /// 180 degrees.
    D180,
    /// 270 degrees clockwise.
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

/// Encoded output image format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Format {
    /// JPEG with a default quality of 80.
    Jpeg,
    /// Lossless PNG.
    Png,
    /// WebP with a default quality of 80.
    Webp,
    /// AVIF with a default quality of 50.
    Avif,
    /// GIF (supports animated multi-frame output when [`Sharp::animated`] is enabled).
    Gif,
}

/// An sRGB colour with an alpha channel, with each component in `0..=255`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
    /// Alpha channel, where `0` is transparent and `255` is opaque.
    pub a: u8,
}

impl Color {
    /// Opaque black (`#000000ff`).
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    /// Opaque white (`#ffffffff`).
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    /// Fully transparent black (`#00000000`).
    pub const TRANSPARENT: Self = Self::rgba(0, 0, 0, 0);

    /// Creates an opaque colour with `a` set to `255`.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::Color;
    ///
    /// let coral = Color::rgb(255, 127, 80);
    /// assert_eq!(coral.a, 255);
    /// ```
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }

    /// Creates a colour with an explicit alpha component.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::Color;
    ///
    /// let translucent = Color::rgba(0, 0, 0, 128);
    /// assert_eq!(translucent.a, 128);
    /// ```
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

/// Header metadata read from an input image without decoding its pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Metadata {
    /// Decoder format name: `jpeg`, `png`, `webp`, `heif` (including AVIF), `gif`, `tiff`, or `svg`.
    pub format: String,
    /// Width in pixels, before EXIF orientation is applied.
    pub width: u32,
    /// Height in pixels of the first page, before EXIF orientation is applied.
    pub height: u32,
    /// Number of bands (channels), including alpha.
    pub channels: u32,
    /// Whether the image includes an alpha channel.
    pub has_alpha: bool,
    /// EXIF orientation tag (`1..=8`), if present.
    pub orientation: Option<u8>,
    /// Number of pages or animation frames.
    pub pages: u32,
}

/// Anchor position used when compositing an [`Overlay`] without explicit coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gravity {
    /// Centred both horizontally and vertically.
    #[default]
    Center,
    /// Top edge, horizontally centred.
    North,
    /// Top-right corner.
    Northeast,
    /// Right edge, vertically centred.
    East,
    /// Bottom-right corner.
    Southeast,
    /// Bottom edge, horizontally centred.
    South,
    /// Bottom-left corner.
    Southwest,
    /// Left edge, vertically centred.
    West,
    /// Top-left corner.
    Northwest,
}

impl Gravity {
    pub(crate) fn offset(self, base_w: i32, base_h: i32, ov_w: i32, ov_h: i32) -> (i32, i32) {
        let x = match self {
            Self::West | Self::Northwest | Self::Southwest => 0,
            Self::Center | Self::North | Self::South => (base_w - ov_w) / 2,
            Self::East | Self::Northeast | Self::Southeast => base_w - ov_w,
        };
        let y = match self {
            Self::North | Self::Northeast | Self::Northwest => 0,
            Self::Center | Self::East | Self::West => (base_h - ov_h) / 2,
            Self::South | Self::Southeast | Self::Southwest => base_h - ov_h,
        };
        (x, y)
    }
}

/// Porter-Duff and PDF blend modes used by [`Sharp::composite`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum BlendMode {
    /// Standard alpha compositing of overlay over base.
    #[default]
    Over,
    /// Clears both base and overlay.
    Clear,
    /// Replaces base with overlay.
    Source,
    /// Keeps overlay only where base is opaque.
    In,
    /// Keeps overlay only where base is transparent.
    Out,
    /// Draws overlay over base only where base is opaque.
    Atop,
    /// Keeps base unchanged.
    Dest,
    /// Draws base over overlay.
    DestOver,
    /// Keeps base only where overlay is opaque.
    DestIn,
    /// Keeps base only where overlay is transparent.
    DestOut,
    /// Draws base over overlay only where overlay is opaque.
    DestAtop,
    /// Keeps non-overlapping parts of base and overlay.
    Xor,
    /// Adds pixel values of base and overlay.
    Add,
    /// Saturate blend mode.
    Saturate,
    /// Multiplies base and overlay colours.
    Multiply,
    /// Screen blend mode.
    Screen,
    /// Overlay blend mode.
    Overlay,
    /// Selects the darker of base and overlay per channel.
    Darken,
    /// Selects the lighter of base and overlay per channel.
    Lighten,
    /// Brightens base to reflect overlay.
    ColourDodge,
    /// Darkens base to reflect overlay.
    ColourBurn,
    /// Hard-light blend mode.
    HardLight,
    /// Soft-light blend mode.
    SoftLight,
    /// Absolute difference between base and overlay.
    Difference,
    /// Exclusion blend mode.
    Exclusion,
}

impl BlendMode {
    pub(crate) fn to_vips(self) -> i32 {
        match self {
            Self::Clear => VIPS_BLEND_MODE_CLEAR,
            Self::Source => VIPS_BLEND_MODE_SOURCE,
            Self::Over => VIPS_BLEND_MODE_OVER,
            Self::In => VIPS_BLEND_MODE_IN,
            Self::Out => VIPS_BLEND_MODE_OUT,
            Self::Atop => VIPS_BLEND_MODE_ATOP,
            Self::Dest => VIPS_BLEND_MODE_DEST,
            Self::DestOver => VIPS_BLEND_MODE_DEST_OVER,
            Self::DestIn => VIPS_BLEND_MODE_DEST_IN,
            Self::DestOut => VIPS_BLEND_MODE_DEST_OUT,
            Self::DestAtop => VIPS_BLEND_MODE_DEST_ATOP,
            Self::Xor => VIPS_BLEND_MODE_XOR,
            Self::Add => VIPS_BLEND_MODE_ADD,
            Self::Saturate => VIPS_BLEND_MODE_SATURATE,
            Self::Multiply => VIPS_BLEND_MODE_MULTIPLY,
            Self::Screen => VIPS_BLEND_MODE_SCREEN,
            Self::Overlay => VIPS_BLEND_MODE_OVERLAY,
            Self::Darken => VIPS_BLEND_MODE_DARKEN,
            Self::Lighten => VIPS_BLEND_MODE_LIGHTEN,
            Self::ColourDodge => VIPS_BLEND_MODE_COLOUR_DODGE,
            Self::ColourBurn => VIPS_BLEND_MODE_COLOUR_BURN,
            Self::HardLight => VIPS_BLEND_MODE_HARD_LIGHT,
            Self::SoftLight => VIPS_BLEND_MODE_SOFT_LIGHT,
            Self::Difference => VIPS_BLEND_MODE_DIFFERENCE,
            Self::Exclusion => VIPS_BLEND_MODE_EXCLUSION,
        }
    }
}

/// An overlay image and placement options for [`Sharp::composite`].
///
/// Defaults to [`Gravity::Center`] placement and [`BlendMode::Over`] blending.
#[derive(Clone, Debug)]
pub struct Overlay {
    pub(crate) input: Input,
    pub(crate) gravity: Gravity,
    pub(crate) position: Option<(i32, i32)>,
    pub(crate) blend: BlendMode,
    pub(crate) opacity: Option<f32>,
}

impl Overlay {
    fn new(input: Input) -> Self {
        Self {
            input,
            gravity: Gravity::default(),
            position: None,
            blend: BlendMode::default(),
            opacity: None,
        }
    }

    /// Creates an overlay from a regular image file at `path`.
    pub fn from_path(path: impl AsRef<Path>) -> Self {
        Self::new(Input::Path(path.as_ref().to_path_buf()))
    }

    /// Creates an overlay from encoded image bytes in memory.
    pub fn from_bytes(bytes: impl Into<Vec<u8>>) -> Self {
        Self::new(Input::Bytes(Arc::new(bytes.into())))
    }

    /// Positions the overlay relative to the base image using `gravity`, clearing any explicit [`position`](Self::position).
    pub fn gravity(mut self, gravity: Gravity) -> Self {
        self.gravity = gravity;
        self.position = None;
        self
    }

    /// Positions the overlay's top-left corner at `(left, top)` pixels on the base image.
    pub fn position(mut self, left: i32, top: i32) -> Self {
        self.position = Some((left, top));
        self
    }

    /// Sets how the overlay blends with the base image, defaulting to [`BlendMode::Over`].
    pub fn blend(mut self, mode: BlendMode) -> Self {
        self.blend = mode;
        self
    }

    /// Scales the overlay's alpha channel by `opacity` (`0.0..=1.0`).
    ///
    /// Values outside `0.0..=1.0` or non-finite values fail with
    /// [`SharpError::InvalidArgument`] when the pipeline runs.
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = Some(opacity);
        self
    }
}

#[derive(Clone)]
pub(crate) struct ReaderSlot {
    reader: Arc<Mutex<Option<Box<dyn Read + Send>>>>,
    #[cfg(feature = "tokio")]
    cancel: Arc<Mutex<Option<CancelToken>>>,
}

impl ReaderSlot {
    fn new(reader: Box<dyn Read + Send>) -> Self {
        Self {
            reader: Arc::new(Mutex::new(Some(reader))),
            #[cfg(feature = "tokio")]
            cancel: Arc::new(Mutex::new(None)),
        }
    }

    pub(crate) fn take(&self, cancel: Option<&CancelToken>) -> Result<Box<dyn Read + Send>> {
        let reader = self
            .reader
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .ok_or_else(|| {
                SharpError::InvalidArgument(
                    "input reader has already been consumed; a reader-backed pipeline can only be executed once"
                        .to_string(),
                )
            })?;
        #[cfg(feature = "tokio")]
        if let Some(token) = cancel {
            *self.cancel.lock().unwrap_or_else(PoisonError::into_inner) = Some(token.clone());
        }
        #[cfg(not(feature = "tokio"))]
        let _ = cancel;
        Ok(reader)
    }
}

#[derive(Clone)]
pub(crate) enum Input {
    Path(PathBuf),
    Bytes(Arc<Vec<u8>>),
    Reader(ReaderSlot),
}

impl fmt::Debug for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(path) => f.debug_tuple("Path").field(path).finish(),
            Self::Bytes(bytes) => write!(f, "Bytes({} bytes)", bytes.len()),
            Self::Reader(_) => f.write_str("Reader(..)"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Resize {
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
}

#[derive(Clone, Debug)]
pub(crate) enum Op {
    Resize(Resize),
    Extract {
        left: u32,
        top: u32,
        width: u32,
        height: u32,
    },
    Rotate(Angle),
    RotateAngle(f64),
    Flip,
    Flop,
    Grayscale,
    Blur(f64),
    Sharpen(f64),
    Negate,
    Trim(f64),
    Extend {
        top: u32,
        right: u32,
        bottom: u32,
        left: u32,
    },
    Flatten(Color),
    Modulate {
        brightness: f64,
        saturation: f64,
        hue: f64,
    },
    Composite(Overlay),
}

/// Lazy image-processing pipeline builder backed by `libvips`.
///
/// Builder methods only record operations; nothing is read, decoded, or
/// written until a terminal method such as [`to_vec`](Self::to_vec),
/// [`to_file`](Self::to_file), [`metadata`](Self::metadata), or their
/// `*_async` counterparts runs. Operations execute in call order, except
/// [`auto_orient`](Self::auto_orient), which always runs first. Cloning is
/// cheap, so one configured input can produce several outputs.
///
/// # Examples
///
/// ```
/// use sharp_rs::{Fit, Sharp};
///
/// # fn main() -> sharp_rs::Result<()> {
/// # let input_bytes: &[u8] = &[
/// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
/// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
/// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
/// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
/// # ];
/// let base = Sharp::from_bytes(input_bytes).auto_orient();
/// let small = base.clone().resize(2, 2).fit(Fit::Inside).png().to_vec()?;
/// let webp = base.resize_width(2).webp().to_vec()?;
/// assert!(small.starts_with(b"\x89PNG"));
/// assert_eq!(&webp[8..12], b"WEBP");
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
    pub(crate) keep_metadata: bool,
    pub(crate) exif: Vec<(String, String)>,
    pub(crate) animated: bool,
    pub(crate) timeout: Option<Duration>,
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
            keep_metadata: false,
            exif: Vec::new(),
            animated: false,
            timeout: None,
        }
    }

    /// Creates a pipeline that reads from a regular file at `path`.
    ///
    /// The input format is detected from the file contents rather than its
    /// extension. Non-regular files (such as named pipes) are rejected when the
    /// pipeline executes.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use sharp_rs::Sharp;
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// let info = Sharp::from_path("input.jpg").metadata()?;
    /// println!("{}x{} {}", info.width, info.height, info.format);
    /// # Ok(())
    /// # }
    /// ```
    pub fn from_path(path: impl AsRef<Path>) -> Self {
        Self::new(Input::Path(path.as_ref().to_path_buf()))
    }

    /// Creates a pipeline from encoded image bytes in memory.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::Sharp;
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// # let bytes: &[u8] = &[
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let metadata = Sharp::from_bytes(bytes).metadata()?;
    /// assert_eq!((metadata.width, metadata.height), (4, 4));
    /// # Ok(())
    /// # }
    /// ```
    pub fn from_bytes(bytes: impl Into<Vec<u8>>) -> Self {
        Self::new(Input::Bytes(Arc::new(bytes.into())))
    }

    /// Creates a pipeline that streams encoded input bytes from `reader`.
    ///
    /// Bytes are pulled on demand through `libvips`'s custom source interface
    /// without buffering the entire input up front. Because a [`Read`] stream
    /// cannot be replayed, executing a reader-backed pipeline (or a clone of
    /// it) a second time returns [`SharpError::InvalidArgument`].
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::Sharp;
    /// use std::io::Cursor;
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// # let bytes: Vec<u8> = vec![
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let meta = Sharp::from_reader(Cursor::new(bytes)).metadata()?;
    /// assert_eq!((meta.width, meta.height), (4, 4));
    /// # Ok(())
    /// # }
    /// ```
    pub fn from_reader(reader: impl Read + Send + 'static) -> Self {
        Self::new(Input::Reader(ReaderSlot::new(Box::new(reader))))
    }

    fn set_resize(mut self, resize: Resize) -> Self {
        self.ops.retain(|op| !matches!(op, Op::Resize(_)));
        self.ops.push(Op::Resize(resize));
        self
    }

    /// Resizes the image to `width` by `height` pixels using the active [`Fit`] mode.
    ///
    /// A pipeline holds at most one resize, so calling this again replaces the
    /// earlier resize at the new position in the pipeline. Reduced-size decoding
    /// (shrink-on-load) applies only when the resize appears before any
    /// [`extract`](Self::extract).
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::{Color, Fit, Sharp};
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// # let bytes: &[u8] = &[
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let output = Sharp::from_bytes(bytes)
    ///     .resize(8, 4)
    ///     .fit(Fit::Contain)
    ///     .background(Color::WHITE)
    ///     .png()
    ///     .to_vec()?;
    /// let meta = Sharp::from_bytes(output).metadata()?;
    /// assert_eq!((meta.width, meta.height), (8, 4));
    /// # Ok(())
    /// # }
    /// ```
    pub fn resize(self, width: u32, height: u32) -> Self {
        self.set_resize(Resize {
            width: Some(width),
            height: Some(height),
        })
    }

    /// Resizes the image to `width` pixels while preserving its aspect ratio.
    pub fn resize_width(self, width: u32) -> Self {
        self.set_resize(Resize {
            width: Some(width),
            height: None,
        })
    }

    /// Resizes the image to `height` pixels while preserving its aspect ratio.
    pub fn resize_height(self, height: u32) -> Self {
        self.set_resize(Resize {
            width: None,
            height: Some(height),
        })
    }

    /// Sets how the image fits target resize dimensions, defaulting to [`Fit::Cover`].
    pub fn fit(mut self, fit: Fit) -> Self {
        self.fit = fit;
        self
    }

    /// Sets the padding colour used by [`Fit::Contain`], defaulting to [`Color::BLACK`].
    pub fn background(mut self, color: Color) -> Self {
        self.background = color;
        self
    }

    /// Prevents resizing from scaling the image larger than its original dimensions.
    pub fn without_enlargement(mut self) -> Self {
        self.without_enlargement = true;
        self
    }

    /// Crops a `width` by `height` region starting at `(left, top)` at this stage of the pipeline.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::Sharp;
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// # let bytes: &[u8] = &[
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let cropped = Sharp::from_bytes(bytes).extract(1, 1, 2, 2).to_vec()?;
    /// let meta = Sharp::from_bytes(cropped).metadata()?;
    /// assert_eq!((meta.width, meta.height), (2, 2));
    /// # Ok(())
    /// # }
    /// ```
    pub fn extract(mut self, left: u32, top: u32, width: u32, height: u32) -> Self {
        self.ops.push(Op::Extract {
            left,
            top,
            width,
            height,
        });
        self
    }

    /// Rotates the image clockwise by `angle` at this stage of the pipeline.
    ///
    /// Operations run in call order, unlike Node's `sharp` where [`flip`](Self::flip)
    /// and [`flop`](Self::flop) always run before rotation.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::{Angle, Sharp};
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// # let bytes: &[u8] = &[
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let rotated = Sharp::from_bytes(bytes)
    ///     .resize(4, 2)
    ///     .rotate(Angle::D90)
    ///     .to_vec()?;
    /// let meta = Sharp::from_bytes(rotated).metadata()?;
    /// assert_eq!((meta.width, meta.height), (2, 4));
    /// # Ok(())
    /// # }
    /// ```
    pub fn rotate(mut self, angle: Angle) -> Self {
        self.ops.push(Op::Rotate(angle));
        self
    }

    /// Rotates the image clockwise by an arbitrary angle in `degrees`.
    ///
    /// Exposed corners are filled with [`Sharp::background`]. Multiples of 90
    /// degrees use fast lossless transposition. Non-finite values fail with
    /// [`SharpError::InvalidArgument`] when the pipeline runs.
    pub fn rotate_angle(mut self, degrees: f64) -> Self {
        self.ops.push(Op::RotateAngle(degrees));
        self
    }

    /// Mirrors the image vertically (top to bottom) at this stage of the pipeline.
    pub fn flip(mut self) -> Self {
        self.ops.push(Op::Flip);
        self
    }

    /// Mirrors the image horizontally (left to right) at this stage of the pipeline.
    pub fn flop(mut self) -> Self {
        self.ops.push(Op::Flop);
        self
    }

    /// Converts the image to 8-bit greyscale at this stage of the pipeline.
    pub fn grayscale(mut self) -> Self {
        self.ops.push(Op::Grayscale);
        self
    }

    /// Applies a Gaussian blur with standard deviation `sigma` (`0.3..=1000.0`).
    ///
    /// Values outside `0.3..=1000.0` or non-finite values fail with
    /// [`SharpError::InvalidArgument`] when the pipeline runs.
    pub fn blur(mut self, sigma: f64) -> Self {
        self.ops.push(Op::Blur(sigma));
        self
    }

    /// Sharpens the image using an unsharp mask with standard deviation `sigma` (`0.01..=1000.0`).
    ///
    /// Values outside `0.01..=1000.0` or non-finite values fail with
    /// [`SharpError::InvalidArgument`] when the pipeline runs.
    pub fn sharpen(mut self, sigma: f64) -> Self {
        self.ops.push(Op::Sharpen(sigma));
        self
    }

    /// Inverts the image's colour channels while keeping any alpha channel intact.
    pub fn negate(mut self) -> Self {
        self.ops.push(Op::Negate);
        self
    }

    /// Trims boring (solid or near-solid) borders matching the top-left pixel within `threshold`.
    ///
    /// `threshold` must be finite and non-negative (for example `10.0`). If the
    /// entire image matches the border colour, the image is left unchanged.
    pub fn trim(mut self, threshold: f64) -> Self {
        self.ops.push(Op::Trim(threshold));
        self
    }

    /// Pads the image edges by `(top, right, bottom, left)` pixels using [`Sharp::background`].
    pub fn extend(mut self, top: u32, right: u32, bottom: u32, left: u32) -> Self {
        self.ops.push(Op::Extend {
            top,
            right,
            bottom,
            left,
        });
        self
    }

    /// Removes any alpha channel by compositing onto a solid `background` colour.
    pub fn flatten(mut self, background: Color) -> Self {
        self.ops.push(Op::Flatten(background));
        self
    }

    /// Adjusts brightness, saturation, and hue in CIELCh colour space while preserving alpha.
    ///
    /// - `brightness`: lightness multiplier (`> 0.0`, `1.0` leaves lightness unchanged).
    /// - `saturation`: chroma multiplier (`>= 0.0`, `1.0` leaves saturation unchanged).
    /// - `hue`: hue rotation in degrees (`0.0` leaves hue unchanged).
    pub fn modulate(mut self, brightness: f64, saturation: f64, hue: f64) -> Self {
        self.ops.push(Op::Modulate {
            brightness,
            saturation,
            hue,
        });
        self
    }

    /// Loads all frames of an animated GIF or WebP input so animated WebP or GIF
    /// outputs preserve the full animation instead of only the first frame.
    pub fn animated(mut self) -> Self {
        self.animated = true;
        self
    }

    /// Composites `overlay` onto the image at this stage of the pipeline.
    ///
    /// The overlay is validated with the same format whitelist, `allow_svg`
    /// setting, and input pixel/channel limits as the base image.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::{Gravity, Overlay, Sharp};
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// # let base: &[u8] = &[
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let watermark = Overlay::from_bytes(base)
    ///     .gravity(Gravity::Southeast)
    ///     .opacity(0.5);
    /// let out = Sharp::from_bytes(base)
    ///     .resize(8, 8)
    ///     .composite(watermark)
    ///     .png()
    ///     .to_vec()?;
    /// assert!(out.starts_with(b"\x89PNG"));
    /// # Ok(())
    /// # }
    /// ```
    pub fn composite(mut self, overlay: Overlay) -> Self {
        self.ops.push(Op::Composite(overlay));
        self
    }

    /// Preserves input metadata (EXIF, XMP, IPTC, and ICC profiles) in the output.
    ///
    /// By default all metadata is stripped. If [`auto_orient`](Self::auto_orient)
    /// is also enabled, the EXIF orientation tag is still removed so viewers do
    /// not rotate the image a second time.
    pub fn keep_metadata(mut self) -> Self {
        self.keep_metadata = true;
        self
    }

    /// Sets an EXIF string tag on the output image and enables writing EXIF metadata.
    ///
    /// `tag` may be a full `libvips` EXIF field name such as
    /// `"exif-ifd0-Copyright"` or `"exif-ifd0-Artist"`, or a shorthand starting
    /// with `"ifd"` such as `"ifd0-Copyright"`. Call multiple times to set
    /// multiple tags.
    pub fn with_exif(mut self, tag: impl Into<String>, value: impl Into<String>) -> Self {
        self.exif.push((tag.into(), value.into()));
        self
    }

    /// Rotates and mirrors the image upright according to its EXIF orientation tag.
    ///
    /// This always runs before any other operation regardless of call position.
    /// Output images strip metadata, so omitting this leaves oriented inputs
    /// sideways.
    pub fn auto_orient(mut self) -> Self {
        self.auto_orient = true;
        self
    }

    /// Sets the output encoding format explicitly.
    ///
    /// When omitted, [`to_file`](Self::to_file) infers the format from the
    /// destination extension and [`to_vec`](Self::to_vec) preserves the input
    /// format if it is JPEG, PNG, WebP, or AVIF.
    pub fn format(mut self, format: Format) -> Self {
        self.format = Some(format);
        self
    }

    /// Encodes the output as JPEG.
    pub fn jpeg(self) -> Self {
        self.format(Format::Jpeg)
    }

    /// Encodes the output as lossless PNG.
    pub fn png(self) -> Self {
        self.format(Format::Png)
    }

    /// Encodes the output as WebP.
    pub fn webp(self) -> Self {
        self.format(Format::Webp)
    }

    /// Encodes the output as AVIF.
    pub fn avif(self) -> Self {
        self.format(Format::Avif)
    }

    /// Encodes the output as GIF.
    pub fn gif(self) -> Self {
        self.format(Format::Gif)
    }

    /// Sets the encoder quality (`1..=100`) for JPEG, WebP, and AVIF outputs.
    ///
    /// Passing a quality when encoding PNG fails with
    /// [`SharpError::InvalidArgument`] when the pipeline runs.
    pub fn quality(mut self, quality: u8) -> Self {
        self.quality = Some(quality);
        self
    }

    /// Rejects inputs whose pixel count (`width * height`) exceeds `pixels`.
    ///
    /// Checked from the image header before decoding pixels. The default is
    /// `268_402_689` (`16383 * 16383`), and inputs wider or taller than
    /// `65535` pixels are also rejected regardless of area. Passing `0` removes
    /// both limits. Because the default permits over 1 GB of decoded pixel data,
    /// services accepting untrusted uploads should configure a tighter limit.
    pub fn limit_input_pixels(mut self, pixels: u64) -> Self {
        self.limit_input_pixels = pixels;
        self
    }

    /// Rejects inputs with more than `channels` bands before decoding pixels.
    ///
    /// Protects against malformed headers (such as TIFF claiming thousands of
    /// channels) that trigger huge allocations. The default is `5` (enough for
    /// CMYK with alpha); passing `0` removes the limit.
    pub fn limit_input_channels(mut self, channels: u32) -> Self {
        self.limit_input_channels = channels;
        self
    }

    /// Rejects resize operations whose output would exceed `pixels` pixels.
    ///
    /// Checked before resizing runs, including padding added by
    /// [`Fit::Contain`]. The default is `268_402_689` (`16383 * 16383`);
    /// passing `0` removes the limit.
    pub fn limit_output_pixels(mut self, pixels: u64) -> Self {
        self.limit_output_pixels = pixels;
        self
    }

    /// Sets the decoding error threshold, defaulting to [`FailOn::Warning`].
    ///
    /// Use [`FailOn::None`] to salvage truncated or partially corrupt images.
    /// Pixels are decoded lazily, so damage errors occur during
    /// [`to_vec`](Self::to_vec) or [`to_file`](Self::to_file) rather than
    /// [`metadata`](Self::metadata).
    pub fn fail_on(mut self, fail_on: FailOn) -> Self {
        self.fail_on = fail_on;
        self
    }

    /// Enables SVG input, which is rejected by default.
    ///
    /// **Only call this for SVG you trust.** Small crafted SVGs can crash the
    /// process via deeply nested references or stall a worker thread for
    /// minutes, and neither can be prevented here. SVG pipelines are also
    /// serialized under a global lock because `libvips`'s SVG parser is not
    /// thread-safe on malformed input.
    pub fn allow_svg(mut self) -> Self {
        self.allow_svg = true;
        self
    }

    /// Aborts the pipeline with [`SharpError::TimedOut`] if it does not finish within `duration`.
    ///
    /// Applies to both synchronous ([`to_vec`](Self::to_vec), [`to_file`](Self::to_file))
    /// and asynchronous ([`to_vec_async`](Self::to_vec_async),
    /// [`to_file_async`](Self::to_file_async)) execution. Passing
    /// [`Duration::ZERO`] fails with [`SharpError::InvalidArgument`] when the
    /// pipeline runs.
    ///
    /// Cancellation is cooperative with `libvips` via `vips_image_set_kill`, so
    /// the pipeline stops at the next tile or region evaluation boundary.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::Sharp;
    /// use std::time::Duration;
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// # let bytes: &[u8] = &[
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let out = Sharp::from_bytes(bytes)
    ///     .timeout(Duration::from_secs(5))
    ///     .png()
    ///     .to_vec()?;
    /// assert!(out.starts_with(b"\x89PNG"));
    /// # Ok(())
    /// # }
    /// ```
    pub fn timeout(mut self, duration: Duration) -> Self {
        self.timeout = Some(duration);
        self
    }

    /// Reads header metadata from the input without decoding pixels or running queued operations.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::Sharp;
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// # let bytes: &[u8] = &[
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let meta = Sharp::from_bytes(bytes).metadata()?;
    /// assert_eq!(meta.format, "png");
    /// assert_eq!((meta.width, meta.height, meta.channels), (4, 4, 3));
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// - [`SharpError::InvalidArgument`] if the input byte slice is empty, or
    ///   if a file path is not a regular file, contains a NUL byte, or is not
    ///   valid UTF-8 on non-Unix platforms.
    /// - [`SharpError::Io`] if inspecting or opening the input file fails.
    /// - [`SharpError::UnsupportedInput`] if the detected format is not
    ///   supported or is SVG without [`allow_svg`](Self::allow_svg).
    /// - [`SharpError::Vips`] if `libvips` fails to initialize or parse the
    ///   image header.
    pub fn metadata(&self) -> Result<Metadata> {
        pipeline::metadata(self)
    }

    /// Executes the pipeline and returns the encoded image bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::Sharp;
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// # let bytes: &[u8] = &[
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let jpeg = Sharp::from_bytes(bytes).resize_width(2).jpeg().to_vec()?;
    /// assert!(jpeg.starts_with(&[0xff, 0xd8, 0xff]));
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// - [`SharpError::InvalidArgument`] if the pipeline configuration is invalid
    ///   (more than 64 operations, zero dimensions, coordinates above `i32::MAX`,
    ///   quality outside `1..=100`, quality set with PNG, an out-of-bounds
    ///   [`extract`](Self::extract) region, an SVG scaled past 32,767 pixels, an
    ///   input format such as GIF/TIFF/SVG without an explicit output format,
    ///   empty input bytes, or an invalid input file path).
    /// - [`SharpError::UnsupportedInput`] if the input format is not accepted.
    /// - [`SharpError::InputDimensionsTooLarge`], [`SharpError::InputTooLarge`],
    ///   [`SharpError::TooManyChannels`], or [`SharpError::OutputTooLarge`] if a
    ///   configured limit is exceeded.
    /// - [`SharpError::Io`] if opening the input file fails.
    /// - [`SharpError::TimedOut`] if [`timeout`](Self::timeout) elapses before
    ///   the pipeline completes.
    /// - [`SharpError::Vips`] if `libvips` fails to decode, transform, or encode
    ///   the image.
    pub fn to_vec(self) -> Result<Vec<u8>> {
        pipeline::run(&self, None)
    }

    /// Executes the pipeline and streams the encoded image directly into `writer`.
    ///
    /// Encoded chunks are pushed to `writer` through `libvips`'s custom target
    /// interface without buffering the entire output in memory, and `writer` is
    /// flushed when encoding finishes.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::Sharp;
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// # let bytes: &[u8] = &[
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let mut out = Vec::new();
    /// Sharp::from_bytes(bytes).resize_width(2).jpeg().to_writer(&mut out)?;
    /// assert!(out.starts_with(&[0xff, 0xd8, 0xff]));
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns any error documented on [`to_vec`](Self::to_vec), as well as
    /// [`SharpError::StreamIo`] if reading from a custom input stream or
    /// writing/flushing `writer` fails.
    pub fn to_writer(self, mut writer: impl Write) -> Result<()> {
        pipeline::run_to_writer(&self, None, &mut writer)
    }

    /// Executes the pipeline and writes the encoded image atomically to `path`.
    ///
    /// `path` may point to the same file as the input. The destination is
    /// replaced via a temporary file and rename so failures leave any existing
    /// file untouched, unless the file is writable inside a read-only
    /// directory, in which case it is overwritten in place.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use sharp_rs::{Fit, Sharp};
    ///
    /// # fn main() -> sharp_rs::Result<()> {
    /// Sharp::from_path("input.jpg")
    ///     .resize(800, 600)
    ///     .fit(Fit::Inside)
    ///     .to_file("output.webp")?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns any error documented on [`to_vec`](Self::to_vec), as well as
    /// [`SharpError::InvalidArgument`] if no output format was set and `path`
    /// lacks a `.jpg`, `.jpeg`, `.png`, `.webp`, or `.avif` extension, or
    /// [`SharpError::Io`] if writing or renaming the output file fails.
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

struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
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
    let file = match options.open(&temporary) {
        Ok(file) => file,
        // A file can be writable in a directory that isn't.
        Err(error) if error.kind() == ErrorKind::PermissionDenied && target.is_file() => {
            return std::fs::write(&target, bytes);
        }
        Err(error) => return Err(error),
    };
    // Declared before `file` is dropped so the file handle is closed before
    // `TempFileGuard::drop` unlinks it (required on Windows if write_all fails).
    let mut temp_guard = TempFileGuard(Some(temporary.clone()));
    {
        let mut file = file;
        file.write_all(bytes)?;
    }
    if let Ok(existing) = std::fs::metadata(&target) {
        std::fs::set_permissions(&temporary, existing.permissions())?;
    }
    std::fs::rename(&temporary, &target)?;
    temp_guard.disarm();
    Ok(())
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
        "gif" => Ok(Format::Gif),
        _ => Err(SharpError::InvalidArgument(format!(
            "can't choose a format from the file name {}; use .format() or a \
             .jpg, .png, .webp, .avif or .gif extension",
            path.display()
        ))),
    }
}

/// Async terminal methods for Tokio runtimes, gated behind the `tokio` feature.
///
/// Work runs on Tokio's blocking thread pool so async tasks are never stalled.
/// Callers beyond [`set_max_pipelines`](crate::set_max_pipelines) wait
/// asynchronously without occupying a blocking thread. Dropping a queued future
/// cancels it before execution begins, and dropping a running
/// [`to_vec_async`](Self::to_vec_async) or [`to_file_async`](Self::to_file_async)
/// future signals `libvips` to abort the in-flight pipeline.
#[cfg(feature = "tokio")]
impl Sharp {
    /// Creates a pipeline that streams encoded input bytes from an async `reader`.
    ///
    /// Reads are bridged onto the active Tokio runtime when executed from an
    /// async terminal method such as [`to_vec_async`](Self::to_vec_async),
    /// [`to_async_writer`](Self::to_async_writer), or
    /// [`metadata_async`](Self::metadata_async). As with
    /// [`from_reader`](Self::from_reader), a reader-backed pipeline can only be
    /// executed once.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::Sharp;
    /// use std::io::Cursor;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> sharp_rs::Result<()> {
    /// # let bytes: Vec<u8> = vec![
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let meta = Sharp::from_async_reader(Cursor::new(bytes))
    ///     .metadata_async()
    ///     .await?;
    /// assert_eq!((meta.width, meta.height), (4, 4));
    /// # Ok(())
    /// # }
    /// ```
    pub fn from_async_reader(reader: impl tokio::io::AsyncRead + Unpin + Send + 'static) -> Self {
        let handle = tokio::runtime::Handle::try_current().ok();
        let cancel = Arc::new(Mutex::new(None));
        let bridge = AsyncReadBridge {
            reader,
            handle,
            cancel: Arc::clone(&cancel),
        };
        Self::new(Input::Reader(ReaderSlot {
            reader: Arc::new(Mutex::new(Some(Box::new(bridge)))),
            cancel,
        }))
    }

    /// Reads header metadata asynchronously on Tokio's blocking pool; see [`metadata`](Self::metadata).
    ///
    /// # Errors
    ///
    /// Returns any error documented on [`metadata`](Self::metadata), or
    /// [`SharpError::TaskFailed`] if the blocking task panics or is cancelled.
    pub async fn metadata_async(&self) -> Result<Metadata> {
        let sharp = self.clone();
        run_blocking_cancellable(move |cancel| pipeline::metadata_cancellable(&sharp, Some(cancel)))
            .await
    }

    /// Executes the pipeline asynchronously and returns the encoded bytes; see [`to_vec`](Self::to_vec).
    ///
    /// Dropping the returned future signals `libvips` to abort the running
    /// pipeline and release its concurrency slot as soon as evaluation stops.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::Sharp;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> sharp_rs::Result<()> {
    /// # let bytes: &[u8] = &[
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let webp = Sharp::from_bytes(bytes).webp().to_vec_async().await?;
    /// assert_eq!(&webp[8..12], b"WEBP");
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns any error documented on [`to_vec`](Self::to_vec), or
    /// [`SharpError::TaskFailed`] if the blocking task panics or is cancelled.
    pub async fn to_vec_async(self) -> Result<Vec<u8>> {
        run_blocking_cancellable(move |cancel| pipeline::run_cancellable(&self, None, Some(cancel)))
            .await
    }

    /// Executes the pipeline asynchronously and writes atomically to `path`; see [`to_file`](Self::to_file).
    ///
    /// Dropping the returned future signals `libvips` to abort the running
    /// pipeline and avoids writing the destination file.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use sharp_rs::Sharp;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> sharp_rs::Result<()> {
    /// Sharp::from_path("input.jpg")
    ///     .resize_width(800)
    ///     .to_file_async("output.webp")
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns any error documented on [`to_file`](Self::to_file), or
    /// [`SharpError::TaskFailed`] if the blocking task panics or is cancelled.
    pub async fn to_file_async(self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref().to_path_buf();
        run_blocking_cancellable(move |cancel| {
            let preferred = if self.format.is_none() {
                Some(format_from_extension(&path)?)
            } else {
                None
            };
            let bytes = pipeline::run_cancellable(&self, preferred, Some(cancel.clone()))?;
            cancel.check()?;
            write_atomically(&path, &bytes).map_err(|source| SharpError::Io { path, source })
        })
        .await
    }

    /// Executes the pipeline asynchronously and streams the encoded image directly into `writer`.
    ///
    /// Writes are bridged onto the active Tokio runtime from Tokio's blocking
    /// thread pool without buffering the entire encoded output in memory.
    ///
    /// # Examples
    ///
    /// ```
    /// use sharp_rs::Sharp;
    ///
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> sharp_rs::Result<()> {
    /// # let bytes: &[u8] = &[
    /// #     137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 4,
    /// #     0, 0, 0, 4, 8, 2, 0, 0, 0, 38, 147, 9, 41, 0, 0, 0, 16, 73, 68, 65, 84,
    /// #     120, 156, 99, 248, 207, 192, 0, 71, 12, 196, 113, 0, 174, 147, 15, 241,
    /// #     208, 95, 35, 158, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    /// # ];
    /// let out: Vec<u8> = Vec::new();
    /// Sharp::from_bytes(bytes).png().to_async_writer(out).await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns any error documented on [`to_writer`](Self::to_writer), or
    /// [`SharpError::TaskFailed`] if the blocking task panics or is cancelled.
    pub async fn to_async_writer(
        self,
        writer: impl tokio::io::AsyncWrite + Unpin + Send + 'static,
    ) -> Result<()> {
        let handle = tokio::runtime::Handle::current();
        run_blocking_cancellable(move |cancel| {
            let mut bridge = AsyncWriteBridge {
                writer,
                handle,
                cancel: cancel.clone(),
            };
            pipeline::run_to_writer_cancellable(&self, None, &mut bridge, Some(cancel.clone()))?;
            cancel.check()?;
            bridge.shutdown().map_err(|err| {
                if let Some(reason) = cancel.reason() {
                    reason.into_error()
                } else {
                    SharpError::StreamIo(err)
                }
            })
        })
        .await
    }
}

#[cfg(feature = "tokio")]
struct CancelOnDrop {
    token: Option<CancelToken>,
}

#[cfg(feature = "tokio")]
impl CancelOnDrop {
    fn new(token: CancelToken) -> Self {
        Self { token: Some(token) }
    }

    fn disarm(&mut self) {
        self.token = None;
    }
}

#[cfg(feature = "tokio")]
impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            token.cancel(CancelReason::Cancelled);
        }
    }
}

#[cfg(feature = "tokio")]
fn block_on_cancellable<T>(
    handle: &tokio::runtime::Handle,
    cancel: Option<&CancelToken>,
    mut op: impl FnMut(&mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<T>>,
) -> std::io::Result<T> {
    use std::future::Future;
    use std::task::Poll;

    handle.block_on(async {
        let notified = cancel.map(CancelToken::notified);
        let mut notified = std::pin::pin!(notified);
        std::future::poll_fn(|cx| {
            if let Some(token) = cancel {
                if token.reason().is_some() {
                    return Poll::Ready(Err(cancelled_io_error()));
                }
                if let Some(n) = notified.as_mut().as_pin_mut()
                    && n.poll(cx).is_ready()
                {
                    notified.set(None);
                }
                if token.reason().is_some() {
                    return Poll::Ready(Err(cancelled_io_error()));
                }
            }
            op(cx)
        })
        .await
    })
}

#[cfg(feature = "tokio")]
struct AsyncReadBridge<R> {
    reader: R,
    handle: Option<tokio::runtime::Handle>,
    cancel: Arc<Mutex<Option<CancelToken>>>,
}

#[cfg(feature = "tokio")]
impl<R: tokio::io::AsyncRead + Unpin> Read for AsyncReadBridge<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let handle = match self.handle.as_ref() {
            Some(handle) => handle.clone(),
            None => tokio::runtime::Handle::try_current().map_err(|_| {
                std::io::Error::other(
                    "from_async_reader requires an active Tokio runtime; use an async terminal method",
                )
            })?,
        };
        let cancel = self
            .cancel
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        block_on_cancellable(&handle, cancel.as_ref(), |cx| {
            let mut read_buf = tokio::io::ReadBuf::new(buf);
            match std::pin::Pin::new(&mut self.reader).poll_read(cx, &mut read_buf) {
                std::task::Poll::Ready(Ok(())) => {
                    std::task::Poll::Ready(Ok(read_buf.filled().len()))
                }
                std::task::Poll::Ready(Err(err)) => std::task::Poll::Ready(Err(err)),
                std::task::Poll::Pending => std::task::Poll::Pending,
            }
        })
    }
}

#[cfg(feature = "tokio")]
struct AsyncWriteBridge<W> {
    writer: W,
    handle: tokio::runtime::Handle,
    cancel: CancelToken,
}

#[cfg(feature = "tokio")]
impl<W: tokio::io::AsyncWrite + Unpin> AsyncWriteBridge<W> {
    fn shutdown(&mut self) -> std::io::Result<()> {
        block_on_cancellable(&self.handle, Some(&self.cancel), |cx| {
            std::pin::Pin::new(&mut self.writer).poll_shutdown(cx)
        })
    }
}

#[cfg(feature = "tokio")]
impl<W: tokio::io::AsyncWrite + Unpin> Write for AsyncWriteBridge<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        block_on_cancellable(&self.handle, Some(&self.cancel), |cx| {
            std::pin::Pin::new(&mut self.writer).poll_write(cx, buf)
        })
    }

    fn flush(&mut self) -> std::io::Result<()> {
        block_on_cancellable(&self.handle, Some(&self.cancel), |cx| {
            std::pin::Pin::new(&mut self.writer).poll_flush(cx)
        })
    }
}

#[cfg(feature = "tokio")]
async fn run_blocking_cancellable<T: Send + 'static>(
    work: impl FnOnce(CancelToken) -> Result<T> + Send + 'static,
) -> Result<T> {
    let permit = crate::limits::ASYNC_PIPELINES.acquire().await;
    let token = CancelToken::new();
    let mut guard = CancelOnDrop::new(token.clone());
    // Held by the work rather than this future so the concurrency slot is
    // released only once libvips has finished aborting and freed its buffers.
    let result = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work(token)
    })
    .await;
    guard.disarm();
    result.map_err(|error| SharpError::TaskFailed(error.to_string()))?
}
