//! Composites a translucent watermark onto an image and stamps EXIF copyright:
//! `cargo run --example watermark -- photo.jpg logo.png output.jpg`

use sharp_rs::{Gravity, Overlay, Sharp};

fn main() -> sharp_rs::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(photo), Some(logo), Some(output)) = (args.next(), args.next(), args.next()) else {
        eprintln!("usage: watermark <photo> <logo> <output>");
        std::process::exit(2);
    };

    let watermark = Overlay::from_path(logo)
        .gravity(Gravity::Southeast)
        .opacity(0.6);

    Sharp::from_path(photo)
        .auto_orient()
        .resize_width(1600)
        .without_enlargement()
        .sharpen(0.8)
        .composite(watermark)
        .keep_metadata()
        .with_exif("exif-ifd0-Copyright", "Copyright 2026")
        .to_file(output)
}
