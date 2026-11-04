//! Writes several sizes of an image in WebP and AVIF, as for a responsive `srcset`:
//! `cargo run --example srcset -- input.jpg output-directory`

use sharp_rs::{Format, Sharp};
use std::path::PathBuf;

const WIDTHS: [u32; 3] = [480, 960, 1600];

#[tokio::main(flavor = "current_thread")]
async fn main() -> sharp_rs::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(input), Some(directory)) = (args.next(), args.next().map(PathBuf::from)) else {
        eprintln!("usage: srcset <input> <output-directory>");
        std::process::exit(2);
    };

    // Cloning is cheap, and these run concurrently within `set_max_pipelines`.
    let base = Sharp::from_path(input).auto_orient().without_enlargement();
    let mut tasks = Vec::new();
    for width in WIDTHS {
        for (format, extension) in [(Format::Webp, "webp"), (Format::Avif, "avif")] {
            let output = directory.join(format!("{width}.{extension}"));
            let image = base.clone().resize_width(width).format(format);
            tasks.push(tokio::spawn(image.to_file_async(output)));
        }
    }
    for task in tasks {
        task.await.expect("task panicked")?;
    }
    Ok(())
}
