//! What a pipeline should do, worked out from the README and sharp's documented
//! resize rules without calling the code under test.
//!
//! Sizes that depend on rounding are tracked as inclusive ranges, so that the
//! model only claims what the documentation promises (a size within one pixel
//! of the exact calculation) and the check can't fail on a rounding choice.

use crate::{Kind, Seed};
use sharp_rs::{Angle, Fit, Format};

/// Largest side any stage may have. WebP's own limit is 16383.
pub const MAX_SIDE: u64 = 16_000;
/// Cap on the pixels of any stage, to keep each run fast and small.
pub const MAX_AREA: u64 = 1 << 20;
/// AVIF encoding is slow, so it gets a much smaller budget.
pub const MAX_AREA_AVIF: u64 = 1 << 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub lo: u64,
    pub hi: u64,
}

impl Range {
    pub fn exact(v: u64) -> Self {
        Self { lo: v, hi: v }
    }
    fn around(v: f64, slack: u64) -> Self {
        let v = v.round().max(1.0) as u64;
        Self {
            lo: v.saturating_sub(slack).max(1),
            hi: v + slack,
        }
    }
    fn union(self, other: Self) -> Self {
        Self {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }
    pub fn contains(&self, v: u64) -> bool {
        (self.lo..=self.hi).contains(&v)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub w: Range,
    pub h: Range,
}

impl Size {
    fn exact(w: u64, h: u64) -> Self {
        Self {
            w: Range::exact(w),
            h: Range::exact(h),
        }
    }
    fn swapped(self) -> Self {
        Self {
            w: self.h,
            h: self.w,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Step {
    Resize {
        width: Option<u32>,
        height: Option<u32>,
    },
    Extract {
        left: u32,
        top: u32,
        width: u32,
        height: u32,
    },
    Rotate(Angle),
}

/// The whole pipeline, with each setting at its final value (the last call wins).
#[derive(Clone, Debug)]
pub struct Scenario {
    pub seed: &'static Seed,
    pub steps: Vec<Step>,
    pub auto_orient: bool,
    pub fit: Fit,
    pub without_enlargement: bool,
    pub format: Option<Format>,
    pub quality: Option<u8>,
    /// `limit_input_pixels`, 0 meaning unlimited.
    pub limit: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expect {
    /// The pipeline must succeed and produce this format and size.
    Ok { format: Format, size: Size },
    /// The pipeline must succeed in the given format. The size isn't known
    /// (an extract may or may not fit a size that depends on rounding), or it
    /// must fail with `InvalidArgument`.
    OkOrInvalid { format: Option<Format> },
    /// Must fail with `InputTooLarge`.
    TooLarge,
    /// Must fail with `InvalidArgument`.
    Invalid(&'static str),
    /// Too big or slow to be a good test; skip.
    Skip,
}

fn input_format(kind: Kind) -> Option<Format> {
    match kind {
        Kind::Jpeg => Some(Format::Jpeg),
        Kind::Png => Some(Format::Png),
        Kind::Webp => Some(Format::Webp),
        Kind::Avif => Some(Format::Avif),
        Kind::Gif | Kind::Tiff | Kind::Svg => None,
    }
}

/// What a resize does to an image of `size`: the size after it and the largest
/// intermediate image that has to exist on the way.
#[derive(Clone, Copy, Debug)]
struct Resized {
    out: Size,
    /// Width and height of the biggest stage, as an upper bound.
    peak: (u64, u64),
}

fn resize(size: Size, width: Option<u32>, height: Option<u32>, fit: Fit, woe: bool) -> Resized {
    let mut out: Option<Size> = None;
    let mut peak = (0u64, 0u64);
    for w in [size.w.lo, size.w.hi] {
        for h in [size.h.lo, size.h.hi] {
            let (point, stage) = resize_point(w, h, width, height, fit, woe);
            out = Some(match out {
                None => point,
                Some(seen) => Size {
                    w: seen.w.union(point.w),
                    h: seen.h.union(point.h),
                },
            });
            peak = (peak.0.max(stage.0), peak.1.max(stage.1));
        }
    }
    Resized {
        out: out.unwrap(),
        peak,
    }
}

fn resize_point(
    w: u64,
    h: u64,
    width: Option<u32>,
    height: Option<u32>,
    fit: Fit,
    woe: bool,
) -> (Size, (u64, u64)) {
    let (wf, hf) = (w as f64, h as f64);
    let cap = |s: f64| if woe { s.min(1.0) } else { s };
    let scaled = |s: f64| (Range::around(wf * s, 1), Range::around(hf * s, 1));
    let stage = |r: (Range, Range)| (r.0.hi, r.1.hi);

    match (width, height) {
        (Some(rw), Some(rh)) => {
            let (rw, rh) = (rw as u64, rh as u64);
            let (sw, sh) = (rw as f64 / wf, rh as f64 / hf);
            match fit {
                Fit::Fill => {
                    // Each axis is scaled to its own target; without enlargement an axis never grows.
                    let size = if woe {
                        Size::exact(rw.min(w), rh.min(h))
                    } else {
                        Size::exact(rw, rh)
                    };
                    (size, (size.w.hi, size.h.hi))
                }
                Fit::Cover => {
                    let s = cap(sw.max(sh));
                    let inter = scaled(s);
                    let out = if woe {
                        let narrow = |r: Range, target: u64| Range {
                            lo: r.lo.min(target),
                            hi: r.hi.min(target),
                        };
                        Size {
                            w: narrow(inter.0, rw),
                            h: narrow(inter.1, rh),
                        }
                    } else {
                        // Cover promises exactly the requested size.
                        Size::exact(rw, rh)
                    };
                    (out, stage(inter))
                }
                Fit::Contain => {
                    let inter = scaled(cap(sw.min(sh)));
                    // The canvas is always the requested size.
                    let out = Size::exact(rw, rh);
                    (out, (stage(inter).0.max(rw), stage(inter).1.max(rh)))
                }
                Fit::Inside | Fit::Outside => {
                    let s = if fit == Fit::Inside {
                        sw.min(sh)
                    } else {
                        sw.max(sh)
                    };
                    let (ow, oh) = scaled(cap(s));
                    (Size { w: ow, h: oh }, (ow.hi, oh.hi))
                }
            }
        }
        (Some(rw), None) => {
            let rw = rw as u64;
            if fit == Fit::Fill {
                let size = Size::exact(if woe { rw.min(w) } else { rw }, h);
                return (size, (size.w.hi, size.h.hi));
            }
            let s = cap(rw as f64 / wf);
            let (ow, oh) = scaled(s);
            // The requested side stays exact unless nothing pads it: `Contain` extends the
            // canvas to it, as Node's sharp does, even under `without_enlargement`.
            let ow = if woe && fit != Fit::Contain {
                ow
            } else {
                Range::exact(rw)
            };
            (Size { w: ow, h: oh }, (ow.hi, oh.hi))
        }
        (None, Some(rh)) => {
            let rh = rh as u64;
            if fit == Fit::Fill {
                let size = Size::exact(w, if woe { rh.min(h) } else { rh });
                return (size, (size.w.hi, size.h.hi));
            }
            let s = cap(rh as f64 / hf);
            let (ow, oh) = scaled(s);
            let oh = if woe && fit != Fit::Contain {
                oh
            } else {
                Range::exact(rh)
            };
            (Size { w: ow, h: oh }, (ow.hi, oh.hi))
        }
        (None, None) => (Size::exact(w, h), (w, h)),
    }
}

/// Works out what `scenario` must do.
pub fn expect(scenario: &Scenario) -> Expect {
    let seed = scenario.seed;

    // Rejected before any image is read.
    for step in &scenario.steps {
        let bad = match *step {
            Step::Resize { width, height } => {
                width == Some(0)
                    || height == Some(0)
                    || width.is_some_and(|v| v > i32::MAX as u32)
                    || height.is_some_and(|v| v > i32::MAX as u32)
            }
            Step::Extract {
                left,
                top,
                width,
                height,
            } => {
                width == 0
                    || height == 0
                    || [left, top, width, height]
                        .iter()
                        .any(|v| *v > i32::MAX as u32)
            }
            Step::Rotate(_) => false,
        };
        if bad {
            return Expect::Invalid("zero or oversized dimension");
        }
    }
    if scenario.quality.is_some_and(|q| !(1..=100).contains(&q)) {
        return Expect::Invalid("quality outside 1..=100");
    }

    // Rejected from the header.
    let pixels = seed.width as u64 * seed.height as u64;
    if scenario.limit > 0 && pixels > scenario.limit {
        return Expect::TooLarge;
    }

    // Rejected once the format is known.
    let Some(format) = scenario.format.or_else(|| input_format(seed.kind)) else {
        return Expect::Invalid("input format can't be written back");
    };
    if format == Format::Png && scenario.quality.is_some() {
        return Expect::Invalid("PNG has no quality");
    }

    let budget = if format == Format::Avif {
        MAX_AREA_AVIF
    } else {
        MAX_AREA
    };
    let too_big = |(w, h): (u64, u64)| w > MAX_SIDE || h > MAX_SIDE || w * h > budget;

    let mut size = Size::exact(seed.width as u64, seed.height as u64);
    if scenario.auto_orient && (5..=8).contains(&seed.orientation) {
        size = size.swapped();
    }
    if too_big((size.w.hi, size.h.hi)) {
        return Expect::Skip;
    }
    for step in &scenario.steps {
        match *step {
            Step::Resize { width, height } => {
                let resized = resize(
                    size,
                    width,
                    height,
                    scenario.fit,
                    scenario.without_enlargement,
                );
                if too_big(resized.peak) {
                    return Expect::Skip;
                }
                size = resized.out;
            }
            Step::Extract {
                left,
                top,
                width,
                height,
            } => {
                let (right, bottom) = (left as u64 + width as u64, top as u64 + height as u64);
                if right > size.w.hi || bottom > size.h.hi {
                    return Expect::Invalid("extract outside the image");
                }
                if right > size.w.lo || bottom > size.h.lo {
                    return Expect::OkOrInvalid {
                        format: Some(format),
                    };
                }
                size = Size::exact(width as u64, height as u64);
            }
            Step::Rotate(Angle::D90 | Angle::D270) => size = size.swapped(),
            Step::Rotate(Angle::D180) => {}
        }
    }
    Expect::Ok { format, size }
}
