//! Limits are process-wide, so these run in their own test binary.

mod common;

use common::solid_png;
use sharp_rs::{Sharp, set_concurrency, set_max_pipelines};

#[test]
fn pipelines_finish_at_any_limit_and_thread_count() {
    set_concurrency(1).unwrap();
    for limit in [1, 2, 0] {
        set_max_pipelines(limit);
        let handles: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    Sharp::from_bytes(solid_png(64, 64))
                        .resize_width(8)
                        .png()
                        .to_vec()
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap().unwrap();
        }
    }
}

#[cfg(feature = "tokio")]
#[tokio::test]
async fn an_enormous_limit_does_not_break_later_requests() {
    set_max_pipelines(usize::MAX);
    set_max_pipelines(4);
    let image = Sharp::from_bytes(solid_png(64, 64)).resize_width(8).png();
    image.to_vec_async().await.unwrap();
}

#[cfg(feature = "tokio")]
#[tokio::test]
async fn async_requests_beyond_the_limit_queue_and_all_finish() {
    set_max_pipelines(1);
    let tasks: Vec<_> = (0..16)
        .map(|_| {
            let image = Sharp::from_bytes(solid_png(64, 64)).resize_width(8).png();
            tokio::spawn(image.to_vec_async())
        })
        .collect();
    for task in tasks {
        task.await.unwrap().unwrap();
    }
    set_max_pipelines(4);
}
