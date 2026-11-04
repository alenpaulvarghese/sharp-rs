//! Structured fuzzing of the whole builder over real, intact seed images.
//!
//! Because the inputs are valid, libvips errors are not "normal" here. The target
//! checks, for every generated pipeline:
//!
//! - no panic, abort or hang;
//! - a pipeline that is valid by construction returns `Ok` (any `Err` is a finding,
//!   notably libvips "out of order read" from sequential access);
//! - the output is the format asked for, decodes, and has the size an independent
//!   model predicts;
//! - running the same pipeline twice gives identical bytes;
//! - `InvalidArgument` / `InputTooLarge` appear only for arguments that are
//!   really invalid / really too large.
#![no_main]

use arbitrary::Arbitrary;
use libfuzzer_sys::{fuzz_target, Corpus};
use sharp_rs::{Angle, Color, FailOn, Fit, Format, Sharp, SharpError};
use sharp_rs_fuzz::headers;
use sharp_rs_fuzz::model::{self, Expect, Scenario, Step};
use sharp_rs_fuzz::{Kind, SEEDS};

/// A resize dimension: mostly sensible, sometimes an edge case.
#[derive(Arbitrary, Debug, Clone, Copy)]
enum Dim {
    Tiny(u8),
    Small(u8),
    Medium(u16),
    One,
    Zero,
    /// Beyond what libvips accepts as a coordinate (> i32::MAX).
    Overflow(u16),
}

impl Dim {
    fn get(self) -> u32 {
        match self {
            Dim::Tiny(v) => 1 + (v % 8) as u32,
            Dim::Small(v) => 1 + (v % 96) as u32,
            Dim::Medium(v) => 1 + (v % 600) as u32,
            Dim::One => 1,
            Dim::Zero => 0,
            Dim::Overflow(v) => i32::MAX as u32 + 1 + v as u32,
        }
    }
}

#[derive(Arbitrary, Debug, Clone, Copy)]
enum FitArg {
    Cover,
    Contain,
    Fill,
    Inside,
    Outside,
}

#[derive(Arbitrary, Debug, Clone, Copy)]
enum AngleArg {
    D90,
    D180,
    D270,
}

#[derive(Arbitrary, Debug, Clone, Copy)]
enum FormatArg {
    Jpeg,
    Png,
    Webp,
    Avif,
}

#[derive(Arbitrary, Debug, Clone, Copy)]
enum FailArg {
    None,
    Truncated,
    Error,
    Warning,
}

#[derive(Arbitrary, Debug, Clone, Copy)]
enum LimitArg {
    Unlimited,
    /// Exactly the image's pixel count: allowed.
    Exact,
    /// One pixel short: must be rejected.
    OneShort,
    Tiny,
    Max,
}

/// An extract either stays inside the image as the model understands it, or is raw.
#[derive(Arbitrary, Debug, Clone, Copy)]
enum ExtractArg {
    /// Fractions of the current size, so it fits by construction.
    Inside {
        left: u16,
        top: u16,
        width: u16,
        height: u16,
    },
    /// Arbitrary numbers, which are often outside the image or empty.
    Raw {
        left: u16,
        top: u16,
        width: u16,
        height: u16,
    },
}

#[derive(Arbitrary, Debug, Clone)]
enum Call {
    Resize(Dim, Dim),
    ResizeWidth(Dim),
    ResizeHeight(Dim),
    Fit(FitArg),
    Background(u8, u8, u8, u8),
    WithoutEnlargement,
    Extract(ExtractArg),
    Rotate(AngleArg),
    Flip,
    Flop,
    AutoOrient,
    Format(FormatArg),
    Quality(u8),
    LimitInputPixels(LimitArg),
    FailOn(FailArg),
}

#[derive(Arbitrary, Debug)]
struct Case {
    seed: u8,
    calls: Vec<Call>,
}

fn fit(arg: FitArg) -> Fit {
    match arg {
        FitArg::Cover => Fit::Cover,
        FitArg::Contain => Fit::Contain,
        FitArg::Fill => Fit::Fill,
        FitArg::Inside => Fit::Inside,
        FitArg::Outside => Fit::Outside,
    }
}

fn angle(arg: AngleArg) -> Angle {
    match arg {
        AngleArg::D90 => Angle::D90,
        AngleArg::D180 => Angle::D180,
        AngleArg::D270 => Angle::D270,
    }
}

fn format(arg: FormatArg) -> Format {
    match arg {
        FormatArg::Jpeg => Format::Jpeg,
        FormatArg::Png => Format::Png,
        FormatArg::Webp => Format::Webp,
        FormatArg::Avif => Format::Avif,
    }
}

fn fail_on(arg: FailArg) -> FailOn {
    match arg {
        FailArg::None => FailOn::None,
        FailArg::Truncated => FailOn::Truncated,
        FailArg::Error => FailOn::Error,
        FailArg::Warning => FailOn::Warning,
    }
}

/// Most quality values are valid, some are deliberately not.
fn quality(raw: u8) -> u8 {
    if raw % 8 == 0 {
        raw
    } else {
        1 + raw % 100
    }
}

/// Position `fraction` of the way from 0 to `max` (inclusive).
fn fraction(raw: u16, max: u64) -> u32 {
    (raw as u64 * max / u16::MAX as u64) as u32
}

fn run_case(case: &Case) -> Corpus {
    let seed = &SEEDS[case.seed as usize % SEEDS.len()];
    let calls = &case.calls[..case.calls.len().min(12)];

    // Replay the calls twice: once onto the builder, once into the model's view.
    let mut scenario = Scenario {
        seed,
        steps: Vec::new(),
        auto_orient: false,
        fit: Fit::Cover,
        without_enlargement: false,
        format: None,
        quality: None,
        limit: 268_402_689,
    };
    let mut sharp = Sharp::from_bytes(seed.bytes.to_vec()).allow_svg();

    // The model needs sizes to build "inside" extracts, so it tracks them as it goes.
    // `Scenario` is only evaluated at the end; here we just need a plausible current size,
    // so ask the model about the steps recorded so far.
    for call in calls {
        match *call {
            Call::Resize(w, h) => {
                let (w, h) = (w.get(), h.get());
                sharp = sharp.resize(w, h);
                set_resize(&mut scenario, Some(w), Some(h));
            }
            Call::ResizeWidth(w) => {
                sharp = sharp.resize_width(w.get());
                set_resize(&mut scenario, Some(w.get()), None);
            }
            Call::ResizeHeight(h) => {
                sharp = sharp.resize_height(h.get());
                set_resize(&mut scenario, None, Some(h.get()));
            }
            Call::Fit(f) => {
                sharp = sharp.fit(fit(f));
                scenario.fit = fit(f);
            }
            Call::Background(r, g, b, a) => sharp = sharp.background(Color::rgba(r, g, b, a)),
            Call::WithoutEnlargement => {
                sharp = sharp.without_enlargement();
                scenario.without_enlargement = true;
            }
            Call::Extract(arg) => {
                let (left, top, width, height) = match arg {
                    ExtractArg::Inside {
                        left,
                        top,
                        width,
                        height,
                    } => {
                        let (cw, ch) = current_size(&scenario);
                        let l = fraction(left, cw.saturating_sub(1));
                        let t = fraction(top, ch.saturating_sub(1));
                        let w = 1 + fraction(width, cw.saturating_sub(l as u64 + 1));
                        let h = 1 + fraction(height, ch.saturating_sub(t as u64 + 1));
                        (l, t, w, h)
                    }
                    ExtractArg::Raw {
                        left,
                        top,
                        width,
                        height,
                    } => (
                        left as u32 % 700,
                        top as u32 % 700,
                        width as u32 % 700,
                        height as u32 % 700,
                    ),
                };
                sharp = sharp.extract(left, top, width, height);
                scenario.steps.push(Step::Extract {
                    left,
                    top,
                    width,
                    height,
                });
            }
            Call::Rotate(a) => {
                sharp = sharp.rotate(angle(a));
                scenario.steps.push(Step::Rotate(angle(a)));
            }
            Call::Flip => sharp = sharp.flip(),
            Call::Flop => sharp = sharp.flop(),
            Call::AutoOrient => {
                sharp = sharp.auto_orient();
                scenario.auto_orient = true;
            }
            Call::Format(f) => {
                sharp = sharp.format(format(f));
                scenario.format = Some(format(f));
            }
            Call::Quality(q) => {
                let q = quality(q);
                sharp = sharp.quality(q);
                scenario.quality = Some(q);
            }
            Call::LimitInputPixels(l) => {
                let pixels = seed.width as u64 * seed.height as u64;
                let limit = match l {
                    LimitArg::Unlimited => 0,
                    LimitArg::Exact => pixels,
                    LimitArg::OneShort => pixels - 1,
                    LimitArg::Tiny => 1,
                    LimitArg::Max => u64::MAX,
                };
                sharp = sharp.limit_input_pixels(limit);
                scenario.limit = limit;
            }
            Call::FailOn(f) => sharp = sharp.fail_on(fail_on(f)),
        }
    }

    let expected = model::expect(&scenario);
    if expected == Expect::Skip {
        return Corpus::Reject;
    }

    let describe = || {
        format!(
            "seed {} ({:?}), calls {:#?}\nmodel: {:?}",
            seed.name, seed.kind, calls, expected
        )
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sharp.clone().to_vec()));
    let result = match result {
        Ok(result) => result,
        Err(_) => panic!("PANIC inside sharp-rs\n{}", describe()),
    };

    match (&expected, result) {
        (Expect::Ok { format, size }, Ok(bytes)) => {
            check_output(&bytes, *format, Some(*size), &describe);
            check_deterministic(&sharp, &bytes, &describe);
        }
        (Expect::OkOrInvalid { format }, Ok(bytes)) => {
            check_output(&bytes, format.unwrap(), None, &describe);
            check_deterministic(&sharp, &bytes, &describe);
        }
        (Expect::OkOrInvalid { .. }, Err(SharpError::InvalidArgument(_))) => {}
        (Expect::TooLarge, Err(SharpError::InputTooLarge { .. })) => {}
        (Expect::Invalid(_), Err(SharpError::InvalidArgument(_))) => {}
        (expected, Ok(bytes)) => panic!(
            "UNEXPECTED SUCCESS ({} bytes), model says {expected:?}\n{}",
            bytes.len(),
            describe()
        ),
        (_, Err(error)) => panic!("UNEXPECTED ERROR: {error}\n  {error:?}\n{}", describe()),
    }
    Corpus::Keep
}

/// Mirrors `Sharp::resize*`: a pipeline has one resize and the last call wins.
fn set_resize(scenario: &mut Scenario, width: Option<u32>, height: Option<u32>) {
    scenario
        .steps
        .retain(|step| !matches!(step, Step::Resize { .. }));
    scenario.steps.push(Step::Resize { width, height });
}

/// A conservative current size (the low end of the model's range) for building
/// in-bounds extracts. Falls back to 1x1 if the model can't say.
fn current_size(scenario: &Scenario) -> (u64, u64) {
    let probe = Scenario {
        format: Some(Format::Png),
        quality: None,
        limit: 0,
        ..scenario.clone()
    };
    match model::expect(&probe) {
        Expect::Ok { size, .. } => (size.w.lo, size.h.lo),
        _ => (1, 1),
    }
}

fn check_output(
    bytes: &[u8],
    format: Format,
    size: Option<model::Size>,
    describe: &dyn Fn() -> String,
) {
    let kind = match format {
        Format::Jpeg => Kind::Jpeg,
        Format::Png => Kind::Png,
        Format::Webp => Kind::Webp,
        Format::Avif => Kind::Avif,
        _ => unreachable!(),
    };
    assert_eq!(
        headers::sniff(bytes),
        Some(kind),
        "WRONG OUTPUT FORMAT\n{}",
        describe()
    );
    let Some((width, height)) = headers::dimensions(bytes) else {
        panic!(
            "OUTPUT HEADER UNREADABLE ({} bytes)\n{}",
            bytes.len(),
            describe()
        );
    };
    if let Some(size) = size {
        assert!(
            size.w.contains(width as u64) && size.h.contains(height as u64),
            "WRONG OUTPUT SIZE {width}x{height}, expected w {:?} h {:?}\n{}",
            size.w,
            size.h,
            describe()
        );
    }
    // The pixels must decode too, not just the header (this reads the whole image).
    match Sharp::from_bytes(bytes.to_vec()).png().to_vec() {
        Ok(_) => {}
        Err(error) => panic!("OUTPUT DOES NOT DECODE: {error}\n{}", describe()),
    }
    match Sharp::from_bytes(bytes.to_vec()).metadata() {
        Ok(meta) => {
            let agrees = (meta.width, meta.height) == (width, height);
            assert!(
                agrees,
                "metadata {}x{} disagrees with the header {width}x{height}\n{}",
                meta.width,
                meta.height,
                describe()
            );
        }
        Err(error) => panic!("OUTPUT METADATA FAILS: {error}\n{}", describe()),
    }
}

fn check_deterministic(sharp: &Sharp, first: &[u8], describe: &dyn Fn() -> String) {
    match sharp.clone().to_vec() {
        Ok(second) => assert!(
            second == first,
            "NOT DETERMINISTIC: {} vs {} bytes\n{}",
            first.len(),
            second.len(),
            describe()
        ),
        Err(error) => panic!("SECOND RUN FAILED: {error}\n{}", describe()),
    }
}

fuzz_target!(|case: Case| -> Corpus { run_case(&case) });
