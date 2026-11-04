//! Compares sharp-rs with what Node's `sharp` produced for the same inputs and operations.
//!
//! `parity/manifest.tsv` is written by `parity/generate.cjs` from real sharp, so running these
//! tests needs neither Node nor a network. Each case is an input in `parity/fixtures`, a list
//! of operations, and what sharp made of them: the output size and a hash of every decoded
//! sample (or, for encoded output, the length and hash of the bytes).
//!
//! The hashes are exact because they were checked to be: the same libvips gives the same
//! pixels, and the same JPEG, PNG and WebP bytes, on macOS arm64, Linux arm64 and Linux
//! x86-64. The one exception is AVIF, whose encoder gives files of slightly different
//! sizes (up to 2%) on different architectures, so AVIF is compared by length within 5%
//! and by the dimensions it decodes to.
//!
//! The values only hold for the libvips the manifest was made with, so with any other version
//! only the output size is compared. Set `PARITY_RELAXED=1` to do the same by choice.
//!
//! To look at a failing case, set `PARITY_DUMP=<dir>`: the actual output of every case is
//! written to `<dir>/<n>.png` (or `.jpeg`, `.webp`, `.avif`), where `n` counts the manifest's
//! cases from zero; `node generate.cjs --dump <dir>` writes what sharp made under the same names.

use sharp_rs::{Angle, Color, Fit, Format, Sharp};
use std::io::Cursor;
use std::path::PathBuf;

const MANIFEST: &str = include_str!("parity/manifest.tsv");

/// The libvips that `parity/manifest.tsv` was generated with.
const PINNED_LIBVIPS: (i32, i32, i32) = (8, 18, 7);

struct Case<'a> {
    index: usize,
    kind: &'a str,
    group: &'a str,
    input: &'a str,
    ops: Vec<&'a str>,
    expected: Vec<&'a str>,
}

impl Case<'_> {
    fn label(&self) -> String {
        format!("{} [{}]", self.input, self.ops.join(" "))
    }
}

fn cases() -> Vec<Case<'static>> {
    MANIFEST
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .enumerate()
        .map(|(index, line)| {
            let fields: Vec<&str> = line.split('\t').collect();
            Case {
                index,
                kind: fields[0],
                group: fields[1],
                input: fields[2],
                ops: fields[3].split(' ').filter(|op| !op.is_empty()).collect(),
                expected: fields[4..].to_vec(),
            }
        })
        .collect()
}

fn pinned_libvips() -> bool {
    // SAFETY: vips_version only reports the version the library was built as.
    let version = unsafe {
        (
            sharp_rs_sys::vips_version(0),
            sharp_rs_sys::vips_version(1),
            sharp_rs_sys::vips_version(2),
        )
    };
    version == PINNED_LIBVIPS
}

/// Whether to compare only output sizes, because exact values are not known to hold.
fn relaxed() -> bool {
    if std::env::var_os("PARITY_RELAXED").is_some_and(|value| value != "0") {
        return true;
    }
    if !pinned_libvips() {
        eprintln!("parity: libvips is not {PINNED_LIBVIPS:?}, so only output sizes are compared");
        return true;
    }
    false
}

fn parity_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/parity")
        .join(relative)
}

/// Builds the pipeline for a case's operations, and says which format to write.
fn pipeline(case: &Case) -> (Sharp, Format) {
    let mut sharp = Sharp::from_path(parity_path(&format!("fixtures/{}", case.input)));
    let mut format = Format::Png;
    for op in &case.ops {
        let parts: Vec<&str> = op.split(':').collect();
        let number = |i: usize| parts[i].parse::<u32>().unwrap();
        sharp = match parts[0] {
            "orient" => sharp.auto_orient(),
            "w" => sharp.resize_width(number(1)),
            "h" => sharp.resize_height(number(1)),
            "wh" => sharp.resize(number(1), number(2)),
            "fit" => sharp.fit(match parts[1] {
                "cover" => Fit::Cover,
                "contain" => Fit::Contain,
                "fill" => Fit::Fill,
                "inside" => Fit::Inside,
                "outside" => Fit::Outside,
                other => panic!("unknown fit {other}"),
            }),
            "we" => sharp.without_enlargement(),
            "bg" => sharp.background(Color::rgba(
                number(1) as u8,
                number(2) as u8,
                number(3) as u8,
                number(4) as u8,
            )),
            "extract" => sharp.extract(number(1), number(2), number(3), number(4)),
            "rot" => sharp.rotate(match number(1) {
                90 => Angle::D90,
                180 => Angle::D180,
                270 => Angle::D270,
                other => panic!("unknown angle {other}"),
            }),
            "flip" => sharp.flip(),
            "flop" => sharp.flop(),
            "q" => sharp.quality(number(1) as u8),
            "jpeg" => {
                format = Format::Jpeg;
                sharp
            }
            "png" => {
                format = Format::Png;
                sharp
            }
            "webp" => {
                format = Format::Webp;
                sharp
            }
            "avif" => {
                format = Format::Avif;
                sharp
            }
            other => panic!("unknown op {other}"),
        };
    }
    (sharp.format(format), format)
}

/// The samples of a decoded PNG. 16-bit samples are stored as little-endian bytes.
struct Decoded {
    width: u32,
    height: u32,
    channels: usize,
    depth: u32,
    bytes: Vec<u8>,
}

impl Decoded {
    fn shape(&self) -> String {
        format!(
            "{}x{}x{}@{}",
            self.width, self.height, self.channels, self.depth
        )
    }

    /// Samples as numbers on a 0 to 255 scale, whatever the bit depth.
    fn levels(&self) -> Vec<f64> {
        if self.depth == 16 {
            self.bytes
                .chunks(2)
                .map(|s| f64::from(u16::from_le_bytes([s[0], s[1]])) / 257.0)
                .collect()
        } else {
            self.bytes.iter().map(|s| f64::from(*s)).collect()
        }
    }
}

fn decode(png: &[u8]) -> Decoded {
    let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    data.truncate(info.buffer_size());
    let depth = info.bit_depth as u32;
    if depth == 16 {
        // PNG stores 16-bit samples big-endian.
        for sample in data.chunks_mut(2) {
            sample.swap(0, 1);
        }
    }
    Decoded {
        width: info.width,
        height: info.height,
        channels: info.color_type.samples(),
        depth,
        bytes: data,
    }
}

/// FNV-1a, 64 bit, the same as `generate.cjs`.
fn hash(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Zeroes the colour of fully transparent pixels, which is invisible.
fn zero_invisible_colour(image: &mut Decoded) {
    let sample = (image.depth / 8) as usize;
    let pixel = image.channels * sample;
    for pixel in image.bytes.chunks_mut(pixel) {
        let (colour, alpha) = pixel.split_at_mut(pixel.len() - sample);
        if alpha.iter().all(|byte| *byte == 0) {
            colour.fill(0);
        }
    }
}

/// How far apart two same-sized images are: the largest and the mean difference per sample.
fn difference(actual: &Decoded, expected: &Decoded) -> (f64, f64) {
    let (a, e) = (actual.levels(), expected.levels());
    let differences: Vec<f64> = a.iter().zip(&e).map(|(a, e)| (a - e).abs()).collect();
    let max = differences.iter().copied().fold(0.0, f64::max);
    (
        max,
        differences.iter().sum::<f64>() / differences.len() as f64,
    )
}

fn dump(case: &Case, extension: &str, bytes: &[u8]) {
    if let Some(dir) = std::env::var_os("PARITY_DUMP") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{}.{extension}", case.index)), bytes).unwrap();
    }
}

/// Why a case differs from sharp, or `None` if it doesn't.
fn check(case: &Case, relaxed: bool) -> Option<String> {
    let (sharp, format) = pipeline(case);
    let output = match sharp.to_vec() {
        Ok(output) => output,
        Err(error) => return Some(format!("failed: {error}")),
    };
    match case.kind {
        "px" => {
            dump(case, "png", &output);
            let mut actual = decode(&output);
            let (shape, expected_hash, mode) =
                (case.expected[0], case.expected[1], case.expected[2]);
            if actual.shape() != shape {
                return Some(format!("is {}, sharp makes {shape}", actual.shape()));
            }
            if relaxed {
                return None;
            }
            if mode == "alpha0" {
                zero_invisible_colour(&mut actual);
            }
            if hash(&actual.bytes) == expected_hash {
                return None;
            }
            match mode.strip_prefix("tolerance:") {
                Some(tolerance) => {
                    let [file, max_allowed, mean_allowed] =
                        tolerance.split(':').collect::<Vec<_>>()[..]
                    else {
                        panic!("malformed mode {mode}");
                    };
                    let (max_allowed, mean_allowed): (f64, f64) =
                        (max_allowed.parse().unwrap(), mean_allowed.parse().unwrap());
                    let expected =
                        decode(&std::fs::read(parity_path(&format!("expected/{file}"))).unwrap());
                    let (max, mean) = difference(&actual, &expected);
                    (max > max_allowed || mean > mean_allowed).then(|| {
                        format!("differs from sharp by up to {max:.1} (mean {mean:.3}) of 255; allowed {max_allowed} ({mean_allowed})")
                    })
                }
                None => Some("has pixels that differ from sharp's".to_string()),
            }
        }
        "enc" => {
            dump(case, &format!("{format:?}").to_lowercase(), &output);
            if relaxed {
                return None;
            }
            let (shape, length, expected_hash, mode) = (
                case.expected[0],
                case.expected[1],
                case.expected[2],
                case.expected[3],
            );
            let length: usize = length.parse().unwrap();
            match Sharp::from_bytes(output.clone()).metadata() {
                Ok(metadata) if format!("{}x{}", metadata.width, metadata.height) == shape => {}
                other => return Some(format!("does not decode as {shape}: {other:?}")),
            }
            match mode.strip_prefix("approx:") {
                Some(percent) => {
                    let slack = length * percent.parse::<usize>().unwrap() / 100;
                    (output.len().abs_diff(length) > slack).then(|| {
                        format!(
                            "is {} bytes, sharp makes {length} (allowed +-{slack})",
                            output.len()
                        )
                    })
                }
                None if output.len() != length => {
                    Some(format!("is {} bytes, sharp makes {length}", output.len()))
                }
                None => (hash(&output) != expected_hash)
                    .then(|| "has the right length but different bytes".to_string()),
            }
        }
        other => panic!("unknown case kind {other}"),
    }
}

/// Runs every case in a group, and reports all the ones that differ together.
#[track_caller]
fn assert_group_matches_sharp(group: &str) {
    let relaxed = relaxed();
    let cases: Vec<Case> = cases()
        .into_iter()
        .filter(|case| case.group == group)
        .collect();
    assert!(!cases.is_empty(), "the manifest has no cases in `{group}`");
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            check(case, relaxed).map(|why| format!("  #{} {} {why}", case.index, case.label()))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} `{group}` cases differ from sharp:\n{}",
        failures.len(),
        cases.len(),
        failures
            .iter()
            .take(25)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

mod pixels {
    use super::*;

    #[test]
    fn fit_sizes_and_without_enlargement_match_sharp() {
        assert_group_matches_sharp("fit");
    }

    #[test]
    fn resizing_one_dimension_matches_sharp() {
        assert_group_matches_sharp("single-dimension");
    }

    #[test]
    fn contain_backgrounds_match_sharp() {
        assert_group_matches_sharp("contain-background");
    }

    #[test]
    fn rotate_flip_and_flop_match_sharp() {
        assert_group_matches_sharp("transform");
    }

    #[test]
    fn transforms_around_a_resize_match_sharp() {
        assert_group_matches_sharp("rotate-then-resize");
    }

    #[test]
    fn extracting_before_and_after_resizing_matches_sharp() {
        assert_group_matches_sharp("extract");
    }

    #[test]
    fn auto_orient_matches_sharp() {
        assert_group_matches_sharp("auto-orient");
    }

    #[test]
    fn cmyk_icc_16_bit_and_grey_inputs_match_sharp() {
        assert_group_matches_sharp("colour");
    }

    #[test]
    fn alpha_is_resized_like_sharp() {
        assert_group_matches_sharp("alpha");
    }

    #[test]
    fn avif_and_gif_inputs_match_sharp() {
        assert_group_matches_sharp("format-inputs");
    }
}

mod encoded {
    use super::*;

    #[test]
    fn jpeg_png_webp_and_avif_bytes_match_sharp() {
        assert_group_matches_sharp("encode");
    }
}

mod harness {
    use super::*;

    const GROUPS: [&str; 11] = [
        "fit",
        "single-dimension",
        "contain-background",
        "transform",
        "rotate-then-resize",
        "extract",
        "auto-orient",
        "colour",
        "alpha",
        "format-inputs",
        "encode",
    ];

    #[test]
    fn every_group_in_the_manifest_is_checked_by_a_test() {
        let missing: Vec<&str> = cases()
            .iter()
            .map(|case| case.group)
            .filter(|group| !GROUPS.contains(group))
            .collect();
        assert!(missing.is_empty(), "no test runs the groups {missing:?}");
    }

    #[test]
    fn the_hash_is_fnv_1a_64() {
        assert_eq!(hash(b""), "cbf29ce484222325");
        assert_eq!(hash(b"a"), "af63dc4c8601ec8c");
        assert_eq!(hash(b"foobar"), "85944171f73967e8");
    }

    #[test]
    fn a_one_level_pixel_change_is_reported() {
        let image = |last: u8| Decoded {
            width: 2,
            height: 1,
            channels: 3,
            depth: 8,
            bytes: vec![1, 2, 3, 4, 5, last],
        };
        assert_ne!(hash(&image(6).bytes), hash(&image(7).bytes));
        assert_eq!(difference(&image(6), &image(7)), (1.0, 1.0 / 6.0));
    }

    #[test]
    fn invisible_colour_is_ignored_only_where_alpha_is_zero() {
        let mut image = Decoded {
            width: 2,
            height: 1,
            channels: 4,
            depth: 8,
            bytes: vec![9, 8, 7, 0, 9, 8, 7, 1],
        };
        zero_invisible_colour(&mut image);
        assert_eq!(image.bytes, [0, 0, 0, 0, 9, 8, 7, 1]);
    }

    #[test]
    fn every_input_in_the_manifest_exists() {
        // A case with a typo in its input name would otherwise be reported once per group.
        let missing: Vec<String> = cases()
            .iter()
            .filter(|case| !parity_path(&format!("fixtures/{}", case.input)).exists())
            .map(|case| case.label())
            .collect();
        assert!(missing.is_empty(), "missing fixtures: {missing:?}");
    }
}
