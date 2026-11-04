//! Mutated image bytes straight into the decoder path.
//!
//! The decoders are libvips' C code, which libFuzzer cannot see into (no coverage
//! feedback) and ASan cannot check, so this target is mostly blind mutation of the
//! seed images. What it can check is our wrapper's behaviour around hostile input:
//! no panic, no hang, `limit_input_pixels` honoured, and any output well formed.
#![no_main]

use libfuzzer_sys::fuzz_target;
use sharp_rs::{FailOn, Fit, Sharp, SharpError};
use sharp_rs_fuzz::headers;

/// Bounds decoding so a mutated header can't ask for gigabytes.
const LIMIT: u64 = 1 << 20;
const MAX_INPUT: usize = 256 * 1024;

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_INPUT {
        return;
    }

    let metadata = Sharp::from_bytes(data.to_vec()).allow_svg().metadata();
    if let Ok(meta) = &metadata {
        assert!(
            meta.width > 0 && meta.height > 0,
            "metadata with an empty size: {meta:?}"
        );
        assert!(
            meta.channels > 0 && meta.pages > 0,
            "metadata without bands or pages: {meta:?}"
        );
    }

    // Forgiving decode: as much as possible, then a small resize.
    let lenient = Sharp::from_bytes(data.to_vec())
        .allow_svg()
        .limit_input_pixels(LIMIT)
        .fail_on(FailOn::None)
        .auto_orient()
        .resize(24, 24)
        .fit(Fit::Inside)
        .png()
        .to_vec();
    match (&metadata, &lenient) {
        (Ok(meta), Err(error)) if meta.width as u64 * meta.height as u64 > LIMIT => {
            assert!(
                matches!(
                    error,
                    SharpError::InputTooLarge { .. } | SharpError::InputDimensionsTooLarge { .. }
                ),
                "{}x{} is over the limit but the error is {error:?}",
                meta.width,
                meta.height
            );
        }
        (Ok(meta), Ok(_)) => assert!(
            meta.width as u64 * meta.height as u64 <= LIMIT,
            "an image of {}x{} got past a limit of {LIMIT} pixels",
            meta.width,
            meta.height
        ),
        _ => {}
    }
    if let Ok(bytes) = &lenient {
        let (width, height) =
            headers::dimensions(bytes).expect("output PNG has no readable header");
        assert!(
            (1..=24).contains(&width) && (1..=24).contains(&height) && width.max(height) == 24,
            "resize(24, 24) Inside produced {width}x{height}"
        );
    }

    // Strict decode: the default, which must fail cleanly on damage rather than misbehave.
    let _ = Sharp::from_bytes(data.to_vec())
        .allow_svg()
        .limit_input_pixels(LIMIT)
        .resize(16, 16)
        .fit(Fit::Cover)
        .jpeg()
        .to_vec();
});
