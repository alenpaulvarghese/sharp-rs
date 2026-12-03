//! Streams an image from a reader to a writer without buffering the full output in memory:
//! `cargo run --example streaming -- input.jpg output.webp`
//!
//! Demonstrates both synchronous (`from_reader` / `to_writer`) and Tokio async
//! (`from_async_reader` / `to_async_writer`) streaming pipelines.

use sharp_rs::{Fit, Sharp};
use std::fs::File;
use std::io::Cursor;

#[tokio::main(flavor = "current_thread")]
async fn main() -> sharp_rs::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        eprintln!("usage: streaming <input> <output>");
        std::process::exit(2);
    };

    // 1. Synchronous file-to-file streaming via `std::io::Read` and `std::io::Write`.
    let reader = File::open(&input).expect("can't open input file");
    let writer = File::create(&output).expect("can't create output file");
    Sharp::from_reader(reader)
        .auto_orient()
        .resize(1200, 1200)
        .fit(Fit::Inside)
        .without_enlargement()
        .webp()
        .quality(80)
        .to_writer(writer)?;

    // 2. Async streaming via Tokio `AsyncRead` and `AsyncWrite`.
    // In a web service, these are typically an HTTP request body and response stream.
    let bytes = std::fs::read(&input).expect("can't read input file");
    let sink: Vec<u8> = Vec::new();
    Sharp::from_async_reader(Cursor::new(bytes))
        .resize_width(640)
        .webp()
        .to_async_writer(sink)
        .await?;

    println!("streamed {input} -> {output} (sync) and async WebP stream completed");
    Ok(())
}
