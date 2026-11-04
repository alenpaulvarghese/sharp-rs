//! Shared pieces of the fuzz targets: the embedded seed images, a tiny
//! independent image-header reader, and a model of what a pipeline should produce.
//!
//! The model is written from the README and sharp's documented resize semantics,
//! not by calling sharp-rs, so that it can disagree with the code under test.

pub mod headers;
pub mod model;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Jpeg,
    Png,
    Webp,
    Avif,
    Gif,
    Tiff,
    Svg,
}

/// A valid, intact image embedded in the fuzz binary.
#[derive(Clone, Copy, Debug)]
pub struct Seed {
    pub name: &'static str,
    pub kind: Kind,
    /// Header size as libvips reports it (before EXIF orientation).
    pub width: u32,
    pub height: u32,
    /// EXIF orientation tag, 1 when absent.
    pub orientation: u8,
    pub bytes: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/seeds.rs"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_header_reader_agrees_with_the_seed_manifest() {
        for seed in SEEDS {
            // The reader only covers the formats sharp-rs can write.
            if matches!(seed.kind, Kind::Gif | Kind::Tiff | Kind::Svg) {
                continue;
            }
            let (width, height) = headers::dimensions(seed.bytes)
                .unwrap_or_else(|| panic!("{}: header not understood", seed.name));
            assert_eq!((width, height), (seed.width, seed.height), "{}", seed.name);
        }
    }

    #[test]
    fn sniffed_format_matches_the_seed_kind() {
        for seed in SEEDS {
            let sniffed = headers::sniff(seed.bytes);
            if matches!(seed.kind, Kind::Gif | Kind::Tiff | Kind::Svg) {
                assert_eq!(sniffed, None, "{}", seed.name);
            } else {
                assert_eq!(sniffed, Some(seed.kind), "{}", seed.name);
            }
        }
    }
}
