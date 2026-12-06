//! Leak, concurrency and cancellation stress tests.
//!
//! Almost every test here runs its body in a fresh child process (see
//! `isolated!`). libvips' error buffer, its object registry, the heap and
//! sharp-rs' limits are all process-wide, so tests that measure or change them
//! can't share a process with each other. A child process also keeps libvips'
//! warning noise out of the test output unless the test fails.
//!
//! Tests marked `BUG:` pass today only because they are `#[ignore]`d: they
//! describe behaviour that is currently broken. Un-ignore them after the fix.
//!
//! Unix only: some tests use named pipes to hold a pipeline mid-flight.
#![cfg(all(unix, feature = "tokio"))]

mod common;

use common::{fixture, png_bomb, rgb_png, rgba_png, solid_png, temp_path};
use sharp_rs::{
    Angle, BlendMode, Color, FailOn, Fit, Gravity, Overlay, Sharp, SharpError, set_concurrency,
    set_max_pipelines,
};
use std::collections::{BTreeMap, hash_map::DefaultHasher};
use std::ffi::{CStr, c_char, c_void};
use std::hash::{Hash, Hasher};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, OnceLock};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Running a test body in its own process
// ---------------------------------------------------------------------------

const CHILD_ENV: &str = "SHARP_STRESS_CHILD";

fn is_child() -> bool {
    std::env::var_os(CHILD_ENV).is_some()
}

/// Runs `body` directly when this process is the child; otherwise re-runs this
/// test binary for just this test and checks that it passed.
fn run_isolated(name: &str, body: impl FnOnce()) {
    if is_child() {
        return body();
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            name,
            "--include-ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_ENV, "1")
        // Silences libvips' warnings, such as the ones corrupt test images cause.
        .env("VIPS_WARNING", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Read the pipes on threads so a chatty child can't fill them and stall.
    let drain = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = pipe {
                let mut bytes = Vec::new();
                let _ = pipe.read_to_end(&mut bytes);
                text = String::from_utf8_lossy(&bytes).into_owned();
            }
            text
        })
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
    );

    let deadline = Instant::now() + Duration::from_secs(120);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let (stdout, stderr) = (stdout.join().unwrap(), stderr.join().unwrap());
    let tail = |text: &str| {
        text.chars()
            .rev()
            .take(6000)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<String>()
    };
    match status {
        Some(status) if status.success() => {
            // Surface the child's measurements, which `--nocapture` otherwise hides.
            for line in stdout.lines().filter(|line| line.starts_with("STRESS ")) {
                eprintln!("{line}");
            }
        }
        Some(status) => panic!(
            "{name} failed in its child process ({status}).\n--- stdout\n{}\n--- stderr\n{}",
            tail(&stdout),
            tail(&stderr)
        ),
        None => panic!(
            "{name} hung for 120s and was killed.\n--- stdout\n{}\n--- stderr\n{}",
            tail(&stdout),
            tail(&stderr)
        ),
    }
}

macro_rules! isolated {
    ($(#[$meta:meta])* fn $name:ident() $body:block) => {
        $(#[$meta])*
        #[test]
        fn $name() {
            run_isolated(stringify!($name), || $body)
        }
    };
}

/// Machine-readable measurement line, echoed by the parent process.
macro_rules! report {
    ($($arg:tt)*) => { println!("STRESS {}", format!($($arg)*)) };
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

fn hash_of(bytes: &[u8]) -> u64 {
    // `DefaultHasher::new()` has fixed keys, so hashes agree within a process.
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// Runs `work` on another thread and fails, rather than hangs, if it takes too long.
fn within<T: Send + 'static>(
    what: &str,
    seconds: u64,
    work: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    match receiver.recv_timeout(Duration::from_secs(seconds)) {
        Ok(value) => value,
        Err(_) => panic!("{what}: no result after {seconds}s (stalled or deadlocked)"),
    }
}

fn gradient(width: u32, height: u32) -> Vec<u8> {
    rgb_png(width, height, |x, y| {
        [
            (x * 255 / width) as u8,
            (y * 255 / height) as u8,
            ((x ^ y) & 255) as u8,
        ]
    })
}

fn translucent(width: u32, height: u32) -> Vec<u8> {
    rgba_png(width, height, |x, y| {
        [
            (x * 255 / width) as u8,
            (y * 255 / height) as u8,
            90,
            ((x + y) % 256) as u8,
        ]
    })
}

fn svg() -> Vec<u8> {
    br##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><rect width="200" height="100" fill="#f00"/><circle cx="100" cy="50" r="40" fill="#00f"/></svg>"##.to_vec()
}

/// A PNG whose embedded ICC profile is junk, so colour conversion fails and
/// the pipeline has to fall back to the untransformed pixels.
fn png_with_corrupt_icc(size: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut info = png::Info::with_size(size, size);
    info.color_type = png::ColorType::Rgb;
    info.bit_depth = png::BitDepth::Eight;
    info.icc_profile = Some(std::borrow::Cow::Owned(vec![7u8; 300]));
    let mut writer = png::Encoder::with_info(std::io::Cursor::new(&mut out), info)
        .unwrap()
        .write_header()
        .unwrap();
    writer
        .write_image_data(&vec![100u8; (size * size * 3) as usize])
        .unwrap();
    writer.finish().unwrap();
    out
}

fn flip_bytes(mut bytes: Vec<u8>, from: usize, count: usize) -> Vec<u8> {
    for byte in &mut bytes[from..from + count] {
        *byte ^= 0x5a;
    }
    bytes
}

/// Encoded inputs shared by the tests, all made by sharp-rs itself.
struct Inputs {
    jpeg: Vec<u8>,
    webp: Vec<u8>,
    png: Vec<u8>,
    rgba: Vec<u8>,
    svg: Vec<u8>,
}

fn inputs() -> &'static Inputs {
    static INPUTS: OnceLock<Inputs> = OnceLock::new();
    INPUTS.get_or_init(|| Inputs {
        jpeg: Sharp::from_bytes(gradient(600, 400))
            .jpeg()
            .to_vec()
            .unwrap(),
        webp: Sharp::from_bytes(gradient(500, 350))
            .webp()
            .to_vec()
            .unwrap(),
        png: gradient(420, 300),
        rgba: translucent(300, 200),
        svg: svg(),
    })
}

/// A pipeline that stays busy for a while: encoding noise as AVIF is slow in
/// libvips' own code. That makes "a pipeline is running right now" something a
/// test can rely on while it does other things. How slow depends on the machine
/// and on libvips' thread count, so the size is calibrated for a target duration.
struct Hold {
    side: u32,
}

fn noise_png(side: u32) -> Vec<u8> {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as u8
    };
    let pixels: Vec<[u8; 3]> = (0..side * side).map(|_| [next(), next(), next()]).collect();
    rgb_png(side, side, |x, y| pixels[(y * side + x) as usize])
}

fn slow_pipeline(noise: Vec<u8>) -> Sharp {
    Sharp::from_bytes(noise).avif().quality(80)
}

impl Hold {
    fn lasting(seconds: f64) -> Self {
        static SECONDS_PER_PIXEL: OnceLock<f64> = OnceLock::new();
        const SAMPLE: u32 = 300;
        let rate = *SECONDS_PER_PIXEL.get_or_init(|| {
            let noise = noise_png(SAMPLE);
            let start = std::time::Instant::now();
            slow_pipeline(noise).to_vec().unwrap();
            start.elapsed().as_secs_f64() / f64::from(SAMPLE * SAMPLE)
        });
        Self {
            side: (seconds / rate).sqrt().clamp(f64::from(SAMPLE), 4000.0) as u32,
        }
    }

    /// About a second.
    fn new() -> Self {
        Self::lasting(1.0)
    }

    /// Long enough for tests that measure a window of time during the hold. Check
    /// those by removing what they protect: too short a hold makes them pass regardless.
    fn long() -> Self {
        Self::lasting(4.0)
    }

    fn pipeline(&self) -> Sharp {
        slow_pipeline(noise_png(self.side))
    }
}

fn runtime(max_blocking_threads: usize) -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(max_blocking_threads)
        .build()
        .unwrap()
}

/// Waits without using a blocking thread or a Tokio timer.
async fn sleep(ms: u64) {
    let (wake, woken) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        let _ = wake.send(());
    });
    let _ = woken.await;
}

/// Lets spawned tasks run until they are waiting on something, and gives
/// blocking threads real time to reach libvips' open().
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    sleep(250).await;
}

/// Whether an unrelated blocking job (standing in for the application's own
/// `spawn_blocking` work) gets a thread within `ms`.
async fn application_job_runs_within(ms: u64) -> bool {
    let (deadline, expired) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        let _ = deadline.send(());
    });
    let job = tokio::task::spawn_blocking(|| ());
    tokio::select! {
        result = job => { result.unwrap(); true }
        _ = expired => false,
    }
}

// ---------------------------------------------------------------------------
// libvips introspection, declared here because sharp-rs-sys doesn't bind it
// ---------------------------------------------------------------------------

type MapFn = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void;

unsafe extern "C" {
    fn vips_object_map(function: MapFn, a: *mut c_void, b: *mut c_void) -> *mut c_void;
    fn g_type_name_from_instance(instance: *mut c_void) -> *const c_char;
    fn vips_error_buffer() -> *const c_char;
    fn vips_error_clear();
}

unsafe extern "C" fn tally(
    object: *mut c_void,
    counts: *mut c_void,
    _: *mut c_void,
) -> *mut c_void {
    unsafe {
        let counts = &mut *(counts as *mut BTreeMap<String, usize>);
        let name = CStr::from_ptr(g_type_name_from_instance(object))
            .to_string_lossy()
            .into_owned();
        *counts.entry(name).or_default() += 1;
        std::ptr::null_mut()
    }
}

/// How many libvips objects (images, sources, operations, ...) are alive, by type.
/// A leaked reference to an image or source shows up here, which neither the
/// allocator nor `leaks` can see, because libvips' own registry keeps them reachable.
fn live_objects() -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    unsafe {
        vips_object_map(
            tally,
            &mut counts as *mut _ as *mut c_void,
            std::ptr::null_mut(),
        )
    };
    counts
}

/// Bytes currently allocated from the C heap, when the platform can say.
fn heap_in_use() -> Option<usize> {
    #[cfg(target_os = "macos")]
    {
        #[repr(C)]
        struct Statistics {
            blocks_in_use: u32,
            size_in_use: usize,
            max_size_in_use: usize,
            size_allocated: usize,
        }
        unsafe extern "C" {
            fn malloc_zone_statistics(zone: *mut c_void, statistics: *mut Statistics);
        }
        let mut statistics = Statistics {
            blocks_in_use: 0,
            size_in_use: 0,
            max_size_in_use: 0,
            size_allocated: 0,
        };
        unsafe { malloc_zone_statistics(std::ptr::null_mut(), &mut statistics) };
        Some(statistics.size_in_use)
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        #[repr(C)]
        struct Info {
            arena: usize,
            ordblks: usize,
            smblks: usize,
            hblks: usize,
            hblkhd: usize,
            usmblks: usize,
            fsmblks: usize,
            uordblks: usize,
            fordblks: usize,
            keepcost: usize,
        }
        unsafe extern "C" {
            fn mallinfo2() -> Info;
        }
        let info = unsafe { mallinfo2() };
        Some(info.uordblks + info.hblkhd)
    }
    #[cfg(not(any(target_os = "macos", all(target_os = "linux", target_env = "gnu"))))]
    {
        None
    }
}

fn take_vips_error_buffer() -> String {
    unsafe {
        let text = CStr::from_ptr(vips_error_buffer())
            .to_string_lossy()
            .into_owned();
        vips_error_clear();
        text
    }
}

// ---------------------------------------------------------------------------
// A table of pipelines that between them reach every path in vips.rs, the
// failing ones included
// ---------------------------------------------------------------------------

type Outcome = Result<(), String>;

struct Case {
    name: &'static str,
    run: Box<dyn Fn() -> Outcome>,
    /// Whether the pipeline is expected to fail.
    fails: bool,
}

fn case(
    name: &'static str,
    fails: bool,
    run: impl Fn() -> sharp_rs::Result<Vec<u8>> + 'static,
) -> Case {
    Case {
        name,
        fails,
        run: Box::new(move || run().map(|_| ()).map_err(|error| error.to_string())),
    }
}

/// `Source` from bytes and from a path, shrink-on-load reloads for JPEG, WebP and
/// SVG, premultiplied resizes, `embed`, ICC (good, bad, CMYK), `copy_memory`,
/// `metadata`, every encoder, and every way a load, decode or encode can fail.
fn every_path() -> Vec<Case> {
    let i = inputs();
    let (jpeg, webp, png, rgba, svg) = (
        i.jpeg.clone(),
        i.webp.clone(),
        i.png.clone(),
        i.rgba.clone(),
        i.svg.clone(),
    );
    let truncated_jpeg = jpeg[..jpeg.len() / 2].to_vec();
    let truncated_png = png[..png.len() / 2].to_vec();
    let truncated_webp = webp[..webp.len() / 2].to_vec();
    let damaged_jpeg = flip_bytes(jpeg.clone(), jpeg.len() / 3, 200);
    let bad_icc = png_with_corrupt_icc(48);
    let mut cases = Vec::new();
    macro_rules! with {
        ($($name:ident),+; $body:expr) => {{ $(let $name = $name.clone();)+ move || $body }};
    }

    cases.push(case(
        "jpeg shrink-on-load",
        false,
        with!(jpeg; Sharp::from_bytes(jpeg.clone()).resize(100, 80).jpeg().to_vec()),
    ));
    cases.push(case(
        "webp shrink-on-load",
        false,
        with!(webp; Sharp::from_bytes(webp.clone()).resize(100, 80).webp().to_vec()),
    ));
    cases.push(case(
        "svg shrink-on-load",
        false,
        with!(svg; Sharp::from_bytes(svg.clone()).allow_svg().resize(50, 50).png().to_vec()),
    ));
    cases.push(case(
        "png to avif, contain (embed)",
        false,
        with!(png; Sharp::from_bytes(png.clone()).resize(64, 64).fit(Fit::Contain).avif().to_vec()),
    ));
    cases.push(case("rgba premultiplied resize, contain on transparent", false, with!(rgba; {
        Sharp::from_bytes(rgba.clone()).resize(120, 120).fit(Fit::Contain).background(Color { r: 1, g: 2, b: 3, a: 0 }).webp().to_vec()
    })));
    cases.push(case("rgb contain with translucent background (add alpha)", false, with!(png; {
        Sharp::from_bytes(png.clone()).resize(300, 300).fit(Fit::Contain).background(Color { r: 9, g: 9, b: 9, a: 100 }).png().to_vec()
    })));
    cases.push(case("rotate, flip, flop, extract", false, with!(jpeg; {
        Sharp::from_bytes(jpeg.clone()).rotate(Angle::D90).flip().flop().extract(10, 10, 50, 50).png().to_vec()
    })));
    cases.push(case("auto_orient (copy_memory) with shrink", false, || {
        Sharp::from_path(fixture("orientation-6.jpg"))
            .auto_orient()
            .resize_width(10)
            .png()
            .to_vec()
    }));
    cases.push(case("cmyk", false, || {
        Sharp::from_path(fixture("cmyk.jpg")).png().to_vec()
    }));
    cases.push(case("embedded p3 profile", false, || {
        Sharp::from_path(fixture("display-p3.png"))
            .resize_width(10)
            .jpeg()
            .to_vec()
    }));
    cases.push(case("16-bit", false, || {
        Sharp::from_path(fixture("rgb16.png")).png().to_vec()
    }));
    cases.push(case("grey", false, || {
        Sharp::from_path(fixture("grey.png")).webp().to_vec()
    }));
    cases.push(case("tiff", false, || {
        Sharp::from_path(fixture("rgb.tiff")).png().to_vec()
    }));
    cases.push(case("gif", false, || {
        Sharp::from_path(fixture("animated.gif")).png().to_vec()
    }));
    cases.push(case(
        "fill, inside, outside",
        false,
        with!(jpeg; {
            for fit in [Fit::Fill, Fit::Inside, Fit::Outside] {
                Sharp::from_bytes(jpeg.clone()).resize(77, 33).fit(fit).jpeg().to_vec()?;
            }
            Sharp::from_bytes(jpeg.clone()).resize(33, 33).jpeg().to_vec()
        }),
    ));
    cases.push(case(
        "to_file",
        false,
        with!(jpeg; {
            let path = temp_path("out.webp");
            Sharp::from_bytes(jpeg.clone()).resize_width(50).to_file(&path)?;
            std::fs::remove_file(&path).ok();
            Ok(Vec::new())
        }),
    ));
    cases.push(case(
        "streaming from_reader and to_writer",
        false,
        with!(jpeg; {
            let mut out = Vec::new();
            Sharp::from_reader(std::io::Cursor::new(jpeg.clone()))
                .resize(80, 60)
                .webp()
                .to_writer(&mut out)?;
            Ok(out)
        }),
    ));
    cases.push(case(
        "streaming from_reader fails mid-stream",
        true,
        with!(png; {
            struct FailMid { data: Vec<u8>, pos: usize, limit: usize }
            impl std::io::Read for FailMid {
                fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                    if self.pos >= self.limit {
                        return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "boom"));
                    }
                    let n = (self.limit - self.pos).min(buf.len()).min(128);
                    buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
                    self.pos += n;
                    Ok(n)
                }
            }
            let limit = png.len() / 2;
            Sharp::from_reader(FailMid { data: png.clone(), pos: 0, limit })
                .png()
                .to_vec()
        }),
    ));
    cases.push(case(
        "streaming to_writer fails mid-write",
        true,
        with!(png; {
            struct FailWrite(usize);
            impl std::io::Write for FailWrite {
                fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                    if self.0 + buf.len() > 32 {
                        return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "boom"));
                    }
                    self.0 += buf.len();
                    Ok(buf.len())
                }
                fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
            }
            Sharp::from_bytes(png.clone()).png().to_writer(FailWrite(0))?;
            Ok(Vec::new())
        }),
    ));
    cases.push(case(
        "metadata",
        false,
        with!(jpeg; Sharp::from_bytes(jpeg.clone()).metadata().map(|_| Vec::new())),
    ));
    cases.push(case(
        "corrupt ICC profile falls back",
        false,
        with!(bad_icc; Sharp::from_bytes(bad_icc.clone()).resize_width(10).png().to_vec()),
    ));
    cases.push(case(
        "corrupt ICC metadata",
        false,
        with!(bad_icc; Sharp::from_bytes(bad_icc.clone()).metadata().map(|_| Vec::new())),
    ));
    cases.push(case(
        "grayscale, blur, sharpen, negate (rgb)",
        false,
        with!(png; {
            Sharp::from_bytes(png.clone())
                .resize(80, 60)
                .blur(1.5)
                .sharpen(1.0)
                .negate()
                .grayscale()
                .png()
                .to_vec()
        }),
    ));
    cases.push(case(
        "rotate_angle, trim, extend, flatten, modulate",
        false,
        with!(rgba; {
            Sharp::from_bytes(rgba.clone())
                .resize(40, 40)
                .extend(4, 4, 4, 4)
                .trim(5.0)
                .rotate_angle(30.0)
                .modulate(1.1, 0.9, 15.0)
                .flatten(Color::WHITE)
                .png()
                .to_vec()
        }),
    ));
    cases.push(case("animated gif to webp", false, || {
        Sharp::from_path(fixture("animated.gif"))
            .animated()
            .resize_width(16)
            .webp()
            .to_vec()
    }));
    cases.push(case(
        "blur, negate, grayscale (rgba premultiplied & band split)",
        false,
        with!(rgba; {
            Sharp::from_bytes(rgba.clone())
                .resize(80, 60)
                .blur(1.5)
                .negate()
                .grayscale()
                .png()
                .to_vec()
        }),
    ));
    cases.push(case(
        "composite with gravity, blend, opacity",
        false,
        with!(png, rgba; {
            let ov1 = Overlay::from_bytes(rgba.clone())
                .gravity(Gravity::Southeast)
                .opacity(0.5);
            let ov2 = Overlay::from_bytes(png.clone())
                .position(4, 4)
                .blend(BlendMode::Multiply);
            Sharp::from_bytes(png.clone())
                .resize(100, 100)
                .composite(ov1)
                .composite(ov2)
                .png()
                .to_vec()
        }),
    ));
    cases.push(case(
        "composite svg onto svg",
        false,
        with!(svg; {
            let ov = Overlay::from_bytes(svg.clone()).opacity(0.6);
            Sharp::from_bytes(svg.clone())
                .allow_svg()
                .composite(ov)
                .png()
                .to_vec()
        }),
    ));
    cases.push(case("keep_metadata and with_exif", false, || {
        Sharp::from_path(fixture("orientation-6.jpg"))
            .keep_metadata()
            .with_exif("exif-ifd0-Copyright", "Copyright 2026")
            .with_exif("ifd0-Artist", "Stress")
            .jpeg()
            .to_vec()
    }));
    cases.push(case(
        "composite fails on truncated overlay",
        true,
        with!(png, truncated_png; {
            Sharp::from_bytes(png.clone())
                .composite(Overlay::from_bytes(truncated_png.clone()))
                .png()
                .to_vec()
        }),
    ));
    cases.push(case(
        "composite fails on svg overlay without allow_svg",
        true,
        with!(png, svg; {
            Sharp::from_bytes(png.clone())
                .composite(Overlay::from_bytes(svg.clone()))
                .png()
                .to_vec()
        }),
    ));
    cases.push(case(
        "composite fails on overlay bomb",
        true,
        with!(png; {
            Sharp::from_bytes(png.clone())
                .composite(Overlay::from_bytes(png_bomb(20_000, 20_000)))
                .png()
                .to_vec()
        }),
    ));

    cases.push(case("missing file", true, || {
        Sharp::from_path("/nonexistent/x.jpg").to_vec()
    }));
    cases.push(case(
        "directory as input (source created, load fails)",
        true,
        || Sharp::from_path("/").to_vec(),
    ));
    cases.push(case("empty bytes", true, || {
        Sharp::from_bytes(Vec::new()).to_vec()
    }));
    cases.push(case("junk bytes", true, || {
        Sharp::from_bytes(vec![1u8; 5000]).to_vec()
    }));
    cases.push(case("junk bytes metadata", true, || {
        Sharp::from_bytes(vec![1u8; 5000])
            .metadata()
            .map(|_| Vec::new())
    }));
    cases.push(case("truncated jpeg fails while encoding", true, with!(truncated_jpeg; Sharp::from_bytes(truncated_jpeg.clone()).resize(50, 50).png().to_vec())));
    cases.push(case(
        "truncated jpeg, no resize",
        true,
        with!(truncated_jpeg; Sharp::from_bytes(truncated_jpeg.clone()).png().to_vec()),
    ));
    cases.push(case(
        "truncated png",
        true,
        with!(truncated_png; Sharp::from_bytes(truncated_png.clone()).jpeg().to_vec()),
    ));
    cases.push(case(
        "truncated png through premultiply and embed",
        true,
        with!(truncated_png; {
            Sharp::from_bytes(truncated_png.clone()).resize(10, 10).fit(Fit::Contain).png().to_vec()
        }),
    ));
    cases.push(case("truncated webp", true, with!(truncated_webp; Sharp::from_bytes(truncated_webp.clone()).resize(50, 50).jpeg().to_vec())));
    cases.push(case("damaged jpeg, rotate (copy_memory fails)", true, with!(damaged_jpeg; Sharp::from_bytes(damaged_jpeg.clone()).rotate(Angle::D90).jpeg().to_vec())));
    cases.push(case("truncated jpeg, auto_orient and rotate", true, with!(truncated_jpeg; {
        Sharp::from_bytes(truncated_jpeg.clone()).auto_orient().rotate(Angle::D180).jpeg().to_vec()
    })));
    cases.push(case("png bomb over the pixel limit", true, || {
        Sharp::from_bytes(png_bomb(100_000, 100_000)).to_vec()
    }));
    cases.push(case("png bomb that fails while decoding", true, || {
        Sharp::from_bytes(png_bomb(2000, 2000))
            .limit_input_pixels(0)
            .png()
            .to_vec()
    }));
    cases.push(case(
        "extract outside the image",
        true,
        with!(jpeg; Sharp::from_bytes(jpeg.clone()).extract(0, 0, 9999, 9999).png().to_vec()),
    ));
    cases.push(case(
        "quality out of range",
        true,
        with!(jpeg; Sharp::from_bytes(jpeg.clone()).quality(0).jpeg().to_vec()),
    ));
    cases.push(case(
        "png with quality",
        true,
        with!(jpeg; Sharp::from_bytes(jpeg.clone()).quality(10).png().to_vec()),
    ));
    cases.push(case("gif with no output format", true, || {
        Sharp::from_path(fixture("animated.gif")).to_vec()
    }));
    cases.push(case("contain into an impossible size (embed or resize fails)", true, with!(jpeg; {
        Sharp::from_bytes(jpeg.clone()).resize(2_000_000_000, 2_000_000_000).fit(Fit::Contain).png().to_vec()
    })));
    cases.push(case(
        "fill into an impossible size",
        true,
        with!(jpeg; {
            Sharp::from_bytes(jpeg.clone()).resize(2_000_000_000, 5).fit(Fit::Fill).png().to_vec()
        }),
    ));
    cases.push(case(
        "svg scaled past the limit",
        true,
        with!(svg; Sharp::from_bytes(svg.clone()).allow_svg().resize_width(900_000).png().to_vec()),
    ));
    cases.push(case("avif output from junk", true, || {
        Sharp::from_bytes(b"ftypavif junk junk junk junk".to_vec())
            .avif()
            .to_vec()
    }));
    cases.push(case(
        "generous timeout succeeds",
        false,
        with!(png; Sharp::from_bytes(png.clone()).resize(80, 60).timeout(Duration::from_secs(10)).png().to_vec()),
    ));
    cases.push(case("timeout aborts slow pipeline", true, || {
        Sharp::from_bytes(solid_png(64, 64))
            .resize(4000, 4000)
            .blur(40.0)
            .timeout(Duration::from_millis(10))
            .png()
            .to_vec()
    }));
    cases
}

fn run_every_path(cases: &[Case]) {
    for case in cases {
        let outcome = (case.run)();
        assert_eq!(
            outcome.is_err(),
            case.fails,
            "{}: expected failure={}, got {outcome:?}",
            case.name,
            case.fails
        );
    }
}

// ---------------------------------------------------------------------------
// Leaks
// ---------------------------------------------------------------------------

/// Polls `vips_tracked_get_allocs` / `vips_tracked_get_mem` briefly so an
/// aborted `vips_sink_disc` background worker thread can finish unwinding its
/// tile buffers before we assert zero leaks.
fn wait_for_tracked_allocs() -> (i32, usize) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let state = unsafe {
            (
                sharp_rs_sys::vips_tracked_get_allocs(),
                sharp_rs_sys::vips_tracked_get_mem(),
            )
        };
        if state == (0, 0) || Instant::now() >= deadline {
            return state;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

isolated! {
    fn no_libvips_object_or_pixel_buffer_survives_any_pipeline_path() {
        set_concurrency(2).unwrap();
        let cases = every_path();
        // One round first: it initialises libvips and anything it creates lazily.
        run_every_path(&cases);
        let objects = live_objects();
        let (allocations, bytes) = wait_for_tracked_allocs();

        for _ in 0..6 {
            run_every_path(&cases);
        }
        assert_eq!(live_objects(), objects, "libvips objects (images, sources, ...) were leaked");
        let (allocations_after, bytes_after) = wait_for_tracked_allocs();
        assert_eq!((allocations_after, bytes_after), (allocations, bytes), "libvips pixel buffers were leaked");
        report!("live objects after 7 rounds of {} paths: {:?}", cases.len(), objects);
    }
}

isolated! {
    fn heap_does_not_grow_with_the_number_of_pipelines_run() {
        let Some(_) = heap_in_use() else {
            report!("heap_in_use is not available on this platform; nothing measured");
            return;
        };
        set_concurrency(1).unwrap();
        let cases = every_path();
        for _ in 0..3 {
            run_every_path(&cases);
        }
        // The allocator's in-use figure wanders by tens of KB as libvips' per-thread
        // caches fill and empty, so only growth proportional to the work shows up
        // clearly. A leak of the input copy or of an encoded output is hundreds of
        // KB per round; smaller leaks need the long soak or `leaks`.
        let start = heap_in_use().unwrap();
        for _ in 0..20 {
            run_every_path(&cases);
        }
        let growth = heap_in_use().unwrap() as i64 - start as i64;
        report!("heap in use grew by {growth} bytes over 20 rounds");
        assert!(growth < 1_000_000, "heap in use grew by {growth} bytes over 20 rounds of every path");
    }
}

/// The allocator's own view, for leaks too small for the heap figure to show:
/// an unreleased `vips_area_unref` or `g_free` loses 16 to 100 bytes per call.
/// macOS's `leaks` tool finds unreachable blocks exactly. It can't see an image or
/// source that was never unreferenced, because libvips' object registry still
/// points at it; `no_libvips_object_or_pixel_buffer_survives_any_pipeline_path` covers those.
#[cfg(target_os = "macos")]
#[test]
fn the_macos_leaks_tool_finds_no_unreachable_allocation_after_every_path() {
    const MARKER: &str = "SHARP_STRESS_LEAKS_CHILD";
    if std::env::var_os(MARKER).is_some() {
        set_concurrency(2).unwrap();
        let cases = every_path();
        for _ in 0..15 {
            run_every_path(&cases);
        }
        println!("READY");
        // Wait for the parent to finish inspecting this process.
        let mut sink = String::new();
        let _ = std::io::stdin().read_line(&mut sink);
        return;
    }
    use std::io::{BufRead, BufReader};
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "the_macos_leaks_tool_finds_no_unreachable_allocation_after_every_path",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(MARKER, "1")
        .env("VIPS_WARNING", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let ready = within("child workload", 90, move || {
        let found = lines.any(|line| line.is_ok_and(|line| line.trim().ends_with("READY")));
        (found, lines)
    });
    assert!(ready.0, "the child exited before finishing its workload");
    let report = Command::new("leaks").arg(child.id().to_string()).output();
    drop(child.stdin.take()); // lets the child finish
    let _ = child.wait();
    let Ok(report) = report else {
        eprintln!("`leaks` isn't available; nothing measured");
        return;
    };
    let text = String::from_utf8_lossy(&report.stdout);
    let Some(summary) = text.lines().find(|line| line.contains(" leaks for ")) else {
        eprintln!(
            "`leaks` couldn't inspect the child ({}); nothing measured",
            String::from_utf8_lossy(&report.stderr).trim()
        );
        return;
    };
    report!("{summary}");
    assert!(
        summary.contains(": 0 leaks for 0 total leaked bytes"),
        "{text}"
    );
}

isolated! {
    /// Alternates happy and failing pipelines for `SHARP_SOAK_SECS` (default 120)
    /// and prints heap and RSS at each step. Run with
    /// `cargo test -p sharp-rs --test stress soak -- --ignored --nocapture`.
    #[ignore = "long soak; run by hand"]
    fn soak_alternating_happy_and_failing_paths() {
        set_concurrency(2).unwrap();
        let seconds: u64 = std::env::var("SHARP_SOAK_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(120);
        let cases = every_path();
        for _ in 0..3 {
            run_every_path(&cases);
        }
        let objects = live_objects();
        let first = heap_in_use();
        let end = Instant::now() + Duration::from_secs(seconds);
        let mut rounds = 0;
        while Instant::now() < end {
            for _ in 0..25 {
                run_every_path(&cases);
                rounds += 1;
            }
            report!("round {rounds}: heap {:?}", heap_in_use());
        }
        assert_eq!(live_objects(), objects);
        if let (Some(first), Some(last)) = (first, heap_in_use()) {
            let per_round = (last as i64 - first as i64) as f64 / rounds as f64;
            report!("soak: {rounds} rounds, heap {first} -> {last} ({per_round:.1} bytes per round)");
            assert!(per_round < 2000.0, "heap grows {per_round:.0} bytes per round");
        }
    }
}

// ---------------------------------------------------------------------------
// Correctness under load
// ---------------------------------------------------------------------------

/// Pipelines over different inputs, sizes, fits, formats and operations.
fn varied_jobs() -> Vec<(String, Sharp)> {
    let i = inputs();
    let sources: Vec<(&str, Sharp)> = vec![
        ("jpeg", Sharp::from_bytes(i.jpeg.clone())),
        ("webp", Sharp::from_bytes(i.webp.clone())),
        ("png", Sharp::from_bytes(i.png.clone())),
        ("rgba", Sharp::from_bytes(i.rgba.clone())),
        ("svg", Sharp::from_bytes(i.svg.clone()).allow_svg()),
    ];
    type Step = (&'static str, fn(Sharp) -> Sharp);
    let steps: Vec<Step> = vec![
        ("cover", |s| s.resize(100, 80)),
        ("contain", |s| {
            s.resize(130, 90).fit(Fit::Contain).background(Color {
                r: 200,
                g: 10,
                b: 10,
                a: 255,
            })
        }),
        ("fill", |s| s.resize(51, 93).fit(Fit::Fill)),
        ("turn", |s| {
            s.rotate(Angle::D90).flip().extract(5, 5, 60, 40)
        }),
        ("width", |s| s.resize_width(33).without_enlargement()),
        ("plain", |s| s),
    ];
    let mut jobs = Vec::new();
    for (index, (source_name, source)) in sources.iter().enumerate() {
        for (step_index, (step_name, step)) in steps.iter().enumerate() {
            let job = step(source.clone());
            let job = match (index + step_index) % 3 {
                0 => job.jpeg().quality(70),
                1 => job.png(),
                _ => job.webp(),
            };
            jobs.push((format!("{source_name}/{step_name}"), job));
        }
    }
    for name in [
        "cmyk.jpg",
        "display-p3.png",
        "rgb16.png",
        "orientation-6.jpg",
        "grey.png",
        "rgb.tiff",
    ] {
        jobs.push((
            name.to_string(),
            Sharp::from_path(fixture(name))
                .auto_orient()
                .resize_width(24)
                .png(),
        ));
    }
    jobs
}

isolated! {
    fn concurrent_pipelines_produce_exactly_their_solo_output() {
        set_max_pipelines(8);
        set_concurrency(2).unwrap();
        let jobs = Arc::new(varied_jobs());
        let solo: Arc<Vec<u64>> = Arc::new(jobs.iter().map(|(name, job)| hash_of(&job.clone().to_vec().unwrap_or_else(|e| panic!("{name}: {e}")))).collect());

        let mismatches = Arc::new(AtomicUsize::new(0));
        let threads: Vec<_> = (0..12)
            .map(|t| {
                let (jobs, solo, mismatches) = (jobs.clone(), solo.clone(), mismatches.clone());
                std::thread::spawn(move || {
                    for round in 0..3 {
                        for k in 0..jobs.len() {
                            let index = (k * 7 + t * 5 + round) % jobs.len();
                            let (name, job) = &jobs[index];
                            let output = job.clone().to_vec().unwrap_or_else(|e| panic!("{name}: {e}"));
                            if hash_of(&output) != solo[index] {
                                eprintln!("{name}: output differs from the solo run");
                                mismatches.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(mismatches.load(Ordering::SeqCst), 0, "concurrent pipelines produced different bytes than the same pipeline alone");
        report!("{} threads x 3 rounds x {} jobs matched their solo output", 12, jobs.len());

        // The same through Tokio's blocking pool.
        let rt = runtime(16);
        rt.block_on(async {
            let tasks: Vec<_> = jobs.iter().cycle().take(jobs.len() * 3).map(|(name, job)| {
                let (name, job) = (name.clone(), job.clone());
                tokio::spawn(async move { (name, hash_of(&job.to_vec_async().await.unwrap())) })
            }).collect();
            for (k, task) in tasks.into_iter().enumerate() {
                let (name, hash) = task.await.unwrap();
                assert_eq!(hash, solo[k % jobs.len()], "{name}: async output differs from the solo run");
            }
        });
    }
}

// ---------------------------------------------------------------------------
// The shared libvips error buffer
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Tally {
    runs: AtomicUsize,
    right_message: AtomicUsize,
    no_details: AtomicUsize,
    other_text: AtomicUsize,
}

/// What each failing kind of input must say, and which operation must be blamed.
const FAILURES: [(&str, &str, &str); 4] = [
    ("junk", "load", "not in a known format"),
    ("truncated png", "process", "libpng"),
    ("truncated jpeg", "process", "JPEG"),
    ("cut-off png header", "load", ""),
];

/// Runs failing and succeeding pipelines together. Success, failure and the
/// failing operation are checked for every single pipeline. Returns the number
/// of failures whose message was missing or wasn't their own.
fn hammer_error_buffer(threads: usize, rounds: usize) -> (usize, usize) {
    set_max_pipelines(threads);
    set_concurrency(2).unwrap();
    let i = inputs();
    let expected_ok = [
        hash_of(
            &Sharp::from_bytes(i.jpeg.clone())
                .resize(80, 60)
                .webp()
                .to_vec()
                .unwrap(),
        ),
        hash_of(
            &Sharp::from_bytes(i.png.clone())
                .resize(80, 60)
                .fit(Fit::Contain)
                .jpeg()
                .to_vec()
                .unwrap(),
        ),
    ];
    let truncated_png = i.png[..i.png.len() / 2].to_vec();
    let truncated_jpeg = i.jpeg[..i.jpeg.len() / 2].to_vec();
    let tallies: Arc<Vec<Tally>> =
        Arc::new((0..FAILURES.len()).map(|_| Tally::default()).collect());
    let wrong = Arc::new(AtomicUsize::new(0));

    let handles: Vec<_> = (0..threads)
        .map(|t| {
            let (tallies, wrong) = (tallies.clone(), wrong.clone());
            let (png, jpeg, truncated_png, truncated_jpeg) = (
                i.png.clone(),
                i.jpeg.clone(),
                truncated_png.clone(),
                truncated_jpeg.clone(),
            );
            std::thread::spawn(move || {
                let mut state = 0x9e37_79b9_7f4a_7c15u64 ^ (t as u64 * 7919);
                for _ in 0..rounds {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    let kind = (state % 6) as usize;
                    let result = match kind {
                        0 => Sharp::from_bytes(vec![1u8; 4000]).to_vec(),
                        1 => Sharp::from_bytes(truncated_png.clone()).jpeg().to_vec(),
                        2 => Sharp::from_bytes(truncated_jpeg.clone()).png().to_vec(),
                        3 => Sharp::from_bytes(b"\x89PNG\r\n\x1a\n\0\0".to_vec()).to_vec(),
                        4 => Sharp::from_bytes(jpeg.clone())
                            .resize(80, 60)
                            .webp()
                            .to_vec(),
                        _ => Sharp::from_bytes(png.clone())
                            .resize(80, 60)
                            .fit(Fit::Contain)
                            .jpeg()
                            .to_vec(),
                    };
                    if kind >= 4 {
                        // A pipeline that should succeed must succeed with the right pixels,
                        // whatever is failing next to it.
                        match result {
                            Ok(bytes) if hash_of(&bytes) == expected_ok[kind - 4] => {}
                            other => {
                                eprintln!(
                                    "success case {kind} came back as {:?}",
                                    other.map(|b| b.len())
                                );
                                wrong.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                        continue;
                    }
                    let (_, operation, text) = FAILURES[kind];
                    let tally = &tallies[kind];
                    tally.runs.fetch_add(1, Ordering::SeqCst);
                    match result {
                        Err(SharpError::Vips {
                            operation: blamed,
                            message,
                        }) => {
                            if blamed != operation {
                                eprintln!("{kind}: blamed {blamed}, expected {operation}");
                                wrong.fetch_add(1, Ordering::SeqCst);
                            }
                            assert!(!message.trim().is_empty(), "an error with no text at all");
                            assert!(
                                !message.contains("threadpool completed"),
                                "a routine log line was reported as the error: {message}"
                            );
                            if message.contains(text) {
                                tally.right_message.fetch_add(1, Ordering::SeqCst);
                            } else if message.contains("no details") {
                                tally.no_details.fetch_add(1, Ordering::SeqCst);
                            } else {
                                tally.other_text.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                        other => {
                            eprintln!(
                                "failing case {kind} came back as {:?}",
                                other.map(|b| b.len())
                            );
                            wrong.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }

    assert_eq!(
        wrong.load(Ordering::SeqCst),
        0,
        "a pipeline succeeded when it should fail, failed when it should succeed, or blamed the wrong operation"
    );
    let (mut failures, mut corrupted) = (0, 0);
    for (index, (name, _, _)) in FAILURES.iter().enumerate() {
        let tally = &tallies[index];
        let runs = tally.runs.load(Ordering::SeqCst);
        let right = tally.right_message.load(Ordering::SeqCst);
        report!(
            "{threads} threads, {name}: {runs} failures, {right} with their own text, {} said \"no details\", {} had other text",
            tally.no_details.load(Ordering::SeqCst),
            tally.other_text.load(Ordering::SeqCst)
        );
        failures += runs;
        corrupted += runs - right;
    }
    report!(
        "{threads} threads: {corrupted} of {failures} failure messages were missing or not their own ({:.1}%)",
        100.0 * corrupted as f64 / failures.max(1) as f64
    );
    (failures, corrupted)
}

isolated! {
    fn failures_and_successes_are_never_confused_under_concurrency() {
        let (failures, _corrupted) = hammer_error_buffer(8, 500);
        assert!(failures > 1000, "the mix should contain plenty of failures");
    }
}

isolated! {
    fn a_single_thread_always_gets_its_own_error_text() {
        let (failures, corrupted) = hammer_error_buffer(1, 300);
        assert!(failures > 100);
        assert_eq!(corrupted, 0);
    }
}

isolated! {
    fn successful_pipelines_leave_the_libvips_error_buffer_empty() {
        take_vips_error_buffer();
        for case in every_path().iter().filter(|case| !case.fails) {
            (case.run)().unwrap();
            let residue = take_vips_error_buffer();
            assert_eq!(residue, "", "{} left text in the error buffer, which a later failure would report as its own", case.name);
        }
    }
}

isolated! {
    /// A successful pipeline can leave text behind, such as damage it was told to
    /// tolerate, which must not end up in an unrelated pipeline's error.
    fn tolerated_damage_does_not_appear_in_a_later_error() {
        let mut tiff = std::fs::read(fixture("rgb.tiff")).unwrap();
        tiff.truncate(tiff.len() / 2);
        Sharp::from_bytes(tiff).fail_on(FailOn::None).png().to_vec().unwrap();
        assert_eq!(take_vips_error_buffer(), "");
    }
}

isolated! {
    fn a_failure_after_many_failures_reports_only_its_own_text() {
        for case in every_path().iter().filter(|case| case.fails) {
            let _ = (case.run)();
        }
        let message = match Sharp::from_bytes(vec![1u8; 4000]).to_vec() {
            Err(SharpError::Vips { message, .. }) => message,
            other => panic!("{other:?}"),
        };
        assert_eq!(message, "VipsForeignLoad: source is not in a known format");
    }
}

isolated! {
    /// With 8 threads about a quarter to a third of the failures lose their text
    /// or show another pipeline's (measured: 9% with 2 threads, 24% with 4, 33% with 8).
    #[ignore = "LIMITATION: libvips' error buffer is process-wide, so concurrent failures steal each other's message text"]
    fn concurrent_failures_each_report_their_own_error_text() {
        let (failures, corrupted) = hammer_error_buffer(8, 500);
        assert_eq!(corrupted, 0, "{corrupted} of {failures} failures had missing or foreign text");
    }
}

// ---------------------------------------------------------------------------
// Threads
// ---------------------------------------------------------------------------

isolated! {
    fn short_lived_and_reused_threads_all_run_pipelines_correctly() {
        set_max_pipelines(6);
        set_concurrency(2).unwrap();
        let jobs = Arc::new(varied_jobs());
        let solo: Arc<Vec<u64>> = Arc::new(jobs.iter().map(|(_, job)| hash_of(&job.clone().to_vec().unwrap())).collect());

        // Changes libvips' thread count while pipelines run.
        let stop = Arc::new(AtomicBool::new(false));
        let tuner = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut n = 0;
                while !stop.load(Ordering::SeqCst) {
                    set_concurrency(1 + n % 4).unwrap();
                    n += 1;
                    std::thread::sleep(Duration::from_millis(2));
                }
            })
        };

        // Each thread lives for two pipelines, so `vips_thread_shutdown` runs on
        // a thread, which then runs another pipeline.
        let mut handles = Vec::new();
        for t in 0..150 {
            let (jobs, solo) = (jobs.clone(), solo.clone());
            handles.push(std::thread::spawn(move || {
                for k in 0..2 {
                    let index = (t * 3 + k * 11) % jobs.len();
                    assert_eq!(hash_of(&jobs[index].1.clone().to_vec().unwrap()), solo[index], "{}", jobs[index].0);
                }
            }));
            if handles.len() >= 12 {
                handles.remove(0).join().unwrap();
            }
        }
        for handle in handles {
            handle.join().unwrap();
        }
        // One long-lived thread running one pipeline after another.
        for k in 0..60 {
            let index = k % jobs.len();
            assert_eq!(hash_of(&jobs[index].1.clone().to_vec().unwrap()), solo[index], "{}", jobs[index].0);
        }
        stop.store(true, Ordering::SeqCst);
        tuner.join().unwrap();
    }
}

#[test]
fn many_threads_racing_to_initialise_libvips_in_a_fresh_process_all_succeed() {
    const MARKER: &str = "SHARP_STRESS_FIRST_USE";
    if std::env::var_os(MARKER).is_some() {
        // This is the child: nothing has touched libvips yet.
        let barrier = Arc::new(Barrier::new(24));
        let outputs: Vec<_> = (0..24)
            .map(|t| {
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    match t % 4 {
                        0 => set_concurrency(2).map(|_| Vec::new()),
                        1 => Sharp::from_bytes(solid_png(8, 8))
                            .metadata()
                            .map(|_| Vec::new()),
                        _ => Sharp::from_bytes(solid_png(32, 32))
                            .resize_width(8)
                            .png()
                            .to_vec(),
                    }
                })
            })
            .collect();
        let results: Vec<_> = outputs
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        let reference = Sharp::from_bytes(solid_png(32, 32))
            .resize_width(8)
            .png()
            .to_vec()
            .unwrap();
        for (t, result) in results.into_iter().enumerate() {
            let bytes = result.unwrap_or_else(|error| panic!("thread {t}: {error}"));
            if t % 4 >= 2 {
                assert_eq!(bytes, reference);
            }
        }
        return;
    }
    // A race at start-up can only be seen from a fresh process each time.
    for attempt in 0..12 {
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "many_threads_racing_to_initialise_libvips_in_a_fresh_process_all_succeed",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(MARKER, "1")
            .env("VIPS_WARNING", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "attempt {attempt}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

// ---------------------------------------------------------------------------
// set_max_pipelines
// ---------------------------------------------------------------------------

isolated! {
    fn changing_the_limit_during_load_never_loses_or_hangs_a_pipeline() {
        let jobs = Arc::new(varied_jobs());
        let solo: Arc<Vec<u64>> = Arc::new(jobs.iter().map(|(_, job)| hash_of(&job.clone().to_vec().unwrap())).collect());
        let stop = Arc::new(AtomicBool::new(false));
        let changers: Vec<_> = (0..3)
            .map(|c| {
                let stop = stop.clone();
                std::thread::spawn(move || {
                    let mut state = 88172645463325252u64 + c;
                    while !stop.load(Ordering::SeqCst) {
                        state ^= state << 13;
                        state ^= state >> 7;
                        state ^= state << 17;
                        set_max_pipelines((state % 9) as usize); // includes 0, which means 1
                    }
                })
            })
            .collect();
        within("sync pipelines under a changing limit", 90, {
            let (jobs, solo) = (jobs.clone(), solo.clone());
            move || {
                let workers: Vec<_> = (0..16)
                    .map(|t| {
                        let (jobs, solo) = (jobs.clone(), solo.clone());
                        std::thread::spawn(move || {
                            for k in 0..20 {
                                let index = (t * 13 + k) % jobs.len();
                                assert_eq!(hash_of(&jobs[index].1.clone().to_vec().unwrap()), solo[index]);
                            }
                        })
                    })
                    .collect();
                for worker in workers {
                    worker.join().unwrap();
                }
            }
        });
        stop.store(true, Ordering::SeqCst);
        for changer in changers {
            changer.join().unwrap();
        }
        // Zero is treated as one, not as "nothing may run".
        set_max_pipelines(0);
        within("a pipeline at limit 0", 30, || Sharp::from_bytes(solid_png(40, 40)).resize_width(8).png().to_vec().unwrap());
        // After the dust settles, the limit still limits and still lets work through.
        set_max_pipelines(1);
        within("pipelines at limit 1", 30, || {
            let workers: Vec<_> = (0..6).map(|_| std::thread::spawn(|| Sharp::from_bytes(solid_png(40, 40)).resize_width(8).png().to_vec().unwrap())).collect();
            for worker in workers {
                worker.join().unwrap();
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Async: cancellation, shutdown, mixing with sync callers
// ---------------------------------------------------------------------------

isolated! {
    fn cancelling_queued_and_running_async_pipelines_leaves_later_ones_able_to_run() {
        set_max_pipelines(2);
        let rt = runtime(8);
        let holds: Vec<Hold> = (0..2).map(|_| Hold::new()).collect();
        within("cancelling async pipelines", 90, move || {
            rt.block_on(async {
                for round in 0..2 {
                    // Two pipelines occupy both slots, then a crowd queues behind them.
                    let running: Vec<_> = holds.iter().map(|hold| tokio::spawn(hold.pipeline().to_vec_async())).collect();
                    settle().await;
                    let queued: Vec<_> = (0..120).map(|_| tokio::spawn(Sharp::from_bytes(solid_png(32, 32)).resize_width(8).png().to_vec_async())).collect();
                    for _ in 0..20 {
                        tokio::task::yield_now().await;
                    }
                    // Drop every queued future, then the running ones, while their work goes on.
                    for task in &queued {
                        task.abort();
                    }
                    for task in &running {
                        task.abort();
                    }
                    for task in queued {
                        assert!(task.await.unwrap_err().is_cancelled());
                    }
                    for task in running {
                        let _ = task.await;
                    }
                    // Whatever was cancelled, new requests must still get through.
                    let fresh: Vec<_> = (0..12).map(|_| tokio::spawn(Sharp::from_bytes(solid_png(32, 32)).resize_width(8).png().to_vec_async())).collect();
                    for task in fresh {
                        task.await.unwrap().unwrap_or_else(|e| panic!("round {round}: {e}"));
                    }
                }
            });
        });
    }
}

isolated! {
    fn a_sync_call_inside_a_runtime_does_not_deadlock_with_an_async_pipeline_holding_the_only_slot() {
        set_max_pipelines(1);
        let rt = runtime(4);
        let hold = Arc::new(Hold::new());
        within("sync call beside an async pipeline at limit 1", 60, move || {
            rt.block_on(async {
                let async_pipeline = tokio::spawn(hold.pipeline().to_vec_async());
                settle().await;
                // Blocks this runtime thread on the pipeline gate until the slot frees.
                let sync_output = Sharp::from_bytes(solid_png(32, 32)).resize_width(8).png().to_vec().unwrap();
                assert!(!sync_output.is_empty());
                async_pipeline.await.unwrap().unwrap();
            });
        });
    }
}

isolated! {
    fn dropping_a_runtime_with_pipelines_in_flight_does_not_hang_or_strand_slots() {
        set_max_pipelines(2);
        for _ in 0..4 {
            let rt = runtime(6);
            rt.block_on(async {
                let tasks: Vec<_> = (0..16).map(|_| tokio::spawn(Sharp::from_path(fixture("orientation-6.jpg")).auto_orient().resize_width(8).png().to_vec_async())).collect();
                for _ in 0..10 {
                    tokio::task::yield_now().await;
                }
                drop(tasks); // detached; they keep running
            });
            // Waits for blocking work that has already started.
            rt.shutdown_timeout(Duration::from_secs(30));
        }
        // The slots must all be back: a fresh runtime, two runtimes at once, and plain threads all work.
        within("pipelines after runtime shutdowns", 60, || {
            let threads: Vec<_> = (0..3)
                .map(|_| {
                    std::thread::spawn(move || {
                        let rt = runtime(4);
                        rt.block_on(async {
                            let tasks: Vec<_> = (0..20).map(|_| tokio::spawn(Sharp::from_bytes(solid_png(40, 40)).resize_width(8).png().to_vec_async())).collect();
                            for task in tasks {
                                task.await.unwrap().unwrap();
                            }
                        });
                        Sharp::from_bytes(solid_png(40, 40)).resize_width(8).png().to_vec().unwrap();
                    })
                })
                .collect();
            for thread in threads {
                thread.join().unwrap();
            }
        });
    }
}

isolated! {
    /// Lowering the limit while pipelines are running makes `forget_permits` forget
    /// fewer permits than asked, because the rest are in use. The async gate then
    /// stays larger than the limit for good, so a burst of requests no longer waits
    /// without a thread: each one takes a blocking thread and parks on the sync gate.
    fn async_gate_matches_the_limit_after_lowering_it_under_load() {
        set_max_pipelines(2);
        // Two blocking threads: one for the running pipeline, one that must stay free.
        let rt = runtime(2);
        let (first, second, held) = (Hold::long(), Hold::long(), Hold::long());
        let starved = within("async gate after lowering under load", 60, move || {
            rt.block_on(async {
                let busy = [tokio::spawn(first.pipeline().to_vec_async()), tokio::spawn(second.pipeline().to_vec_async())];
                settle().await;
                set_max_pipelines(1); // both permits are in use, so only the sync gate shrinks
                for task in busy {
                    task.await.unwrap().unwrap();
                }

                // Limit 1: one pipeline runs, and the next must queue without using a thread.
                let running = tokio::spawn(held.pipeline().to_vec_async());
                settle().await;
                let queued = tokio::spawn(Sharp::from_bytes(solid_png(32, 32)).resize_width(8).png().to_vec_async());
                settle().await;
                let free = application_job_runs_within(700).await;
                running.await.unwrap().unwrap();
                queued.await.unwrap().unwrap();
                !free
            })
        });
        assert!(!starved, "a queued async pipeline is holding a blocking thread, so the application's own spawn_blocking work cannot run");
    }
}

isolated! {
    /// Dropping a `to_vec_async` future releases its async slot at once, but the
    /// blocking work it started keeps running and keeps its place in the sync
    /// gate. The freed slot lets the next request in, which parks a blocking thread.
    fn aborting_a_running_async_pipeline_keeps_its_slot_until_the_work_ends() {
        set_max_pipelines(1);
        let rt = runtime(2);
        let held = Hold::long();
        let starved = within("abort of a running async pipeline", 60, move || {
            rt.block_on(async {
                let running = tokio::spawn(held.pipeline().to_vec_async());
                settle().await;
                running.abort();
                let _ = running.await;
                let next = tokio::spawn(Sharp::from_bytes(solid_png(32, 32)).resize_width(8).png().to_vec_async());
                settle().await;
                let free = application_job_runs_within(700).await;
                next.await.unwrap().unwrap();
                !free
            })
        });
        assert!(!starved, "the next request took a blocking thread while the aborted pipeline was still running");
    }
}

isolated! {
    /// `Sharp::timeout` aborts a slow pipeline quickly, returns `SharpError::TimedOut`,
    /// leaves libvips' error buffer empty, and leaks zero libvips objects or pixel buffers.
    fn timeout_aborts_slow_pipeline_quickly_without_leaks() {
        set_concurrency(2).unwrap();
        let run_timed_out = || {
            let start = Instant::now();
            let err = Sharp::from_bytes(solid_png(64, 64))
                .resize(4000, 4000)
                .blur(40.0)
                .timeout(Duration::from_millis(25))
                .png()
                .to_vec();
            let elapsed = start.elapsed();
            assert!(
                matches!(err, Err(SharpError::TimedOut)),
                "expected TimedOut, got {err:?} after {elapsed:?}"
            );
            assert!(
                elapsed < Duration::from_secs(2),
                "timeout took too long to abort: {elapsed:?}"
            );
            assert_eq!(
                take_vips_error_buffer(),
                "",
                "timed-out pipeline left text in libvips error buffer"
            );
        };

        // One round first so libvips initializes its worker pool and any lazy
        // blur/conv buffers before we snapshot the baseline.
        run_timed_out();
        let objects = live_objects();
        let (allocations, bytes) = wait_for_tracked_allocs();

        for _ in 0..5 {
            run_timed_out();
        }

        // Flush libvips' worker threadpool with a tiny normal pipeline and allow
        // any aborted sink background thread to finish unwinding its buffers.
        let _ = Sharp::from_bytes(solid_png(16, 16))
            .resize(8, 8)
            .png()
            .to_vec()
            .unwrap();

        assert_eq!(live_objects(), objects, "libvips objects leaked after timeout");
        let (allocations_after, bytes_after) = wait_for_tracked_allocs();
        assert_eq!(
            (allocations_after, bytes_after),
            (allocations, bytes),
            "libvips pixel buffers leaked after timeout"
        );
    }
}

isolated! {
    /// Dropping a running `to_vec_async` future signals `libvips` to abort so the
    /// single pipeline slot is released much faster than waiting for full completion.
    fn dropping_a_running_async_future_cancels_libvips_quickly() {
        set_max_pipelines(1);
        set_concurrency(2).unwrap();
        let rt = runtime(4);

        // Measure how long the heavy pipeline takes without cancellation.
        let heavy = || {
            Sharp::from_bytes(solid_png(64, 64))
                .resize(4000, 4000)
                .blur(35.0)
                .png()
        };
        let baseline_start = Instant::now();
        heavy().to_vec().unwrap();
        let baseline = baseline_start.elapsed();
        report!("heavy pipeline baseline: {baseline:?}");

        let objects = live_objects();
        let elapsed = within("async future drop cancellation", 60, move || {
            rt.block_on(async {
                let running = tokio::spawn(heavy().to_vec_async());
                sleep(60).await;
                let cancel_start = Instant::now();
                running.abort();
                let _ = running.await;
                // Because max_pipelines is 1, this pipeline can only run after the
                // aborted pipeline exits libvips and releases its slot.
                Sharp::from_bytes(solid_png(32, 32))
                    .resize_width(8)
                    .png()
                    .to_vec_async()
                    .await
                    .unwrap();
                cancel_start.elapsed()
            })
        });
        report!("slot released and next pipeline finished after abort in {elapsed:?} (baseline {baseline:?})");
        assert!(
            elapsed < baseline / 2 + Duration::from_millis(250),
            "cancelled pipeline did not abort faster than baseline: {elapsed:?} vs {baseline:?}"
        );
        assert_eq!(live_objects(), objects, "libvips objects leaked after async cancel");
    }
}

isolated! {
    /// `StreamIo`, `UnsupportedInput`, and `metadata()` on damaged headers must
    /// leave the process-wide libvips error buffer empty so later failures never
    /// inherit stale error text.
    fn stream_io_and_metadata_leave_libvips_error_buffer_empty() {
        use std::io::{self, Read, Write};

        struct FailImmediately;
        impl Read for FailImmediately {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "boom"))
            }
        }
        struct FailWrite;
        impl Write for FailWrite {
            fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "boom"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        struct FailFlush;
        impl Write for FailFlush {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Err(io::Error::new(io::ErrorKind::WriteZero, "flush boom"))
            }
        }

        let _ = Sharp::from_bytes(solid_png(8, 8)).metadata().unwrap();
        take_vips_error_buffer();
        let objects = live_objects();

        let err = Sharp::from_reader(FailImmediately).png().to_vec();
        assert!(matches!(err, Err(SharpError::StreamIo(_))), "{err:?}");
        assert_eq!(take_vips_error_buffer(), "", "from_reader StreamIo polluted error buffer");

        let err = Sharp::from_bytes(solid_png(16, 16)).png().to_writer(FailWrite);
        assert!(matches!(err, Err(SharpError::StreamIo(_))), "{err:?}");
        assert_eq!(take_vips_error_buffer(), "", "to_writer write StreamIo polluted error buffer");

        let err = Sharp::from_bytes(solid_png(16, 16)).png().to_writer(FailFlush);
        assert!(matches!(err, Err(SharpError::StreamIo(_))), "{err:?}");
        assert_eq!(take_vips_error_buffer(), "", "to_writer flush StreamIo polluted error buffer");

        let err = Sharp::from_bytes(svg()).png().to_vec();
        assert!(matches!(err, Err(SharpError::UnsupportedInput { .. })), "{err:?}");
        assert_eq!(take_vips_error_buffer(), "", "UnsupportedInput polluted error buffer");

        let mut truncated_jpeg = inputs().jpeg.clone();
        truncated_jpeg.truncate(truncated_jpeg.len() / 2);
        let _ = Sharp::from_bytes(truncated_jpeg).metadata();
        assert_eq!(take_vips_error_buffer(), "", "metadata polluted error buffer");

        assert_eq!(live_objects(), objects, "libvips objects leaked");
    }
}

isolated! {
    /// `to_writer` timeout aborts `VipsTargetCustom` cleanly with zero object or buffer leaks.
    fn to_writer_timeout_aborts_cleanly_without_leaks() {
        set_concurrency(2).unwrap();
        let run_once = || {
            let mut out = Vec::new();
            let err = Sharp::from_bytes(solid_png(64, 64))
                .resize(4000, 4000)
                .blur(40.0)
                .timeout(Duration::from_millis(25))
                .png()
                .to_writer(&mut out);
            assert!(matches!(err, Err(SharpError::TimedOut)), "{err:?}");
            assert_eq!(take_vips_error_buffer(), "");
        };

        run_once();
        let objects = live_objects();
        let (allocations, bytes) = wait_for_tracked_allocs();
        for _ in 0..4 {
            run_once();
        }
        let _ = Sharp::from_bytes(solid_png(16, 16))
            .resize(8, 8)
            .png()
            .to_vec()
            .unwrap();
        assert_eq!(live_objects(), objects, "libvips objects leaked after to_writer timeout");
        assert_eq!(
            wait_for_tracked_allocs(),
            (allocations, bytes),
            "libvips pixel buffers leaked after to_writer timeout"
        );
    }
}

isolated! {
    /// Cancelling or timing out a stalled `AsyncReadBridge` / `AsyncWriteBridge`
    /// (`Poll::Pending`) wakes immediately and does not strand permits, blocking
    /// threads, or libvips objects.
    fn stalled_async_reader_and_writer_release_slots_and_drop_on_cancel_or_timeout() {
        use std::pin::Pin;
        use std::task::{Context, Poll};
        use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

        struct StalledReader {
            header: Vec<u8>,
            pos: usize,
            dropped: Arc<AtomicBool>,
        }
        impl AsyncRead for StalledReader {
            fn poll_read(
                mut self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
                buf: &mut ReadBuf<'_>,
            ) -> Poll<std::io::Result<()>> {
                if self.pos < self.header.len() {
                    let n = (self.header.len() - self.pos).min(buf.remaining());
                    buf.put_slice(&self.header[self.pos..self.pos + n]);
                    self.pos += n;
                    return Poll::Ready(Ok(()));
                }
                Poll::Pending
            }
        }
        impl Drop for StalledReader {
            fn drop(&mut self) {
                self.dropped.store(true, Ordering::SeqCst);
            }
        }

        struct StalledWriter {
            dropped: Arc<AtomicBool>,
        }
        impl AsyncWrite for StalledWriter {
            fn poll_write(
                self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
                _buf: &[u8],
            ) -> Poll<std::io::Result<usize>> {
                Poll::Pending
            }
            fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
                Poll::Pending
            }
            fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
                Poll::Pending
            }
        }
        impl Drop for StalledWriter {
            fn drop(&mut self) {
                self.dropped.store(true, Ordering::SeqCst);
            }
        }

        set_max_pipelines(1);
        set_concurrency(1).unwrap();
        // Warm up libvips before snapshotting live objects.
        let _ = Sharp::from_bytes(solid_png(16, 16)).png().to_vec().unwrap();
        let objects = live_objects();
        let rt = runtime(2);

        within("stalled async reader/writer cancellation", 15, move || {
            rt.block_on(async {
                // 1. Stalled reader timed out via Sharp::timeout.
                let dropped = Arc::new(AtomicBool::new(false));
                let err = Sharp::from_async_reader(StalledReader {
                    header: solid_png(32, 32)[..16].to_vec(),
                    pos: 0,
                    dropped: Arc::clone(&dropped),
                })
                .timeout(Duration::from_millis(40))
                .png()
                .to_vec_async()
                .await;
                assert!(matches!(err, Err(SharpError::TimedOut)), "{err:?}");
                assert!(dropped.load(Ordering::SeqCst), "timed-out reader was not dropped");

                // 2. Stalled reader cancelled via future abort (to_vec_async & metadata_async).
                let dropped = Arc::new(AtomicBool::new(false));
                let task = tokio::spawn(
                    Sharp::from_async_reader(StalledReader {
                        header: Vec::new(),
                        pos: 0,
                        dropped: Arc::clone(&dropped),
                    })
                    .png()
                    .to_vec_async(),
                );
                sleep(40).await;
                task.abort();
                let _ = task.await;
                // Next single-slot request must finish promptly, proving slot was freed.
                let ok = Sharp::from_bytes(solid_png(16, 16))
                    .png()
                    .to_vec_async()
                    .await;
                assert!(ok.is_ok(), "{ok:?}");
                assert!(dropped.load(Ordering::SeqCst), "cancelled reader was not dropped");

                let meta_dropped = Arc::new(AtomicBool::new(false));
                let meta_dropped_flag = Arc::clone(&meta_dropped);
                let meta_task = tokio::spawn(async move {
                    Sharp::from_async_reader(StalledReader {
                        header: Vec::new(),
                        pos: 0,
                        dropped: meta_dropped_flag,
                    })
                    .metadata_async()
                    .await
                });
                sleep(40).await;
                meta_task.abort();
                let _ = meta_task.await;
                let ok = Sharp::from_bytes(solid_png(16, 16))
                    .png()
                    .to_vec_async()
                    .await;
                assert!(ok.is_ok(), "{ok:?}");
                assert!(meta_dropped.load(Ordering::SeqCst), "cancelled metadata reader was not dropped");

                // 3. Stalled writer timed out via Sharp::timeout (large enough to flush mid-encode).
                let w_dropped = Arc::new(AtomicBool::new(false));
                let w_err = Sharp::from_bytes(noise_png(128))
                    .timeout(Duration::from_millis(40))
                    .png()
                    .to_async_writer(StalledWriter {
                        dropped: Arc::clone(&w_dropped),
                    })
                    .await;
                assert!(matches!(w_err, Err(SharpError::TimedOut)), "{w_err:?}");
                assert!(w_dropped.load(Ordering::SeqCst), "timed-out writer was not dropped");

                // 4. Stalled writer cancelled via future abort.
                let w_dropped = Arc::new(AtomicBool::new(false));
                let w_task = tokio::spawn(
                    Sharp::from_bytes(noise_png(128))
                        .png()
                        .to_async_writer(StalledWriter {
                            dropped: Arc::clone(&w_dropped),
                        }),
                );
                sleep(40).await;
                w_task.abort();
                let _ = w_task.await;
                let ok = Sharp::from_bytes(solid_png(16, 16))
                    .png()
                    .to_vec_async()
                    .await;
                assert!(ok.is_ok(), "{ok:?}");
                assert!(w_dropped.load(Ordering::SeqCst), "cancelled writer was not dropped");
            });
        });

        assert_eq!(take_vips_error_buffer(), "");
        assert_eq!(live_objects(), objects, "libvips objects leaked after stalled async cancel/timeout");
        assert_eq!(wait_for_tracked_allocs(), (0, 0), "pixel buffers leaked");
    }
}

// ---------------------------------------------------------------------------
// Failing pipelines reported as succeeding
// ---------------------------------------------------------------------------

isolated! {
    /// libvips reports "read gave 1 warnings" for a JPEG damaged mid-file, which
    /// `fail_on=warning` (the default) is meant to turn into an error. It does when
    /// the whole image is decoded, but not when the JPEG loader is asked to
    /// shrink-on-load (`shrink=8`): the pipeline then succeeds with a damaged picture.
    #[ignore = "LIMITATION: Node's sharp behaves identically on these bytes; fail_on=warning is not enforced on the shrink-on-load JPEG path, so a damaged JPEG is accepted"]
    fn a_damaged_jpeg_fails_under_fail_on_warning_even_when_decoded_at_reduced_size() {
        let jpeg = &inputs().jpeg;
        let damaged = flip_bytes(jpeg.clone(), jpeg.len() / 3, 200);
        let full_size = Sharp::from_bytes(damaged.clone()).png().to_vec();
        assert!(full_size.is_err(), "precondition: decoding at full size must reject this input");
        for resize in [(50, 50), (75, 50), (300, 200)] {
            let reduced = Sharp::from_bytes(damaged.clone()).resize(resize.0, resize.1).jpeg().to_vec();
            assert!(reduced.is_err(), "resize{resize:?}: damaged input was accepted");
        }
        // The setting still works the other way round.
        assert!(Sharp::from_bytes(damaged).fail_on(FailOn::None).resize(50, 50).jpeg().to_vec().is_ok());
    }
}
