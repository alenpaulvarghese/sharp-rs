//! Runs one scenario and prints the seconds it took and the output size. `run.py`
//! starts a fresh process for each run, so peak memory isn't affected by earlier ones.
//!
//! Usage: sharp-rs-bench <sharp-rs|image-rs> <scenario> <image directory>

use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, DynamicImage};
use sharp_rs::{Angle, Format, Sharp};
use std::{path::Path, sync::Arc, time::Instant};

const QUALITY: u8 = 80;
const WORKERS: usize = 4;

fn image_rs_load(path: &Path) -> DynamicImage {
    image::open(path).expect("decode")
}

fn image_rs_jpeg(image: &DynamicImage) -> usize {
    let mut out = Vec::new();
    let encoder = JpegEncoder::new_with_quality(&mut out, QUALITY);
    image.to_rgb8().write_with_encoder(encoder).expect("encode");
    out.len()
}

fn image_rs_width(image: DynamicImage, width: u32) -> DynamicImage {
    let height = (u64::from(image.height()) * u64::from(width) / u64::from(image.width())) as u32;
    image.resize_exact(width, height.max(1), FilterType::Lanczos3)
}

fn image_rs_thumbnail(path: &Path) -> usize {
    image_rs_jpeg(&image_rs_width(image_rs_load(path), 800))
}

/// Runs `jobs` tasks on a fixed set of workers, the same concurrency the others default to.
fn image_rs_concurrent(path: &Path, jobs: usize) -> usize {
    let path = Arc::new(path.to_path_buf());
    let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let workers: Vec<_> = (0..WORKERS)
        .map(|_| {
            let (path, next) = (path.clone(), next.clone());
            std::thread::spawn(move || {
                let mut size = 0;
                while next.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < jobs {
                    size = image_rs_thumbnail(&path);
                }
                size
            })
        })
        .collect();
    workers
        .into_iter()
        .map(|w| w.join().unwrap())
        .max()
        .unwrap_or(0)
}

fn sharp_thumbnail(path: &Path) -> Sharp {
    Sharp::from_path(path)
        .resize_width(800)
        .format(Format::Jpeg)
        .quality(QUALITY)
}

async fn sharp_concurrent(path: &Path, jobs: usize) -> usize {
    let tasks: Vec<_> = (0..jobs)
        .map(|_| tokio::spawn(sharp_thumbnail(path).to_vec_async()))
        .collect();
    let mut size = 0;
    for task in tasks {
        size = task.await.unwrap().unwrap().len();
    }
    size
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, engine, scenario, dir] = args.as_slice() else {
        panic!("usage: sharp-rs-bench <sharp-rs|image-rs> <scenario> <image directory>");
    };
    let file = |name: &str| Path::new(dir).join(name);
    let (jpg, png, webp) = (file("24mp.jpg"), file("24mp.png"), file("24mp.webp"));

    let start = Instant::now();
    let size = match (engine.as_str(), scenario.as_str()) {
        ("sharp-rs", "thumbnail-jpeg") => sharp_thumbnail(&jpg).to_vec().unwrap().len(),
        ("sharp-rs", "thumbnail-png") => sharp_thumbnail(&png).to_vec().unwrap().len(),
        ("sharp-rs", "thumbnail-webp") => sharp_thumbnail(&webp).to_vec().unwrap().len(),
        ("sharp-rs", "half-size") => Sharp::from_path(&jpg)
            .resize_width(3000)
            .jpeg()
            .quality(QUALITY)
            .to_vec()
            .unwrap()
            .len(),
        ("sharp-rs", "rotate-resize") => Sharp::from_path(&jpg)
            .rotate(Angle::D90)
            .resize_width(800)
            .jpeg()
            .quality(QUALITY)
            .to_vec()
            .unwrap()
            .len(),
        ("sharp-rs", "transcode") => Sharp::from_path(&png)
            .jpeg()
            .quality(QUALITY)
            .to_vec()
            .unwrap()
            .len(),
        ("sharp-rs", "concurrent-16") => sharp_concurrent(&jpg, 16).await,
        ("sharp-rs", "concurrent-64") => sharp_concurrent(&jpg, 64).await,

        ("image-rs", "thumbnail-jpeg") => image_rs_thumbnail(&jpg),
        ("image-rs", "thumbnail-png") => image_rs_thumbnail(&png),
        ("image-rs", "thumbnail-webp") => image_rs_thumbnail(&webp),
        ("image-rs", "half-size") => image_rs_jpeg(&image_rs_width(image_rs_load(&jpg), 3000)),
        ("image-rs", "rotate-resize") => {
            image_rs_jpeg(&image_rs_width(image_rs_load(&jpg).rotate90(), 800))
        }
        ("image-rs", "transcode") => image_rs_jpeg(&image_rs_load(&png)),
        ("image-rs", "concurrent-16") => image_rs_concurrent(&jpg, 16),
        ("image-rs", "concurrent-64") => image_rs_concurrent(&jpg, 64),

        other => panic!("unknown scenario {other:?}"),
    };
    println!("{} {size}", start.elapsed().as_secs_f64());
}
