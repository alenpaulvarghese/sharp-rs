//! Makes a thumbnail: `cargo run --example thumbnail -- input.jpg output.webp`
//!
//! The output format comes from the file extension.

use sharp_rs::{Fit, Sharp};

fn main() -> sharp_rs::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        eprintln!("usage: thumbnail <input> <output>");
        std::process::exit(2);
    };

    Sharp::from_path(input)
        .auto_orient()
        .resize(320, 320)
        .fit(Fit::Cover)
        .to_file(output)
}
