mod common;

use common::*;
use sharp_rs::{Angle, BlendMode, Color, FailOn, Fit, Format, Gravity, Overlay, Sharp, SharpError};

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];

fn dimensions(sharp: Sharp) -> (u32, u32) {
    let pixels = decode_png(&sharp.png().to_vec().unwrap());
    (pixels.width, pixels.height)
}

/// 40x20 with a red left half and a blue right half.
fn halves() -> Sharp {
    Sharp::from_bytes(rgb_png(40, 20, |x, _| if x < 20 { RED } else { BLUE }))
}

fn invalid_argument(result: sharp_rs::Result<Vec<u8>>) -> String {
    match result {
        Err(SharpError::InvalidArgument(message)) => message,
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

mod resize {
    use super::*;

    fn resized(fit: Fit) -> (u32, u32) {
        dimensions(
            Sharp::from_bytes(solid_png(400, 300))
                .resize(100, 100)
                .fit(fit),
        )
    }

    #[test]
    fn cover_crops_to_exact_dimensions() {
        assert_eq!(resized(Fit::Cover), (100, 100));
    }

    #[test]
    fn cover_is_the_default() {
        assert_eq!(
            dimensions(Sharp::from_bytes(solid_png(400, 300)).resize(100, 100)),
            (100, 100)
        );
    }

    #[test]
    fn contain_pads_to_exact_dimensions() {
        assert_eq!(resized(Fit::Contain), (100, 100));
    }

    #[test]
    fn fill_stretches_to_exact_dimensions() {
        assert_eq!(resized(Fit::Fill), (100, 100));
    }

    #[test]
    fn inside_fits_within_the_box() {
        assert_eq!(resized(Fit::Inside), (100, 75));
    }

    #[test]
    fn outside_covers_the_box() {
        assert_eq!(resized(Fit::Outside), (133, 100));
    }

    #[test]
    fn one_dimension_keeps_the_aspect_ratio() {
        let source = || Sharp::from_bytes(solid_png(400, 300));
        assert_eq!(dimensions(source().resize_width(200)), (200, 150));
        assert_eq!(dimensions(source().resize_height(150)), (200, 150));
    }

    #[test]
    fn enlarges_by_default() {
        assert_eq!(
            dimensions(Sharp::from_bytes(solid_png(10, 10)).resize_width(40)),
            (40, 40)
        );
    }

    #[test]
    fn without_enlargement_keeps_small_images() {
        let image = Sharp::from_bytes(solid_png(10, 10))
            .resize_width(40)
            .without_enlargement();
        assert_eq!(dimensions(image), (10, 10));
    }

    #[test]
    fn a_later_resize_replaces_the_earlier_one() {
        let image = Sharp::from_bytes(solid_png(100, 100))
            .resize_width(10)
            .resize_width(50);
        assert_eq!(dimensions(image), (50, 50));
    }

    #[test]
    fn fit_applies_regardless_of_call_order() {
        let image = Sharp::from_bytes(solid_png(400, 300))
            .fit(Fit::Inside)
            .resize(100, 100);
        assert_eq!(dimensions(image), (100, 75));
    }

    #[test]
    fn cover_crops_from_the_centre() {
        // A blue stripe down the middle, and only that survives a centred square crop.
        let image = rgb_png(
            300,
            100,
            |x, _| if (100..200).contains(&x) { BLUE } else { RED },
        );
        let pixels = decode_png(
            &Sharp::from_bytes(image)
                .resize(100, 100)
                .png()
                .to_vec()
                .unwrap(),
        );
        assert_close(pixels.at(50, 50), &BLUE, 2);
        assert_close(pixels.at(5, 50), &BLUE, 2);
        assert_close(pixels.at(95, 50), &BLUE, 2);
    }

    #[test]
    fn contain_pads_with_the_background_colour() {
        let output = Sharp::from_bytes(solid_png(100, 50))
            .resize(100, 100)
            .fit(Fit::Contain)
            .background(Color::rgb(0, 255, 0))
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&output);
        assert_close(pixels.at(50, 5), &[0, 255, 0], 0);
        assert_close(pixels.at(50, 50), &[128, 128, 128], 1);
    }

    #[test]
    fn contain_with_a_transparent_background_adds_alpha() {
        let output = Sharp::from_bytes(solid_png(100, 50))
            .resize(100, 100)
            .fit(Fit::Contain)
            .background(Color::TRANSPARENT)
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&output);
        assert_eq!(pixels.channels, 4);
        assert_eq!(pixels.at(50, 5)[3], 0);
        assert_eq!(pixels.at(50, 50)[3], 255);
    }

    #[test]
    fn transparent_pixels_do_not_bleed_colour_when_resizing() {
        // Half opaque white, half fully transparent *black*. Without premultiplied
        // alpha, the edge would blend towards black and show a dark halo.
        let image = rgba_png(100, 10, |x, _| {
            if x < 50 {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 0]
            }
        });
        let output = Sharp::from_bytes(image)
            .resize_width(25)
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&output);
        for x in 0..pixels.width {
            let pixel = pixels.at(x, 1);
            if pixel[3] > 16 {
                assert!(pixel[0] >= 240, "dark fringe at x={x}: {pixel:?}");
            }
        }
    }

    #[test]
    fn rejects_zero_dimensions() {
        let result = Sharp::from_bytes(solid_png(10, 10))
            .resize(0, 10)
            .png()
            .to_vec();
        assert!(invalid_argument(result).contains("greater than zero"));
    }
}

mod extract {
    use super::*;

    #[test]
    fn returns_the_requested_region() {
        let output = halves().extract(20, 5, 10, 10).png().to_vec().unwrap();
        let pixels = decode_png(&output);
        assert_eq!((pixels.width, pixels.height), (10, 10));
        assert_close(pixels.at(5, 5), &BLUE, 0);
    }

    #[test]
    fn out_of_bounds_explains_the_problem() {
        let message = invalid_argument(halves().extract(30, 0, 20, 20).png().to_vec());
        assert!(
            message.contains("20x20 at (30, 0)") && message.contains("40x20"),
            "{message}"
        );
    }

    #[test]
    fn rejects_zero_dimensions() {
        let result = halves().extract(0, 0, 0, 10).png().to_vec();
        assert!(invalid_argument(result).contains("greater than zero"));
    }

    #[test]
    fn rejects_values_libvips_cannot_represent() {
        let result = halves().extract(u32::MAX, 0, 1, 1).png().to_vec();
        assert!(invalid_argument(result).contains("too large"));
    }

    #[test]
    fn can_run_before_and_after_a_resize() {
        let image = Sharp::from_bytes(solid_png(100, 100))
            .extract(0, 0, 50, 50)
            .resize_width(20)
            .extract(0, 0, 10, 5);
        assert_eq!(dimensions(image), (10, 5));
    }
}

mod orientation {
    use super::*;

    #[test]
    fn rotate_turns_clockwise() {
        let pixels = decode_png(&halves().rotate(Angle::D90).png().to_vec().unwrap());
        assert_eq!((pixels.width, pixels.height), (20, 40));
        assert_close(pixels.at(10, 5), &RED, 0);
        assert_close(pixels.at(10, 35), &BLUE, 0);
    }

    #[test]
    fn rotate_180_and_270() {
        let half_turn = decode_png(&halves().rotate(Angle::D180).png().to_vec().unwrap());
        assert_eq!((half_turn.width, half_turn.height), (40, 20));
        assert_close(half_turn.at(5, 10), &BLUE, 0);

        let three_quarters = decode_png(&halves().rotate(Angle::D270).png().to_vec().unwrap());
        assert_eq!((three_quarters.width, three_quarters.height), (20, 40));
        assert_close(three_quarters.at(10, 5), &BLUE, 0);
    }

    #[test]
    fn operations_run_in_call_order() {
        let rotated_first = halves().rotate(Angle::D90).extract(0, 0, 20, 10);
        assert_eq!(dimensions(rotated_first), (20, 10));

        let extracted_first = halves().extract(0, 0, 20, 10).rotate(Angle::D90);
        assert_eq!(dimensions(extracted_first), (10, 20));
    }

    #[test]
    fn flip_swaps_top_and_bottom() {
        let image = rgb_png(10, 10, |_, y| if y < 5 { RED } else { BLUE });
        let pixels = decode_png(&Sharp::from_bytes(image).flip().png().to_vec().unwrap());
        assert_close(pixels.at(5, 2), &BLUE, 0);
    }

    #[test]
    fn flop_swaps_left_and_right() {
        let pixels = decode_png(&halves().flop().png().to_vec().unwrap());
        assert_close(pixels.at(5, 10), &BLUE, 0);
    }

    #[test]
    fn auto_orient_applies_the_exif_tag() {
        let output = Sharp::from_path(fixture("orientation-6.jpg"))
            .auto_orient()
            .png()
            .to_vec();
        let pixels = decode_png(&output.unwrap());
        assert_eq!((pixels.width, pixels.height), (20, 40));
        assert_close(pixels.at(10, 5), &RED, 8);
        assert_close(pixels.at(10, 35), &BLUE, 8);
    }

    #[test]
    fn auto_orient_runs_first_wherever_it_is_called() {
        let image = Sharp::from_path(fixture("orientation-6.jpg"))
            .extract(0, 0, 20, 40)
            .auto_orient();
        assert_eq!(dimensions(image), (20, 40));
    }

    #[test]
    fn without_auto_orient_pixels_are_left_as_stored() {
        let image = Sharp::from_path(fixture("orientation-6.jpg"));
        assert_eq!(dimensions(image), (40, 20));
    }
}

mod output {
    use super::*;

    #[test]
    fn writes_each_format() {
        let source = || Sharp::from_bytes(solid_png(16, 16));
        assert!(
            source()
                .jpeg()
                .to_vec()
                .unwrap()
                .starts_with(&[0xff, 0xd8, 0xff])
        );
        assert!(source().png().to_vec().unwrap().starts_with(b"\x89PNG"));
        let webp = source().webp().to_vec().unwrap();
        assert!(webp.starts_with(b"RIFF") && &webp[8..12] == b"WEBP");
        let avif = source().avif().to_vec().unwrap();
        assert_eq!(&avif[4..12], b"ftypavif");
    }

    #[test]
    fn format_selects_like_the_shorthand_methods() {
        let output = Sharp::from_bytes(solid_png(8, 8))
            .format(Format::Webp)
            .to_vec()
            .unwrap();
        assert_eq!(&output[8..12], b"WEBP");
    }

    #[test]
    fn keeps_the_input_format_when_none_is_set() {
        let jpeg = Sharp::from_bytes(solid_png(8, 8)).jpeg().to_vec().unwrap();
        let again = Sharp::from_bytes(jpeg).resize_width(4).to_vec().unwrap();
        assert!(again.starts_with(&[0xff, 0xd8, 0xff]));

        let avif = Sharp::from_bytes(solid_png(16, 16))
            .avif()
            .to_vec()
            .unwrap();
        let again = Sharp::from_bytes(avif).to_vec().unwrap();
        assert_eq!(&again[4..12], b"ftypavif");
    }

    #[test]
    fn formats_it_cannot_write_must_be_chosen_explicitly() {
        let message = invalid_argument(Sharp::from_path(fixture("animated.gif")).to_vec());
        assert!(
            message.contains("gif") && message.contains(".png()"),
            "{message}"
        );
        assert!(
            Sharp::from_path(fixture("animated.gif"))
                .png()
                .to_vec()
                .is_ok()
        );
    }

    #[test]
    fn quality_changes_the_output_size() {
        let noise = rgb_png(64, 64, |x, y| {
            [(x * 37) as u8, (y * 91) as u8, (x * y) as u8]
        });
        for format in [Format::Jpeg, Format::Webp, Format::Avif] {
            let encode = |q| {
                Sharp::from_bytes(noise.clone())
                    .format(format)
                    .quality(q)
                    .to_vec()
                    .unwrap()
            };
            assert!(encode(90).len() > encode(10).len(), "{format:?}");
        }
    }

    #[test]
    fn default_quality_matches_sharp() {
        let noise = rgb_png(64, 64, |x, y| {
            [(x * 37) as u8, (y * 91) as u8, (x * y) as u8]
        });
        for (format, quality) in [(Format::Jpeg, 80), (Format::Webp, 80), (Format::Avif, 50)] {
            let default = Sharp::from_bytes(noise.clone())
                .format(format)
                .to_vec()
                .unwrap();
            let explicit = Sharp::from_bytes(noise.clone())
                .format(format)
                .quality(quality)
                .to_vec()
                .unwrap();
            assert_eq!(default, explicit, "{format:?}");
        }
    }

    #[test]
    fn rejects_out_of_range_quality() {
        for quality in [0, 101] {
            let result = Sharp::from_bytes(solid_png(8, 8))
                .jpeg()
                .quality(quality)
                .to_vec();
            assert!(invalid_argument(result).contains("between 1 and 100"));
        }
    }

    #[test]
    fn png_rejects_a_quality_setting() {
        let result = Sharp::from_bytes(solid_png(8, 8))
            .png()
            .quality(80)
            .to_vec();
        assert!(invalid_argument(result).contains("lossless"));
    }

    #[test]
    fn strips_metadata_by_default() {
        let output = Sharp::from_path(fixture("orientation-6.jpg"))
            .jpeg()
            .to_vec()
            .unwrap();
        assert_eq!(
            Sharp::from_bytes(output).metadata().unwrap().orientation,
            None
        );
    }

    /// AVIF stores orientation as a transform decoders apply, so a kept tag would
    /// show an upright image sideways and undo the caller's own rotation.
    #[test]
    fn avif_output_does_not_keep_the_input_orientation() {
        let source = || Sharp::from_path(fixture("orientation-6.jpg"));
        let read_back = |output: Vec<u8>| {
            let pixels = decode_png(
                &Sharp::from_bytes(output)
                    .auto_orient()
                    .png()
                    .to_vec()
                    .unwrap(),
            );
            (pixels.width, pixels.height)
        };
        assert_eq!(read_back(source().avif().to_vec().unwrap()), (40, 20));
        assert_eq!(
            read_back(source().rotate(Angle::D90).avif().to_vec().unwrap()),
            (20, 40)
        );
        assert_eq!(
            read_back(source().auto_orient().avif().to_vec().unwrap()),
            (20, 40)
        );
    }

    #[test]
    fn to_file_chooses_the_format_from_the_extension() {
        for (name, format) in [
            ("a.jpg", "jpeg"),
            ("a.JPEG", "jpeg"),
            ("a.png", "png"),
            ("a.webp", "webp"),
            ("a.avif", "heif"),
        ] {
            let path = temp_path(name);
            Sharp::from_bytes(solid_png(16, 16)).to_file(&path).unwrap();
            assert_eq!(
                Sharp::from_path(&path).metadata().unwrap().format,
                format,
                "{name}"
            );
        }
    }

    #[test]
    fn to_file_prefers_an_explicit_format_over_the_extension() {
        let path = temp_path("a.jpg");
        Sharp::from_bytes(solid_png(16, 16))
            .png()
            .to_file(&path)
            .unwrap();
        assert_eq!(Sharp::from_path(&path).metadata().unwrap().format, "png");
    }

    #[test]
    fn to_file_rejects_an_unknown_extension() {
        let result = Sharp::from_bytes(solid_png(8, 8)).to_file(temp_path("a.bmp"));
        assert!(
            matches!(result, Err(SharpError::InvalidArgument(_))),
            "{result:?}"
        );
    }

    #[test]
    fn to_file_can_overwrite_its_own_input() {
        let path = temp_path("same.png");
        std::fs::write(&path, solid_png(20, 20)).unwrap();
        Sharp::from_path(&path)
            .resize_width(10)
            .to_file(&path)
            .unwrap();
        assert_eq!(Sharp::from_path(&path).metadata().unwrap().width, 10);
    }

    #[test]
    fn to_file_leaves_no_temporary_files_behind() {
        let path = temp_path("clean.png");
        Sharp::from_bytes(solid_png(8, 8)).to_file(&path).unwrap();
        Sharp::from_bytes(solid_png(8, 8)).to_file(&path).unwrap();
        let names = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(names, 1);
    }

    #[cfg(unix)]
    #[test]
    fn to_file_keeps_an_existing_files_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp_path("perms.png");
        std::fs::write(&path, b"old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        Sharp::from_bytes(solid_png(8, 8)).to_file(&path).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    #[cfg(unix)]
    #[test]
    fn to_file_writes_through_a_symlink() {
        let target = temp_path("target.png");
        let link = temp_path("link.png");
        std::fs::write(&target, b"old").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        Sharp::from_bytes(solid_png(8, 8)).to_file(&link).unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(Sharp::from_path(&target).metadata().unwrap().width, 8);
    }

    #[cfg(unix)]
    #[test]
    fn to_file_can_replace_a_writable_file_in_a_read_only_directory() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp_path("kept.png");
        std::fs::write(&path, b"old").unwrap();
        let dir = path.parent().unwrap();
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let result = Sharp::from_bytes(solid_png(8, 8)).to_file(&path);
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        result.unwrap();
        assert_eq!(Sharp::from_path(&path).metadata().unwrap().width, 8);
    }

    #[test]
    fn the_channel_limit_can_be_changed() {
        let rgb = || Sharp::from_bytes(solid_png(8, 8)).png();
        assert!(matches!(
            rgb().limit_input_channels(2).to_vec(),
            Err(SharpError::TooManyChannels {
                channels: 3,
                limit: 2
            })
        ));
        assert!(rgb().limit_input_channels(3).to_vec().is_ok());
        assert!(rgb().limit_input_channels(0).to_vec().is_ok());
    }

    #[test]
    fn cmyk_with_alpha_is_within_the_default_channel_limit() {
        assert!(Sharp::from_path(fixture("cmyk.jpg")).png().to_vec().is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn to_file_never_exposes_a_private_files_contents_while_writing() {
        use std::os::unix::fs::PermissionsExt;
        let path = temp_path("private.png");
        std::fs::write(&path, b"old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let dir = path.parent().unwrap().to_path_buf();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let watcher = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut widest = 0;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                        if let Ok(metadata) = entry.metadata() {
                            widest |= metadata.permissions().mode() & 0o077;
                        }
                    }
                }
                widest
            })
        };
        for _ in 0..50 {
            Sharp::from_bytes(solid_png(256, 256))
                .to_file(&path)
                .unwrap();
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(
            watcher.join().unwrap(),
            0,
            "the file was readable by others while being written"
        );
    }

    #[test]
    fn to_file_reports_io_errors_with_the_path() {
        let path = temp_path("missing-dir").join("a.png");
        let error = Sharp::from_bytes(solid_png(8, 8))
            .to_file(&path)
            .unwrap_err();
        assert!(matches!(error, SharpError::Io { .. }), "{error:?}");
        assert!(error.to_string().contains("missing-dir"), "{error}");
    }
}

mod colour {
    use super::*;

    #[test]
    fn cmyk_is_converted_to_srgb() {
        let output = Sharp::from_path(fixture("cmyk.jpg"))
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&output);
        assert_eq!(pixels.channels, 3);
        // The saturated red and blue should stay recognisably red and blue.
        let (red, blue) = (pixels.at(5, 10), pixels.at(35, 10));
        assert!(red[0] > red[1] && red[0] > red[2], "{red:?}");
        assert!(blue[2] > blue[0] && blue[2] > blue[1], "{blue:?}");
    }

    #[test]
    fn embedded_profiles_are_converted_before_being_stripped() {
        // The fixture is sRGB red stored in Display P3, roughly (234, 51, 35).
        // Stripping the profile without converting would leave those values.
        let output = Sharp::from_path(fixture("display-p3.png"))
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&output);
        assert_close(pixels.at(5, 10), &RED, 3);
    }

    #[test]
    fn sixteen_bit_input_is_written_as_eight_bit_like_sharp() {
        let output = Sharp::from_path(fixture("rgb16.png"))
            .png()
            .to_vec()
            .unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(output))
            .read_info()
            .unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        assert_eq!(
            reader.next_frame(&mut data).unwrap().bit_depth,
            png::BitDepth::Eight
        );
    }

    #[test]
    fn greyscale_input_can_be_written_as_every_format() {
        for format in [Format::Jpeg, Format::Png, Format::Webp, Format::Avif] {
            let output = Sharp::from_path(fixture("grey.png"))
                .resize_width(16)
                .format(format)
                .to_vec();
            assert!(output.is_ok(), "{format:?}: {output:?}");
        }
    }

    #[test]
    fn alpha_is_flattened_for_jpeg() {
        let image = rgba_png(8, 8, |_, _| [255, 0, 0, 128]);
        let output = Sharp::from_bytes(image).jpeg().to_vec().unwrap();
        let metadata = Sharp::from_bytes(output).metadata().unwrap();
        assert_eq!((metadata.channels, metadata.has_alpha), (3, false));
    }
}

mod input {
    use super::*;

    #[test]
    fn metadata_describes_the_input() {
        let metadata = Sharp::from_path(fixture("orientation-6.jpg"))
            .metadata()
            .unwrap();
        assert_eq!(metadata.format, "jpeg");
        assert_eq!((metadata.width, metadata.height), (40, 20));
        assert_eq!(metadata.channels, 3);
        assert!(!metadata.has_alpha);
        assert_eq!(metadata.orientation, Some(6));
        assert_eq!(metadata.pages, 1);
    }

    #[test]
    fn metadata_detects_alpha_and_pages() {
        let alpha = Sharp::from_bytes(rgba_png(4, 4, |_, _| [0; 4]))
            .metadata()
            .unwrap();
        assert_eq!(
            (alpha.format.as_str(), alpha.channels, alpha.has_alpha),
            ("png", 4, true)
        );

        let animated = Sharp::from_path(fixture("animated.gif"))
            .metadata()
            .unwrap();
        assert_eq!((animated.format.as_str(), animated.pages), ("gif", 2));
    }

    #[test]
    fn reads_tiff_and_svg() {
        let tiff = Sharp::from_path(fixture("rgb.tiff"));
        assert_eq!(tiff.metadata().unwrap().format, "tiff");
        assert_eq!(dimensions(tiff), (40, 20));

        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="10"><rect width="30" height="10" fill="red"/></svg>"#;
        let svg = Sharp::from_bytes(svg.as_slice()).allow_svg();
        assert_eq!(svg.metadata().unwrap().format, "svg");
        let pixels = decode_png(&svg.png().to_vec().unwrap());
        assert_eq!((pixels.width, pixels.height), (30, 10));
        assert_close(&pixels.at(15, 5)[..3], &RED, 0);
    }

    #[test]
    fn svg_is_rejected_unless_allowed() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="10"/>"#;
        let source = || Sharp::from_bytes(svg.as_slice());
        for error in [
            source().metadata().unwrap_err(),
            source().png().to_vec().unwrap_err(),
        ] {
            assert!(
                matches!(&error, SharpError::UnsupportedInput { format } if format == "svg"),
                "{error:?}"
            );
            assert!(error.to_string().contains("allow_svg"), "{error}");
        }
        assert!(source().allow_svg().metadata().is_ok());
    }

    #[test]
    fn allow_svg_does_not_affect_other_formats() {
        assert!(
            Sharp::from_bytes(solid_png(8, 8))
                .allow_svg()
                .png()
                .to_vec()
                .is_ok()
        );
    }

    #[test]
    fn metadata_ignores_the_pipeline() {
        let metadata = Sharp::from_bytes(solid_png(10, 10))
            .resize_width(5)
            .metadata()
            .unwrap();
        assert_eq!(metadata.width, 10);
    }

    #[test]
    fn paths_and_bytes_produce_identical_output() {
        let path = fixture("orientation-6.jpg");
        let from_path = Sharp::from_path(&path).png().to_vec().unwrap();
        let from_bytes = Sharp::from_bytes(std::fs::read(&path).unwrap())
            .png()
            .to_vec()
            .unwrap();
        assert_eq!(from_path, from_bytes);
    }

    #[test]
    fn square_brackets_in_a_path_are_not_load_options() {
        let path = temp_path("photo[page=9].png");
        std::fs::write(&path, solid_png(8, 8)).unwrap();
        assert_eq!(Sharp::from_path(&path).metadata().unwrap().width, 8);
    }

    #[test]
    fn a_rewritten_file_is_not_served_from_a_cache() {
        let path = temp_path("changing.png");
        std::fs::write(&path, solid_png(8, 8)).unwrap();
        assert_eq!(dimensions(Sharp::from_path(&path)), (8, 8));
        std::fs::write(&path, solid_png(9, 9)).unwrap();
        assert_eq!(dimensions(Sharp::from_path(&path)), (9, 9));
    }

    #[test]
    fn a_missing_file_names_the_file() {
        let error = Sharp::from_path("/no/such/file.png").to_vec().unwrap_err();
        assert!(
            matches!(&error, SharpError::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound),
            "{error:?}"
        );
        assert!(error.to_string().contains("file.png"), "{error}");
    }

    #[test]
    fn a_path_containing_nul_is_rejected() {
        let result = Sharp::from_path("a\0b.png").to_vec();
        assert!(
            matches!(result, Err(SharpError::InvalidArgument(_))),
            "{result:?}"
        );
    }

    #[test]
    fn non_image_bytes_are_an_error_not_a_crash() {
        let error = Sharp::from_bytes(b"this is not an image".to_vec())
            .png()
            .to_vec()
            .unwrap_err();
        assert!(
            matches!(
                error,
                SharpError::Vips {
                    operation: "load",
                    ..
                }
            ),
            "{error:?}"
        );
        assert!(!error.to_string().is_empty());
    }

    #[test]
    fn empty_bytes_are_rejected() {
        assert!(invalid_argument(Sharp::from_bytes(Vec::new()).png().to_vec()).contains("empty"));
    }

    #[test]
    fn accepts_borrowed_bytes() {
        let bytes = solid_png(8, 8);
        assert_eq!(
            Sharp::from_bytes(bytes.as_slice())
                .metadata()
                .unwrap()
                .width,
            8
        );
    }

    #[test]
    fn a_pipeline_can_be_cloned_for_several_outputs() {
        let base = Sharp::from_bytes(solid_png(100, 100));
        assert_eq!(dimensions(base.clone().resize_width(10)), (10, 10));
        assert_eq!(dimensions(base.resize_width(20)), (20, 20));
    }

    #[test]
    fn debug_output_does_not_dump_the_input_bytes() {
        let debug = format!("{:?}", Sharp::from_bytes(vec![7; 1000]));
        assert!(debug.contains("Bytes(1000 bytes)"), "{debug}");
    }
}

mod damaged_input {
    use super::*;

    fn truncated_jpeg() -> Vec<u8> {
        let noise = rgb_png(256, 256, |x, y| {
            [(x * 37) as u8, (y * 91) as u8, (x * y) as u8]
        });
        let mut jpeg = Sharp::from_bytes(noise).jpeg().to_vec().unwrap();
        jpeg.truncate(jpeg.len() / 2);
        jpeg
    }

    #[test]
    fn a_truncated_image_is_an_error_by_default() {
        let result = Sharp::from_bytes(truncated_jpeg()).png().to_vec();
        assert!(matches!(result, Err(SharpError::Vips { .. })), "{result:?}");
    }

    #[test]
    fn fail_on_none_salvages_a_truncated_image() {
        let output = Sharp::from_bytes(truncated_jpeg())
            .fail_on(FailOn::None)
            .png()
            .to_vec()
            .unwrap();
        assert_eq!(decode_png(&output).width, 256);
    }

    #[test]
    fn every_fail_on_level_accepts_an_intact_image() {
        for level in [
            FailOn::None,
            FailOn::Truncated,
            FailOn::Error,
            FailOn::Warning,
        ] {
            assert!(
                Sharp::from_bytes(solid_png(8, 8))
                    .fail_on(level)
                    .png()
                    .to_vec()
                    .is_ok(),
                "{level:?}"
            );
        }
    }

    #[test]
    fn shrink_on_load_keeps_the_fail_on_level() {
        let result = Sharp::from_bytes(truncated_jpeg())
            .resize_width(16)
            .png()
            .to_vec();
        assert!(matches!(result, Err(SharpError::Vips { .. })), "{result:?}");
        let output = Sharp::from_bytes(truncated_jpeg())
            .fail_on(FailOn::None)
            .resize_width(16)
            .png()
            .to_vec();
        assert!(output.is_ok(), "{output:?}");
    }

    #[test]
    fn metadata_still_reads_a_damaged_file_header() {
        assert_eq!(
            Sharp::from_bytes(truncated_jpeg())
                .metadata()
                .unwrap()
                .width,
            256
        );
    }
}

mod memory {
    use super::*;

    #[test]
    fn rejects_inputs_over_the_pixel_limit() {
        let result = Sharp::from_bytes(solid_png(8, 8))
            .limit_input_pixels(63)
            .png()
            .to_vec();
        assert!(
            matches!(
                result,
                Err(SharpError::InputTooLarge {
                    pixels: 64,
                    limit: 63
                })
            ),
            "{result:?}"
        );
    }

    #[test]
    fn accepts_inputs_exactly_at_the_pixel_limit() {
        assert!(
            Sharp::from_bytes(solid_png(8, 8))
                .limit_input_pixels(64)
                .png()
                .to_vec()
                .is_ok()
        );
    }

    #[test]
    fn zero_removes_the_pixel_limit() {
        let result = Sharp::from_bytes(png_bomb(20_000, 20_000))
            .limit_input_pixels(0)
            .png()
            .to_vec();
        // Past the limit check, this fails because the file really has no pixels.
        assert!(matches!(result, Err(SharpError::Vips { .. })), "{result:?}");
    }

    #[test]
    fn a_decompression_bomb_is_rejected_from_its_header_by_default() {
        let bomb = png_bomb(20_000, 20_000);
        assert_eq!(
            Sharp::from_bytes(bomb.clone()).metadata().unwrap().width,
            20_000
        );
        let result = Sharp::from_bytes(bomb).png().to_vec();
        assert!(
            matches!(
                result,
                Err(SharpError::InputTooLarge {
                    pixels: 400_000_000,
                    ..
                })
            ),
            "{result:?}"
        );
    }

    #[test]
    fn the_default_limit_matches_sharp() {
        let at_limit = Sharp::from_bytes(png_bomb(16_383, 16_383)).png().to_vec();
        assert!(
            !matches!(at_limit, Err(SharpError::InputTooLarge { .. })),
            "{at_limit:?}"
        );
        let over = Sharp::from_bytes(png_bomb(16_383, 16_384)).png().to_vec();
        assert!(
            matches!(over, Err(SharpError::InputTooLarge { .. })),
            "{over:?}"
        );
    }

    /// Sequential decoding fails on out-of-order reads, so these orderings are
    /// the ones that would break if random access weren't arranged in time.
    #[test]
    fn operations_needing_random_access_work_after_sequential_decoding() {
        let jpeg = || {
            Sharp::from_bytes(rgb_png(64, 64, |x, y| [x as u8, y as u8, 0]))
                .jpeg()
                .to_vec()
                .unwrap()
        };
        let source = || Sharp::from_bytes(jpeg());
        assert_eq!(dimensions(source().rotate(Angle::D90).flip()), (64, 64));
        assert_eq!(dimensions(source().flip().resize_width(8)), (8, 8));
        assert_eq!(
            dimensions(source().resize_width(16).rotate(Angle::D270).flop()),
            (16, 16)
        );
        assert_eq!(
            dimensions(source().extract(32, 32, 32, 32).rotate(Angle::D180)),
            (32, 32)
        );
        assert_eq!(
            dimensions(source().extract(0, 40, 32, 24).resize_width(8).flip()),
            (8, 6)
        );
        assert_eq!(dimensions(source().flop().extract(0, 40, 32, 24)), (32, 24));
    }

    /// libvips only reports an out of order read once an image is taller than its
    /// sequential read buffer, so a small image can't catch this going wrong.
    #[test]
    fn large_images_can_be_turned_and_flipped_after_sequential_decoding() {
        let png = rgb_png(16, 1500, |x, y| [x as u8, (y / 8) as u8, 0]);
        let jpeg = Sharp::from_bytes(png.clone()).jpeg().to_vec().unwrap();
        for source in [png, jpeg] {
            let image = || Sharp::from_bytes(source.clone());
            assert_eq!(dimensions(image().rotate(Angle::D90)), (1500, 16));
            assert_eq!(dimensions(image().rotate(Angle::D180)), (16, 1500));
            assert_eq!(dimensions(image().rotate(Angle::D270)), (1500, 16));
            assert_eq!(dimensions(image().flip()), (16, 1500));
            assert_eq!(dimensions(image().flop().flip()), (16, 1500));
            assert_eq!(
                dimensions(image().extract(0, 1000, 16, 400).flip()),
                (16, 400)
            );
            assert_eq!(
                dimensions(image().resize_height(1200).rotate(Angle::D90)),
                (1200, 13)
            );
        }
    }

    #[test]
    fn shrink_on_load_accounts_for_rotation_from_exif() {
        // 40x20 stored and 20x40 once upright. Node's sharp gives (2, 5) here too:
        // the JPEG decoder rounds up, which matters at this extreme a shrink.
        let image = Sharp::from_path(fixture("orientation-6.jpg"))
            .auto_orient()
            .resize_width(2);
        assert_eq!(dimensions(image), (2, 5));
    }

    #[test]
    fn shrink_on_load_keeps_exact_output_dimensions() {
        let jpeg = Sharp::from_bytes(solid_png(1000, 700))
            .jpeg()
            .to_vec()
            .unwrap();
        let webp = Sharp::from_bytes(solid_png(1000, 700))
            .webp()
            .to_vec()
            .unwrap();
        for source in [jpeg, webp] {
            let image = || Sharp::from_bytes(source.clone());
            assert_eq!(dimensions(image().resize_width(100)), (100, 70));
            assert_eq!(dimensions(image().resize_width(333)), (333, 233));
            assert_eq!(dimensions(image().resize(50, 50)), (50, 50));
            assert_eq!(dimensions(image().resize(50, 50).fit(Fit::Fill)), (50, 50));
            assert_eq!(
                dimensions(image().resize(50, 50).fit(Fit::Contain)),
                (50, 50)
            );
        }
    }

    #[test]
    fn svg_renders_crisply_at_the_requested_size() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="red"/></svg>"#;
        let output = Sharp::from_bytes(svg.as_slice())
            .allow_svg()
            .resize_width(200)
            .png()
            .to_vec()
            .unwrap();
        assert_eq!(decode_png(&output).width, 200);
    }

    #[test]
    fn svg_cannot_be_scaled_without_bound() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"#;
        let result = Sharp::from_bytes(svg.as_slice())
            .allow_svg()
            .resize_width(100_000)
            .png()
            .to_vec();
        assert!(
            matches!(result, Err(SharpError::InvalidArgument(_))),
            "{result:?}"
        );
    }
}

#[cfg(feature = "tokio")]
mod asynchronous {
    use super::*;

    #[tokio::test]
    async fn to_vec_async_matches_to_vec() {
        let bytes = solid_png(32, 32);
        let expected = Sharp::from_bytes(bytes.clone())
            .resize_width(8)
            .png()
            .to_vec()
            .unwrap();
        let actual = Sharp::from_bytes(bytes)
            .resize_width(8)
            .png()
            .to_vec_async()
            .await
            .unwrap();
        assert_eq!(expected, actual);
    }

    #[tokio::test]
    async fn to_file_async_and_metadata_async() {
        let path = temp_path("async.webp");
        Sharp::from_bytes(solid_png(32, 32))
            .to_file_async(&path)
            .await
            .unwrap();
        let metadata = Sharp::from_path(&path).metadata_async().await.unwrap();
        assert_eq!((metadata.format.as_str(), metadata.width), ("webp", 32));
    }

    #[tokio::test]
    async fn async_errors_are_returned_not_panics() {
        let result = Sharp::from_bytes(b"nope".to_vec())
            .png()
            .to_vec_async()
            .await;
        assert!(matches!(result, Err(SharpError::Vips { .. })), "{result:?}");
    }

    #[tokio::test]
    async fn pipelines_run_concurrently() {
        let tasks: Vec<_> = (1..=32u32)
            .map(|width| {
                let image = Sharp::from_bytes(solid_png(64, 64))
                    .resize_width(width)
                    .png();
                tokio::spawn(async move { (width, image.to_vec_async().await.unwrap()) })
            })
            .collect();
        for task in tasks {
            let (width, output) = task.await.unwrap();
            assert_eq!(decode_png(&output).width, width);
        }
    }

    fn assert_send<T: Send + 'static>(_: &T) {}

    #[test]
    fn pipelines_and_futures_can_cross_threads() {
        let sharp = Sharp::from_bytes(vec![0]);
        assert_send(&sharp);
        assert_send(&sharp.to_vec_async());
    }
}

mod transforms {
    use super::*;

    #[test]
    fn grayscale_produces_single_channel_output() {
        let out = Sharp::from_bytes(rgb_png(16, 16, |_, _| RED))
            .grayscale()
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&out);
        assert_eq!(pixels.channels, 1);
        assert_eq!((pixels.width, pixels.height), (16, 16));
        let luma = pixels.at(8, 8)[0];
        assert!(
            luma > 0 && luma < 255,
            "expected mid-grey for pure red, got {luma}"
        );
    }

    #[test]
    fn grayscale_preserves_alpha() {
        let out = Sharp::from_bytes(rgba_png(8, 8, |_, _| [255, 0, 0, 128]))
            .grayscale()
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&out);
        assert_eq!(pixels.channels, 2);
        assert_eq!(pixels.at(4, 4)[1], 128);
    }

    #[test]
    fn blur_softens_sharp_edge() {
        let out = halves().blur(2.0).png().to_vec().unwrap();
        let pixels = decode_png(&out);
        let seam = pixels.at(20, 10);
        // On the unblurred image x=20 is pure blue [0, 0, 255]; blur mixes red into it.
        assert!(seam[0] > 20, "expected red bleed at seam, got {seam:?}");
        assert!(
            seam[2] < 235,
            "expected softened blue at seam, got {seam:?}"
        );
    }

    #[test]
    fn blur_rejects_invalid_sigma() {
        for bad in [0.0, 0.29, 1001.0, f64::NAN, f64::INFINITY] {
            invalid_argument(Sharp::from_bytes(solid_png(8, 8)).blur(bad).png().to_vec());
        }
    }

    #[test]
    fn sharpen_runs_and_preserves_dimensions() {
        let out = halves().sharpen(1.5).png().to_vec().unwrap();
        let pixels = decode_png(&out);
        assert_eq!((pixels.width, pixels.height), (40, 20));
    }

    #[test]
    fn sharpen_rejects_invalid_sigma() {
        for bad in [0.0, -1.0, 1001.0, f64::NAN, f64::INFINITY] {
            invalid_argument(
                Sharp::from_bytes(solid_png(8, 8))
                    .sharpen(bad)
                    .png()
                    .to_vec(),
            );
        }
    }

    #[test]
    fn negate_inverts_rgb_and_preserves_alpha() {
        let rgb_out = Sharp::from_bytes(rgb_png(8, 8, |_, _| [255, 0, 100]))
            .negate()
            .png()
            .to_vec()
            .unwrap();
        assert_eq!(decode_png(&rgb_out).at(4, 4), &[0, 255, 155]);

        let rgba_out = Sharp::from_bytes(rgba_png(8, 8, |_, _| [255, 0, 100, 128]))
            .negate()
            .png()
            .to_vec()
            .unwrap();
        assert_eq!(decode_png(&rgba_out).at(4, 4), &[0, 255, 155, 128]);
    }

    #[test]
    fn rotate_angle_arbitrary_and_right_angles() {
        let out = Sharp::from_bytes(rgb_png(20, 10, |_, _| RED))
            .background(Color::rgb(0, 255, 0))
            .rotate_angle(45.0)
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&out);
        assert!(pixels.width > 20 && pixels.height > 10);
        // Corner pixel should be the green fill background.
        assert_eq!(pixels.at(0, 0), &[0, 255, 0]);

        let right = Sharp::from_bytes(rgb_png(20, 10, |_, _| RED))
            .rotate_angle(90.0)
            .png()
            .to_vec()
            .unwrap();
        let right_px = decode_png(&right);
        assert_eq!((right_px.width, right_px.height), (10, 20));

        let noop = Sharp::from_bytes(rgb_png(20, 10, |_, _| RED))
            .rotate_angle(360.0)
            .png()
            .to_vec()
            .unwrap();
        let noop_px = decode_png(&noop);
        assert_eq!((noop_px.width, noop_px.height), (20, 10));

        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            invalid_argument(
                Sharp::from_bytes(solid_png(8, 8))
                    .rotate_angle(bad)
                    .png()
                    .to_vec(),
            );
        }
    }

    #[test]
    fn trim_crops_solid_border() {
        let bordered = rgb_png(24, 24, |x, y| {
            if (6..18).contains(&x) && (6..18).contains(&y) {
                RED
            } else {
                [255, 255, 255]
            }
        });
        let out = Sharp::from_bytes(bordered)
            .trim(10.0)
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&out);
        assert_eq!((pixels.width, pixels.height), (12, 12));
        assert_eq!(pixels.at(0, 0), &RED);

        // Solid image is left unchanged rather than failing.
        let solid = Sharp::from_bytes(solid_png(12, 12))
            .trim(10.0)
            .png()
            .to_vec()
            .unwrap();
        let solid_px = decode_png(&solid);
        assert_eq!((solid_px.width, solid_px.height), (12, 12));

        invalid_argument(Sharp::from_bytes(solid_png(8, 8)).trim(-1.0).png().to_vec());
    }

    #[test]
    fn extend_pads_edges_with_background() {
        let out = Sharp::from_bytes(rgb_png(10, 10, |_, _| RED))
            .background(Color::rgb(0, 0, 255))
            .extend(2, 4, 6, 8)
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&out);
        assert_eq!((pixels.width, pixels.height), (22, 18));
        assert_eq!(pixels.at(0, 0), &BLUE);
        assert_eq!(pixels.at(8, 2), &RED);
        assert_eq!(pixels.at(21, 17), &BLUE);
    }

    #[test]
    fn flatten_removes_alpha_onto_background() {
        let semi = rgba_png(8, 8, |_, _| [255, 0, 0, 128]);
        let out = Sharp::from_bytes(semi)
            .flatten(Color::rgb(0, 0, 255))
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&out);
        assert_eq!(pixels.channels, 3);
        let px = pixels.at(4, 4);
        assert!(
            (110..=145).contains(&px[0]),
            "expected ~128 red, got {px:?}"
        );
        assert!(px[1] < 10, "expected ~0 green, got {px:?}");
        assert!(
            (110..=145).contains(&px[2]),
            "expected ~128 blue, got {px:?}"
        );
    }

    #[test]
    fn modulate_adjusts_brightness_saturation_and_hue() {
        let bright = Sharp::from_bytes(rgb_png(8, 8, |_, _| [100, 100, 100]))
            .modulate(1.5, 1.0, 0.0)
            .png()
            .to_vec()
            .unwrap();
        assert!(decode_png(&bright).at(4, 4)[0] > 140);

        let desat = Sharp::from_bytes(rgb_png(8, 8, |_, _| RED))
            .modulate(1.0, 0.0, 0.0)
            .png()
            .to_vec()
            .unwrap();
        let desat_pixels = decode_png(&desat);
        let px = desat_pixels.at(4, 4);
        assert!(
            px[0].abs_diff(px[1]) <= 2 && px[1].abs_diff(px[2]) <= 2,
            "expected desaturated grey, got {px:?}"
        );

        let with_alpha = Sharp::from_bytes(rgba_png(8, 8, |_, _| [200, 50, 50, 99]))
            .modulate(1.0, 1.0, 120.0)
            .png()
            .to_vec()
            .unwrap();
        assert_eq!(decode_png(&with_alpha).at(4, 4)[3], 99);

        invalid_argument(
            Sharp::from_bytes(solid_png(8, 8))
                .modulate(0.0, 1.0, 0.0)
                .png()
                .to_vec(),
        );
        invalid_argument(
            Sharp::from_bytes(solid_png(8, 8))
                .modulate(1.0, -0.5, 0.0)
                .png()
                .to_vec(),
        );
    }

    #[test]
    fn animated_preserves_frames_for_webp_and_gif() {
        let src_meta = Sharp::from_path(fixture("animated.gif"))
            .metadata()
            .unwrap();
        assert!(src_meta.pages > 1, "fixture should be multi-frame");

        // Default (non-animated) writes only the first frame.
        let single = Sharp::from_path(fixture("animated.gif"))
            .webp()
            .to_vec()
            .unwrap();
        assert_eq!(Sharp::from_bytes(single).metadata().unwrap().pages, 1);

        // With `animated()`, WebP preserves all frames and resizes per-frame cleanly.
        let anim_webp = Sharp::from_path(fixture("animated.gif"))
            .animated()
            .resize_width(16)
            .webp()
            .to_vec()
            .unwrap();
        let webp_meta = Sharp::from_bytes(anim_webp).metadata().unwrap();
        assert_eq!(webp_meta.format, "webp");
        assert_eq!(webp_meta.width, 16);
        assert_eq!(webp_meta.pages, src_meta.pages);

        // Explicit GIF output preserves all frames too.
        let anim_gif = Sharp::from_path(fixture("animated.gif"))
            .animated()
            .gif()
            .to_vec()
            .unwrap();
        let gif_meta = Sharp::from_bytes(anim_gif).metadata().unwrap();
        assert_eq!(gif_meta.format, "gif");
        assert_eq!(gif_meta.pages, src_meta.pages);
    }
}

mod metadata_keep {
    use super::*;

    fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn with_exif_writes_tags_to_jpeg() {
        let out = Sharp::from_bytes(solid_png(16, 16))
            .with_exif("exif-ifd0-Copyright", "Copyright 2026 SharpRS")
            .with_exif("ifd0-Artist", "Test Author")
            .jpeg()
            .to_vec()
            .unwrap();
        assert!(contains_bytes(&out, b"Copyright 2026 SharpRS"));
        assert!(contains_bytes(&out, b"Test Author"));

        // Re-encoding without keep_metadata strips those tags again.
        let stripped = Sharp::from_bytes(out.clone()).jpeg().to_vec().unwrap();
        assert!(!contains_bytes(&stripped, b"Copyright 2026 SharpRS"));

        // Re-encoding with keep_metadata preserves them.
        let kept = Sharp::from_bytes(out)
            .keep_metadata()
            .jpeg()
            .to_vec()
            .unwrap();
        assert!(contains_bytes(&kept, b"Copyright 2026 SharpRS"));
        assert!(contains_bytes(&kept, b"Test Author"));
    }

    #[test]
    fn with_exif_rejects_invalid_tag_and_nul_bytes() {
        invalid_argument(
            Sharp::from_bytes(solid_png(8, 8))
                .with_exif("Copyright", "nope")
                .jpeg()
                .to_vec(),
        );
        invalid_argument(
            Sharp::from_bytes(solid_png(8, 8))
                .with_exif("exif-ifd0-Copyright", "bad\0value")
                .jpeg()
                .to_vec(),
        );
    }

    #[test]
    fn keep_metadata_preserves_or_clears_orientation() {
        let oriented = fixture("orientation-6.jpg");
        let kept = Sharp::from_path(&oriented)
            .keep_metadata()
            .jpeg()
            .to_vec()
            .unwrap();
        assert_eq!(
            Sharp::from_bytes(kept).metadata().unwrap().orientation,
            Some(6)
        );

        let auto_kept = Sharp::from_path(&oriented)
            .auto_orient()
            .keep_metadata()
            .jpeg()
            .to_vec()
            .unwrap();
        assert_ne!(
            Sharp::from_bytes(auto_kept).metadata().unwrap().orientation,
            Some(6)
        );
    }
}

mod composite {
    use super::*;

    #[test]
    fn centers_overlay_by_default() {
        let base = rgb_png(20, 20, |_, _| RED);
        let overlay = Overlay::from_bytes(rgb_png(4, 4, |_, _| BLUE));
        let out = Sharp::from_bytes(base)
            .composite(overlay)
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&out);
        assert_eq!(pixels.at(0, 0)[..3], RED);
        assert_eq!(pixels.at(10, 10)[..3], BLUE);
    }

    #[test]
    fn gravity_southeast_places_overlay_in_bottom_right() {
        let base = rgb_png(20, 20, |_, _| RED);
        let overlay = Overlay::from_bytes(rgb_png(4, 4, |_, _| BLUE)).gravity(Gravity::Southeast);
        let out = Sharp::from_bytes(base)
            .composite(overlay)
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&out);
        assert_eq!(pixels.at(0, 0)[..3], RED);
        assert_eq!(pixels.at(18, 18)[..3], BLUE);
    }

    #[test]
    fn explicit_position_places_overlay_at_coordinates() {
        let base = rgb_png(20, 20, |_, _| RED);
        let overlay = Overlay::from_bytes(rgb_png(4, 4, |_, _| BLUE)).position(2, 3);
        let out = Sharp::from_bytes(base)
            .composite(overlay)
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&out);
        assert_eq!(pixels.at(1, 3)[..3], RED);
        assert_eq!(pixels.at(2, 3)[..3], BLUE);
        assert_eq!(pixels.at(5, 6)[..3], BLUE);
        assert_eq!(pixels.at(6, 6)[..3], RED);
    }

    #[test]
    fn opacity_blends_overlay_over_base() {
        let base = rgb_png(16, 16, |_, _| RED);
        let overlay = Overlay::from_bytes(rgb_png(16, 16, |_, _| BLUE)).opacity(0.5);
        let out = Sharp::from_bytes(base)
            .composite(overlay)
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&out);
        let px = pixels.at(8, 8);
        assert!(
            (110..=145).contains(&px[0]),
            "expected ~128 red, got {px:?}"
        );
        assert!(px[1] < 10, "expected ~0 green, got {px:?}");
        assert!(
            (110..=145).contains(&px[2]),
            "expected ~128 blue, got {px:?}"
        );
    }

    #[test]
    fn blend_mode_multiply_combines_channels() {
        let base = rgb_png(16, 16, |_, _| RED);
        let overlay = Overlay::from_bytes(rgb_png(16, 16, |_, _| BLUE)).blend(BlendMode::Multiply);
        let out = Sharp::from_bytes(base)
            .composite(overlay)
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&out);
        assert_eq!(pixels.at(8, 8)[..3], [0, 0, 0]);
    }

    #[test]
    fn rejects_invalid_opacity() {
        for bad in [-0.1_f32, 1.1, f32::NAN, f32::INFINITY] {
            let overlay = Overlay::from_bytes(solid_png(4, 4)).opacity(bad);
            invalid_argument(
                Sharp::from_bytes(solid_png(16, 16))
                    .composite(overlay)
                    .png()
                    .to_vec(),
            );
        }
    }

    #[test]
    fn enforces_input_limits_on_overlay() {
        let bomb = Overlay::from_bytes(png_bomb(20_000, 20_000));
        let err = Sharp::from_bytes(solid_png(16, 16))
            .composite(bomb)
            .png()
            .to_vec();
        assert!(
            matches!(err, Err(SharpError::InputTooLarge { .. })),
            "{err:?}"
        );
    }

    #[test]
    fn rejects_svg_overlay_without_allow_svg() {
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'><rect width='4' height='4' fill='blue'/></svg>";
        let overlay = Overlay::from_bytes(svg.to_vec());
        let err = Sharp::from_bytes(solid_png(16, 16))
            .composite(overlay)
            .png()
            .to_vec();
        assert!(
            matches!(err, Err(SharpError::UnsupportedInput { ref format }) if format == "svg"),
            "{err:?}"
        );
    }
}

mod timeout {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn rejects_zero_timeout() {
        let message = invalid_argument(
            Sharp::from_bytes(solid_png(8, 8))
                .timeout(Duration::ZERO)
                .png()
                .to_vec(),
        );
        assert!(message.contains("timeout"), "{message}");
    }

    #[test]
    fn extreme_duration_max_timeout_does_not_panic() {
        let bytes = Sharp::from_bytes(solid_png(16, 16))
            .resize(8, 8)
            .timeout(Duration::MAX)
            .png()
            .to_vec()
            .unwrap();
        assert!(bytes.starts_with(b"\x89PNG"));
    }

    #[test]
    fn generous_timeout_succeeds_for_to_vec_and_to_file() {
        let bytes = Sharp::from_bytes(solid_png(32, 32))
            .resize(16, 16)
            .timeout(Duration::from_secs(10))
            .png()
            .to_vec()
            .unwrap();
        let pixels = decode_png(&bytes);
        assert_eq!((pixels.width, pixels.height), (16, 16));

        let path = temp_path("timeout-ok.png");
        Sharp::from_bytes(solid_png(32, 32))
            .resize(12, 12)
            .timeout(Duration::from_secs(10))
            .to_file(&path)
            .unwrap();
        let meta = Sharp::from_path(&path).metadata().unwrap();
        assert_eq!((meta.width, meta.height), (12, 12));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn short_timeout_aborts_slow_pipeline() {
        // Large upscale + heavy Gaussian blur takes multiple seconds to evaluate
        // across tiles, so libvips' kill flag aborts it promptly.
        let start = Instant::now();
        let err = Sharp::from_bytes(solid_png(64, 64))
            .resize(4000, 4000)
            .blur(40.0)
            .timeout(Duration::from_millis(20))
            .png()
            .to_vec();
        let elapsed = start.elapsed();
        assert!(
            matches!(err, Err(SharpError::TimedOut)),
            "expected TimedOut, got {err:?} after {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "timed-out pipeline took too long to abort: {elapsed:?}"
        );
    }

    #[cfg(feature = "tokio")]
    #[tokio::test]
    async fn async_generous_timeout_succeeds() {
        let bytes = Sharp::from_bytes(solid_png(32, 32))
            .resize(16, 16)
            .timeout(Duration::from_secs(10))
            .webp()
            .to_vec_async()
            .await
            .unwrap();
        assert_eq!(&bytes[8..12], b"WEBP");
    }

    #[cfg(feature = "tokio")]
    #[tokio::test]
    async fn async_short_timeout_returns_timed_out() {
        let err = Sharp::from_bytes(solid_png(64, 64))
            .resize(4000, 4000)
            .blur(40.0)
            .timeout(Duration::from_millis(20))
            .png()
            .to_vec_async()
            .await;
        assert!(
            matches!(err, Err(SharpError::TimedOut)),
            "expected TimedOut, got {err:?}"
        );
    }
}

mod streaming {
    use super::*;
    use std::io::{self, Cursor, Read, Write};

    /// Reader that yields at most `chunk` bytes per call and optionally fails
    /// with an I/O error after `fail_after` bytes.
    struct ChunkedReader {
        data: Vec<u8>,
        pos: usize,
        chunk: usize,
        fail_after: Option<usize>,
    }

    impl ChunkedReader {
        fn new(data: Vec<u8>, chunk: usize) -> Self {
            Self {
                data,
                pos: 0,
                chunk,
                fail_after: None,
            }
        }

        fn failing_after(data: Vec<u8>, fail_after: usize) -> Self {
            Self {
                data,
                pos: 0,
                chunk: 64,
                fail_after: Some(fail_after),
            }
        }
    }

    impl Read for ChunkedReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if let Some(limit) = self.fail_after
                && self.pos >= limit
            {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "simulated mid-stream read error",
                ));
            }
            let remaining = &self.data[self.pos..];
            if remaining.is_empty() {
                return Ok(0);
            }
            let max = match self.fail_after {
                Some(limit) => (limit - self.pos).min(self.chunk),
                None => self.chunk,
            };
            let n = remaining.len().min(buf.len()).min(max.max(1));
            buf[..n].copy_from_slice(&remaining[..n]);
            self.pos += n;
            Ok(n)
        }
    }

    /// Writer that fails after `fail_after` bytes written (or on flush if `fail_on_flush`).
    struct FailingWriter {
        written: usize,
        fail_after: Option<usize>,
        fail_on_flush: bool,
    }

    impl Write for FailingWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if let Some(limit) = self.fail_after {
                if self.written >= limit {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "simulated write error",
                    ));
                }
                let allow = (limit - self.written).min(buf.len());
                self.written += allow;
                if allow < buf.len() {
                    return Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "simulated write error",
                    ));
                }
                return Ok(allow);
            }
            self.written += buf.len();
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            if self.fail_on_flush {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "simulated flush error",
                ));
            }
            Ok(())
        }
    }

    #[test]
    fn from_reader_decodes_jpeg_png_and_webp() {
        let png = rgb_png(24, 16, |x, y| [(x * 10) as u8, (y * 15) as u8, 42]);
        let jpeg = Sharp::from_bytes(png.clone()).jpeg().to_vec().unwrap();
        let webp = Sharp::from_bytes(png.clone()).webp().to_vec().unwrap();

        for (label, data, expected_format) in [
            ("png", png, "png"),
            ("jpeg", jpeg, "jpeg"),
            ("webp", webp, "webp"),
        ] {
            let meta = Sharp::from_reader(ChunkedReader::new(data.clone(), 128))
                .metadata()
                .unwrap_or_else(|e| panic!("{label} metadata failed: {e}"));
            assert_eq!(meta.format, expected_format, "{label}");
            assert_eq!((meta.width, meta.height), (24, 16), "{label}");

            let out = Sharp::from_reader(ChunkedReader::new(data, 128))
                .resize(12, 8)
                .png()
                .to_vec()
                .unwrap_or_else(|e| panic!("{label} resize failed: {e}"));
            let decoded = decode_png(&out);
            assert_eq!((decoded.width, decoded.height), (12, 8), "{label}");
        }
    }

    #[test]
    fn from_reader_rejects_svg_without_allow_svg() {
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg' width='16' height='16'><rect width='16' height='16' fill='red'/></svg>".to_vec();
        let err = Sharp::from_reader(Cursor::new(svg.clone())).png().to_vec();
        assert!(
            matches!(err, Err(SharpError::UnsupportedInput { ref format }) if format == "svg"),
            "{err:?}"
        );

        let allowed = Sharp::from_reader(Cursor::new(svg))
            .allow_svg()
            .png()
            .to_vec()
            .unwrap();
        let decoded = decode_png(&allowed);
        assert_eq!((decoded.width, decoded.height), (16, 16));
    }

    #[test]
    fn from_reader_enforces_input_pixel_limit() {
        let bomb = png_bomb(20_000, 20_000);
        let err = Sharp::from_reader(Cursor::new(bomb)).png().to_vec();
        assert!(
            matches!(err, Err(SharpError::InputTooLarge { .. })),
            "{err:?}"
        );
    }

    #[test]
    fn from_reader_propagates_io_error_mid_stream() {
        let png = rgb_png(64, 64, |x, y| {
            [(x * 3) as u8, (y * 3) as u8, ((x + y) % 255) as u8]
        });
        let fail_at = png.len() / 2;
        let err = Sharp::from_reader(ChunkedReader::failing_after(png, fail_at))
            .png()
            .to_vec();
        match err {
            Err(SharpError::StreamIo(io_err)) => {
                assert_eq!(io_err.kind(), io::ErrorKind::BrokenPipe);
            }
            other => panic!("expected StreamIo(BrokenPipe), got {other:?}"),
        }
    }

    #[test]
    fn from_reader_cannot_be_executed_twice() {
        let png = solid_png(8, 8);
        let pipeline = Sharp::from_reader(Cursor::new(png)).png();
        let first = pipeline.clone().to_vec();
        assert!(first.is_ok());
        invalid_argument(pipeline.to_vec());
    }

    #[test]
    fn reader_drops_cleanly_when_unused_cloned_or_panicking() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct DropTrackedReader {
            drops: Arc<AtomicUsize>,
            panic_on_read: bool,
        }
        impl Read for DropTrackedReader {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                if self.panic_on_read {
                    panic!("reader panic");
                }
                Ok(0)
            }
        }
        impl Drop for DropTrackedReader {
            fn drop(&mut self) {
                self.drops.fetch_add(1, Ordering::SeqCst);
            }
        }

        // Unused (dropped without running), including clones.
        let drops = Arc::new(AtomicUsize::new(0));
        let pipeline = Sharp::from_reader(DropTrackedReader {
            drops: Arc::clone(&drops),
            panic_on_read: false,
        });
        let clone = pipeline.clone();
        drop(pipeline);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        drop(clone);
        assert_eq!(drops.load(Ordering::SeqCst), 1);

        // Panicking reader converts to StreamIo and still drops once.
        let panic_drops = Arc::new(AtomicUsize::new(0));
        let res = Sharp::from_reader(DropTrackedReader {
            drops: Arc::clone(&panic_drops),
            panic_on_read: true,
        })
        .png()
        .to_vec();
        assert!(matches!(res, Err(SharpError::StreamIo(_))), "{res:?}");
        assert_eq!(panic_drops.load(Ordering::SeqCst), 1);

        // Panicking writer converts to StreamIo cleanly.
        struct PanickingWriter;
        impl Write for PanickingWriter {
            fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                panic!("writer panic");
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let wres = Sharp::from_bytes(solid_png(8, 8))
            .png()
            .to_writer(PanickingWriter);
        assert!(matches!(wres, Err(SharpError::StreamIo(_))), "{wres:?}");
    }

    #[test]
    fn to_writer_matches_to_vec_for_all_formats() {
        let png = rgb_png(20, 16, |x, y| [(x * 12) as u8, (y * 15) as u8, 100]);

        for format in [Format::Jpeg, Format::Png, Format::Webp, Format::Avif] {
            let expected = Sharp::from_bytes(png.clone())
                .format(format)
                .to_vec()
                .unwrap();
            let mut streamed = Vec::new();
            Sharp::from_bytes(png.clone())
                .format(format)
                .to_writer(&mut streamed)
                .unwrap();
            assert_eq!(streamed, expected, "mismatch for format {format:?}");
        }
    }

    #[test]
    fn to_writer_propagates_write_and_flush_errors() {
        let png = rgb_png(32, 32, |x, y| [(x * 7) as u8, (y * 7) as u8, 50]);

        let write_err = Sharp::from_bytes(png.clone())
            .png()
            .to_writer(FailingWriter {
                written: 0,
                fail_after: Some(16),
                fail_on_flush: false,
            });
        match write_err {
            Err(SharpError::StreamIo(io_err)) => {
                assert_eq!(io_err.kind(), io::ErrorKind::BrokenPipe);
            }
            other => panic!("expected StreamIo(BrokenPipe), got {other:?}"),
        }

        let flush_err = Sharp::from_bytes(png).png().to_writer(FailingWriter {
            written: 0,
            fail_after: None,
            fail_on_flush: true,
        });
        match flush_err {
            Err(SharpError::StreamIo(io_err)) => {
                assert_eq!(io_err.kind(), io::ErrorKind::WriteZero);
            }
            other => panic!("expected StreamIo(WriteZero), got {other:?}"),
        }
    }

    #[test]
    fn from_reader_to_writer_end_to_end() {
        let png = rgb_png(32, 24, |x, y| [(x * 8) as u8, (y * 10) as u8, 128]);
        let expected = Sharp::from_bytes(png.clone())
            .resize(16, 12)
            .webp()
            .to_vec()
            .unwrap();

        let mut streamed = Vec::new();
        Sharp::from_reader(ChunkedReader::new(png, 96))
            .resize(16, 12)
            .webp()
            .to_writer(&mut streamed)
            .unwrap();

        assert_eq!(streamed, expected);
    }

    #[cfg(feature = "tokio")]
    mod async_streaming {
        use super::*;
        use std::pin::Pin;
        use std::sync::{Arc, Mutex};
        use std::task::{Context, Poll};
        use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

        struct SharedAsyncWriter {
            buf: Arc<Mutex<Vec<u8>>>,
            fail_after: Option<usize>,
        }

        impl AsyncWrite for SharedAsyncWriter {
            fn poll_write(
                self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
                data: &[u8],
            ) -> Poll<io::Result<usize>> {
                let mut guard = self.buf.lock().unwrap();
                if let Some(limit) = self.fail_after
                    && guard.len() + data.len() > limit
                {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "simulated async write error",
                    )));
                }
                guard.extend_from_slice(data);
                Poll::Ready(Ok(data.len()))
            }

            fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
                Poll::Ready(Ok(()))
            }

            fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
                Poll::Ready(Ok(()))
            }
        }

        struct FailingAsyncReader {
            data: Vec<u8>,
            pos: usize,
            fail_after: usize,
        }

        impl AsyncRead for FailingAsyncReader {
            fn poll_read(
                mut self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
                buf: &mut ReadBuf<'_>,
            ) -> Poll<io::Result<()>> {
                if self.pos >= self.fail_after {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::ConnectionReset,
                        "simulated async read error",
                    )));
                }
                let remain = (self.fail_after - self.pos).min(buf.remaining()).min(64);
                let end = self.pos + remain;
                buf.put_slice(&self.data[self.pos..end]);
                self.pos = end;
                Poll::Ready(Ok(()))
            }
        }

        #[tokio::test]
        async fn from_async_reader_and_to_async_writer_end_to_end() {
            let png = rgb_png(24, 16, |x, y| [(x * 10) as u8, (y * 15) as u8, 77]);
            let expected = Sharp::from_bytes(png.clone())
                .resize(12, 8)
                .webp()
                .to_vec_async()
                .await
                .unwrap();

            let sink = Arc::new(Mutex::new(Vec::new()));
            Sharp::from_async_reader(Cursor::new(png))
                .resize(12, 8)
                .webp()
                .to_async_writer(SharedAsyncWriter {
                    buf: Arc::clone(&sink),
                    fail_after: None,
                })
                .await
                .unwrap();

            assert_eq!(*sink.lock().unwrap(), expected);
        }

        #[tokio::test]
        async fn async_streaming_propagates_read_and_write_errors() {
            let png = rgb_png(48, 48, |x, y| [(x * 4) as u8, (y * 4) as u8, 20]);
            let fail_at = png.len() / 2;

            let read_err = Sharp::from_async_reader(FailingAsyncReader {
                data: png.clone(),
                pos: 0,
                fail_after: fail_at,
            })
            .png()
            .to_vec_async()
            .await;
            match read_err {
                Err(SharpError::StreamIo(io_err)) => {
                    assert_eq!(io_err.kind(), io::ErrorKind::ConnectionReset);
                }
                other => panic!("expected StreamIo(ConnectionReset), got {other:?}"),
            }

            let write_err = Sharp::from_bytes(png)
                .png()
                .to_async_writer(SharedAsyncWriter {
                    buf: Arc::new(Mutex::new(Vec::new())),
                    fail_after: Some(16),
                })
                .await;
            match write_err {
                Err(SharpError::StreamIo(io_err)) => {
                    assert_eq!(io_err.kind(), io::ErrorKind::BrokenPipe);
                }
                other => panic!("expected StreamIo(BrokenPipe), got {other:?}"),
            }
        }
    }
}
