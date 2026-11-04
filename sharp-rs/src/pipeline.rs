//! Turns a [`Sharp`] builder into libvips calls. The order of steps and the
//! sizing rules follow Node's `sharp`.

use crate::error::{Result, SharpError};
use crate::sharp::{Color, Fit, Format, Input, Op, Resize, Sharp};
use crate::vips::{with_vips, Image, Source};
use crate::Metadata;
use std::ffi::CString;

/// Runs the pipeline. `preferred` is the format to use if the builder didn't
/// set one; with neither, the image is re-encoded in its input format.
pub(crate) fn run(sharp: &Sharp, preferred: Option<Format>) -> Result<Vec<u8>> {
    validate(sharp)?;
    with_vips(|| {
        let source = open(&sharp.input)?;
        let input = Image::from_source(&source)?;
        let format = match sharp.format.or(preferred) {
            Some(format) => format,
            None => input_format(&input)?,
        };
        let save_string = save_string(format, sharp.quality)?;

        let mut image = if sharp.auto_orient { input.auto_orient()? } else { input };
        image = to_working_colourspace(image)?;
        for op in &sharp.ops {
            image = apply(image, op, sharp)?;
        }
        image.into_srgb()?.encode(&save_string)
    })
}

pub(crate) fn metadata(input: &Input) -> Result<Metadata> {
    with_vips(|| {
        let source = open(input)?;
        let image = Image::from_source(&source)?;
        Ok(Metadata {
            format: image.loader().as_deref().map(format_name).unwrap_or_default().to_string(),
            width: image.width() as u32,
            height: image.height() as u32,
            channels: image.bands() as u32,
            has_alpha: image.has_alpha(),
            orientation: image.orientation(),
            pages: image.pages() as u32,
        })
    })
}

fn open(input: &Input) -> Result<Source> {
    match input {
        Input::Path(path) => Source::from_path(path),
        Input::Bytes(bytes) if bytes.is_empty() => {
            Err(SharpError::InvalidArgument("input buffer is empty".to_string()))
        }
        Input::Bytes(bytes) => Source::from_bytes(bytes),
    }
}

fn validate(sharp: &Sharp) -> Result<()> {
    let invalid = |message: String| Err(SharpError::InvalidArgument(message));

    for op in &sharp.ops {
        match *op {
            Op::Resize(Resize { width, height }) => {
                if width == Some(0) || height == Some(0) {
                    return invalid("resize dimensions must be greater than zero".to_string());
                }
                check_coordinates(&[width.unwrap_or(1), height.unwrap_or(1)])?;
            }
            Op::Extract { left, top, width, height } => {
                if width == 0 || height == 0 {
                    return invalid("extract dimensions must be greater than zero".to_string());
                }
                check_coordinates(&[left, top, width, height])?;
            }
            Op::Rotate(_) | Op::Flip | Op::Flop => {}
        }
    }

    if let Some(quality) = sharp.quality {
        if !(1..=100).contains(&quality) {
            return invalid(format!("quality must be between 1 and 100, got {quality}"));
        }
    }
    Ok(())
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
fn save_string(format: Format, quality: Option<u8>) -> Result<CString> {
    let quality_or = |default: u8| quality.unwrap_or(default);
    let save_string = match format {
        Format::Jpeg => format!(".jpg[Q={},subsample-mode=on,keep=none]", quality_or(80)),
        Format::Webp => format!(".webp[Q={},keep=none]", quality_or(80)),
        Format::Avif => format!(".avif[Q={},subsample-mode=off,keep=none]", quality_or(50)),
        Format::Png if quality.is_some() => {
            return Err(SharpError::InvalidArgument(
                "PNG is lossless and has no quality setting".to_string(),
            ));
        }
        Format::Png => ".png[keep=none]".to_string(),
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

fn apply(image: Image, op: &Op, sharp: &Sharp) -> Result<Image> {
    match *op {
        Op::Resize(resize) => apply_resize(image, resize, sharp),
        Op::Extract { left, top, width, height } => {
            // Checked here because libvips' error text is unreliable under concurrency.
            if u64::from(left) + u64::from(width) > image.width() as u64
                || u64::from(top) + u64::from(height) > image.height() as u64
            {
                return Err(SharpError::InvalidArgument(format!(
                    "extract region {width}x{height} at ({left}, {top}) is outside the {}x{} image",
                    image.width(),
                    image.height()
                )));
            }
            image.extract(left as i32, top as i32, width as i32, height as i32)
        }
        Op::Rotate(angle) => image.rotate(angle.to_vips()),
        Op::Flip => image.flip_vertical(),
        Op::Flop => image.flip_horizontal(),
    }
}

fn apply_resize(image: Image, resize: Resize, sharp: &Sharp) -> Result<Image> {
    let target_width = resize.width.map(|width| width as i32);
    let target_height = resize.height.map(|height| height as i32);
    let (hshrink, vshrink) = resolve_shrink(
        image.width(),
        image.height(),
        target_width,
        target_height,
        sharp.fit,
        sharp.without_enlargement,
    );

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
            let (crop_width, crop_height) = (resized.width().min(width), resized.height().min(height));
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
    image.embed(left, top, width.max(image.width()), height.max(image.height()), &colour)
}

/// Adds an alpha channel if `background` needs one, and returns the background
/// with one value per band of the returned image.
fn apply_background(image: Image, background: Color) -> Result<(Image, Vec<f64>)> {
    let multiplier = if image.is_16_bit() { 256.0 } else { 1.0 };
    let (red, green, blue) = (background.r as f64, background.g as f64, background.b as f64);

    let mut colour = if image.bands() > 2 {
        vec![multiplier * red, multiplier * green, multiplier * blue]
    } else {
        vec![multiplier * (0.2126 * red + 0.7152 * green + 0.0722 * blue)]
    };

    let needs_alpha = background.a < 255 || image.has_alpha();
    let image = if needs_alpha && !image.has_alpha() { image.add_alpha()? } else { image };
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
            assert_eq!(resolve_shrink(400, 300, Some(100), Some(100), fit, false), (3.0, 3.0));
        }
    }

    #[test]
    fn contain_and_inside_scale_by_the_larger_shrink() {
        for fit in [Fit::Contain, Fit::Inside] {
            assert_eq!(resolve_shrink(400, 300, Some(100), Some(100), fit, false), (4.0, 4.0));
        }
    }

    #[test]
    fn fill_scales_each_axis_independently() {
        assert_eq!(resolve_shrink(400, 300, Some(100), Some(100), Fit::Fill, false), (4.0, 3.0));
        assert_eq!(resolve_shrink(400, 300, Some(100), None, Fit::Fill, false), (4.0, 1.0));
        assert_eq!(resolve_shrink(400, 300, None, Some(100), Fit::Fill, false), (1.0, 3.0));
    }

    #[test]
    fn a_single_dimension_keeps_the_aspect_ratio() {
        assert_eq!(resolve_shrink(400, 300, Some(100), None, Fit::Cover, false), (4.0, 4.0));
        assert_eq!(resolve_shrink(400, 300, None, Some(100), Fit::Cover, false), (3.0, 3.0));
    }

    #[test]
    fn without_enlargement_never_scales_up() {
        assert_eq!(resolve_shrink(100, 50, Some(400), Some(400), Fit::Cover, true), (1.0, 1.0));
    }

    #[test]
    fn shrink_is_capped_so_an_axis_cannot_reach_zero() {
        assert_eq!(resolve_shrink(1000, 1, Some(10), None, Fit::Cover, false), (100.0, 1.0));
    }
}
