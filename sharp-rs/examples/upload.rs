//! Handles an untrusted upload the way a web service should:
//! `cargo run --example upload -- upload.jpg`
//!
//! The limits below are the important part. See "Untrusted input" in the README.

use sharp_rs::{Fit, Sharp, SharpError};

/// Normalizes an upload to a WebP no larger than 1600 pixels on a side.
async fn normalize(upload: Vec<u8>) -> Result<Vec<u8>, &'static str> {
    let result = Sharp::from_bytes(upload)
        .limit_input_pixels(40_000_000)
        .auto_orient()
        .resize(1600, 1600)
        .fit(Fit::Inside)
        .without_enlargement()
        .webp()
        .to_vec_async()
        .await;

    result.map_err(|error| match error {
        SharpError::InputTooLarge { .. }
        | SharpError::InputDimensionsTooLarge { .. }
        | SharpError::TooManyChannels { .. } => "that image is too large",
        SharpError::UnsupportedInput { .. } => "that file type isn't supported",
        // libvips' text can describe another user's upload, so only log it.
        other => {
            eprintln!("image processing failed: {other}");
            "that file doesn't look like a valid image"
        }
    })
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let path = std::env::args().nth(1).expect("usage: upload <file>");
    let upload = std::fs::read(path).expect("can't read the file");
    match normalize(upload).await {
        Ok(webp) => println!("accepted: {} bytes of WebP", webp.len()),
        Err(reason) => println!("rejected: {reason}"),
    }
}
