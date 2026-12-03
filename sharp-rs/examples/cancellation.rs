//! Demonstrates cooperative timeouts and async future cancellation:
//! `cargo run --example cancellation -- input.jpg`
//!
//! When a `timeout` elapses or a running `*_async` future is dropped, sharp-rs
//! signals libvips via `vips_image_set_kill` so the pipeline aborts promptly
//! and frees its concurrency slot.

use sharp_rs::{Sharp, SharpError};
use std::time::Duration;

#[tokio::main(flavor = "current_thread")]
async fn main() -> sharp_rs::Result<()> {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: cancellation <input>");
        std::process::exit(2);
    };

    // 1. Enforce a hard time budget on a pipeline (works for both sync and async).
    let timed = Sharp::from_path(&path)
        .auto_orient()
        .resize_width(1600)
        .timeout(Duration::from_secs(2))
        .webp()
        .to_vec_async()
        .await;

    match timed {
        Ok(bytes) => println!("completed within timeout: {} bytes", bytes.len()),
        Err(SharpError::TimedOut) => println!("pipeline timed out and aborted cleanly"),
        Err(err) => return Err(err),
    }

    // 2. Dropping or aborting an in-flight async future cancels libvips cooperatively.
    let handle = tokio::spawn(
        Sharp::from_path(&path)
            .resize(4000, 4000)
            .blur(20.0)
            .png()
            .to_vec_async(),
    );

    // Simulate a client disconnecting while the image is being processed.
    handle.abort();
    let _ = handle.await;
    println!("aborted in-flight pipeline; concurrency slot is released as soon as libvips unwinds");

    Ok(())
}
