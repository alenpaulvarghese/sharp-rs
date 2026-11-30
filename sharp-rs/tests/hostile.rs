//! Hostile-input tests: what a service that decodes untrusted uploads must survive.
//!
//! A crash in libvips (C) takes down the whole process, so anything that could
//! abort, overflow a stack, hang or balloon runs in a child process: the test
//! executable re-invokes itself (see [`hostile_child_entry`]), and the parent
//! classifies the outcome as returned `Ok`, returned `Err`, killed by a signal,
//! timed out, or over its memory budget.
//!
//! Layout:
//! - Tests that pass today pin behaviour that must never regress.
//! - `#[ignore = "BUG: ..."]` tests each reproduce a defect that exists today.
//!   Un-ignore one after fixing it. Each has a comment saying what Node's sharp
//!   does in the same case.
//! - `#[ignore = "exhaustive"]` sweeps try every byte; run them with
//!   `cargo test -p sharp-rs --test hostile -- --ignored exhaustive`.
//!
//! Seed images live in `tests/hostile/seeds`; `tests/hostile/generate.cjs` makes them.
#![cfg(unix)]

mod common;

use common::{decode_png, png_bomb, solid_png, temp_path};
use sharp_rs::{Angle, Color, FailOn, Fit, Sharp, SharpError};
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Seeds and input forgery
// ---------------------------------------------------------------------------

macro_rules! seeds {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("hostile/seeds/", $name)) as &[u8])),*]
    };
}

const SEEDS: &[(&str, &[u8])] = seeds![
    "baseline.jpg",
    "progressive.jpg",
    "orientation-6.jpg",
    "cmyk.jpg",
    "plain.png",
    "interlaced.png",
    "alpha.png",
    "rgb16.png",
    "icc-profile.png",
    "icc-profile.jpg",
    "lossy.webp",
    "lossless.webp",
    "animated.webp",
    "image.avif",
    "plain.gif",
    "animated.gif",
    "plain.tif",
    "multipage.tif",
    "plain.svg",
];

fn seed(name: &str) -> Vec<u8> {
    SEEDS
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("no seed {name}"))
        .1
        .to_vec()
}

fn find(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
        .unwrap_or_else(|| panic!("{needle:?} not found"))
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A PNG header claiming any size, bit depth and colour type, with no pixel data.
fn png_claiming(width: u32, height: u32, depth: u8, color_type: u8) -> Vec<u8> {
    fn chunk(name: &[u8], data: &[u8]) -> Vec<u8> {
        let mut body = name.to_vec();
        body.extend(data);
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        out.extend(&body);
        out.extend(crc32(&body).to_be_bytes());
        out
    }
    let mut header = width.to_be_bytes().to_vec();
    header.extend(height.to_be_bytes());
    header.extend([depth, color_type, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(chunk(b"IHDR", &header));
    png.extend(chunk(
        b"IDAT",
        &[
            0x78, 0x01, 0x01, 0x00, 0x00, 0xff, 0xff, 0x00, 0x00, 0x00, 0x01,
        ],
    ));
    png.extend(chunk(b"IEND", &[]));
    png
}

/// Rewrites the dimensions in a JPEG's start-of-frame marker.
fn jpeg_claiming(mut jpeg: Vec<u8>, width: u16, height: u16) -> Vec<u8> {
    let mut pos = 2;
    while pos + 4 <= jpeg.len() {
        assert_eq!(jpeg[pos], 0xff, "lost the marker stream");
        let marker = jpeg[pos + 1];
        let length = u16::from_be_bytes([jpeg[pos + 2], jpeg[pos + 3]]) as usize;
        if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            jpeg[pos + 5..pos + 7].copy_from_slice(&height.to_be_bytes());
            jpeg[pos + 7..pos + 9].copy_from_slice(&width.to_be_bytes());
            return jpeg;
        }
        pos += 2 + length;
    }
    panic!("no start-of-frame marker");
}

/// Lossy WebP with the 14-bit size in its VP8 frame header rewritten.
fn webp_lossy_claiming(mut webp: Vec<u8>, width: u16, height: u16) -> Vec<u8> {
    let at = find(&webp, &[0x9d, 0x01, 0x2a]) + 3;
    webp[at..at + 2].copy_from_slice(&width.to_le_bytes());
    webp[at + 2..at + 4].copy_from_slice(&height.to_le_bytes());
    webp
}

/// Lossless WebP with the 14-bit size in its VP8L header rewritten.
fn webp_lossless_claiming(mut webp: Vec<u8>, width: u32, height: u32) -> Vec<u8> {
    let at = find(&webp, b"VP8L") + 8;
    assert_eq!(webp[at], 0x2f);
    let old = u32::from_le_bytes(webp[at + 1..at + 5].try_into().unwrap());
    let size = ((width - 1) & 0x3fff) | (((height - 1) & 0x3fff) << 14) | (old & 0xf000_0000);
    webp[at + 1..at + 5].copy_from_slice(&size.to_le_bytes());
    webp
}

/// Animated WebP with the 24-bit canvas size in its VP8X chunk rewritten.
fn webp_canvas_claiming(mut webp: Vec<u8>, width: u32, height: u32) -> Vec<u8> {
    let at = find(&webp, b"VP8X") + 12;
    webp[at..at + 3].copy_from_slice(&(width - 1).to_le_bytes()[..3]);
    webp[at + 3..at + 6].copy_from_slice(&(height - 1).to_le_bytes()[..3]);
    webp
}

/// GIF with the logical screen size rewritten.
fn gif_claiming(mut gif: Vec<u8>, width: u16, height: u16) -> Vec<u8> {
    gif[6..8].copy_from_slice(&width.to_le_bytes());
    gif[8..10].copy_from_slice(&height.to_le_bytes());
    gif
}

/// AVIF with the size in its `ispe` (image spatial extents) box rewritten.
fn avif_claiming(mut avif: Vec<u8>, width: u32, height: u32) -> Vec<u8> {
    let at = find(&avif, b"ispe") + 8;
    avif[at..at + 4].copy_from_slice(&width.to_be_bytes());
    avif[at + 4..at + 8].copy_from_slice(&height.to_be_bytes());
    avif
}

/// Sets a tag in the `index`th directory of a little-endian TIFF. Values that
/// don't fit in 16 bits turn the entry into a LONG.
fn tiff_with_tag(mut tiff: Vec<u8>, index: usize, tag: u16, value: u32) -> Vec<u8> {
    assert_eq!(&tiff[..2], b"II");
    let u16_at = |t: &[u8], at: usize| u16::from_le_bytes([t[at], t[at + 1]]) as usize;
    let u32_at =
        |t: &[u8], at: usize| u32::from_le_bytes(t[at..at + 4].try_into().unwrap()) as usize;
    let mut directory = u32_at(&tiff, 4);
    for _ in 0..index {
        let entries = u16_at(&tiff, directory);
        directory = u32_at(&tiff, directory + 2 + 12 * entries);
    }
    for entry in 0..u16_at(&tiff, directory) {
        let at = directory + 2 + 12 * entry;
        if u16_at(&tiff, at) == tag as usize {
            tiff[at + 2..at + 4].copy_from_slice(&4u16.to_le_bytes());
            tiff[at + 4..at + 8].copy_from_slice(&1u32.to_le_bytes());
            tiff[at + 8..at + 12].copy_from_slice(&value.to_le_bytes());
            return tiff;
        }
    }
    panic!("tag {tag} not in directory {index}");
}

const TIFF_WIDTH: u16 = 256;
const TIFF_HEIGHT: u16 = 257;

fn tiff_claiming(tiff: Vec<u8>, width: u32, height: u32) -> Vec<u8> {
    tiff_with_tag(
        tiff_with_tag(tiff, 0, TIFF_WIDTH, width),
        0,
        TIFF_HEIGHT,
        height,
    )
}

fn svg(attributes: &str, body: &str) -> Vec<u8> {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" {attributes}>{body}</svg>"#
    )
    .into_bytes()
}

// ---------------------------------------------------------------------------
// Child-process harness
// ---------------------------------------------------------------------------

/// How an attack child ended.
#[derive(Debug, PartialEq)]
enum Termination {
    /// It ran to the end and exited with status 0.
    Clean,
    /// Killed by a signal: a native crash or abort.
    Signal(i32),
    /// Exited with this non-zero status.
    Exit(i32),
    /// Still running at the deadline, and killed.
    Timeout,
    /// Used more than its memory budget (in MB), and killed.
    OverMemory(u64),
}

#[derive(Debug, Clone)]
struct Verdict {
    ok: bool,
    /// The `SharpError` variant for an `Err`, or the output description for an `Ok`.
    kind: String,
    detail: String,
}

#[derive(Debug)]
struct Case {
    name: String,
    /// `None` if the child died inside this case.
    verdict: Option<Verdict>,
}

struct Outcome {
    cases: Vec<Case>,
    termination: Termination,
    peak_rss_mb: u64,
    stderr: String,
    mismatches: Vec<String>,
    counts: (usize, usize),
    elapsed: Duration,
}

impl Outcome {
    /// The case the child was in when it died, if it did.
    fn dying_case(&self) -> Option<&str> {
        self.cases
            .last()
            .filter(|case| case.verdict.is_none())
            .map(|case| case.name.as_str())
    }

    #[track_caller]
    fn assert_survived(&self) {
        let stderr_tail: String = self
            .stderr
            .lines()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .join(" | ");
        assert_eq!(
            self.termination,
            Termination::Clean,
            "child did not survive; in case {:?} after {:?} ({} MB peak); stderr: {stderr_tail}",
            self.dying_case(),
            self.elapsed,
            self.peak_rss_mb
        );
        assert!(
            self.mismatches.is_empty(),
            "wrong results: {:#?}",
            self.mismatches
        );
        // Guards against a harness fault making every test vacuously pass.
        assert!(!self.cases.is_empty(), "the child reported no cases");
        assert!(
            self.cases.iter().all(|case| case.verdict.is_some()),
            "{:?}",
            self.cases
        );
    }

    #[track_caller]
    fn only(&self) -> &Verdict {
        assert_eq!(self.cases.len(), 1);
        self.cases[0]
            .verdict
            .as_ref()
            .expect("the case produced no verdict")
    }

    #[track_caller]
    fn assert_all_err(&self) {
        self.assert_survived();
        for case in &self.cases {
            let verdict = case.verdict.as_ref().unwrap();
            assert!(
                !verdict.ok,
                "{} was accepted: {}",
                case.name, verdict.detail
            );
        }
    }

    #[track_caller]
    fn assert_all_ok(&self) {
        self.assert_survived();
        for case in &self.cases {
            let verdict = case.verdict.as_ref().unwrap();
            assert!(
                verdict.ok,
                "{} failed: {} {}",
                case.name, verdict.kind, verdict.detail
            );
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Bytes,
    Path,
}

struct Attack {
    kind: Kind,
    /// Display name and input: a file holding the bytes, or the path itself.
    inputs: Vec<(String, OsString)>,
    /// `key=value` options; see [`child`].
    args: Vec<String>,
    timeout: Duration,
    max_rss_mb: u64,
    env: Vec<(String, String)>,
}

impl Attack {
    /// One in-memory input.
    fn bytes(name: &str, bytes: &[u8], args: &[&str]) -> Self {
        Self::many_bytes(vec![(name.to_string(), bytes.to_vec())], args)
    }

    /// Several in-memory inputs, run one after another in one child.
    fn many_bytes(inputs: Vec<(String, Vec<u8>)>, args: &[&str]) -> Self {
        let inputs = inputs
            .into_iter()
            .map(|(name, bytes)| {
                let path = temp_path("input.bin");
                std::fs::write(&path, bytes).unwrap();
                (name, path.into_os_string())
            })
            .collect();
        Self::new(Kind::Bytes, inputs, args)
    }

    fn path(path: impl AsRef<Path>, args: &[&str]) -> Self {
        let path = path.as_ref().as_os_str().to_os_string();
        Self::new(
            Kind::Path,
            vec![(path.to_string_lossy().into_owned(), path)],
            args,
        )
    }

    fn new(kind: Kind, inputs: Vec<(String, OsString)>, args: &[&str]) -> Self {
        Self {
            kind,
            inputs,
            args: args.iter().map(|arg| arg.to_string()).collect(),
            timeout: Duration::from_secs(60),
            max_rss_mb: 1500,
            env: Vec::new(),
        }
    }

    fn timeout(mut self, seconds: u64) -> Self {
        self.timeout = Duration::from_secs(seconds);
        self
    }

    fn max_rss_mb(mut self, megabytes: u64) -> Self {
        self.max_rss_mb = megabytes;
        self
    }

    fn env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.to_string(), value.to_string()));
        self
    }

    fn run(self) -> Outcome {
        let outcome = self.run_child();
        if matches!(self.kind, Kind::Bytes) {
            // These can be tens of megabytes, and the temp directory isn't cleaned up.
            for (_, file) in &self.inputs {
                let _ = std::fs::remove_file(file);
            }
        }
        outcome
    }

    fn run_child(&self) -> Outcome {
        spawn_child(self, |command| {
            command.env(
                "HOSTILE_KIND",
                if matches!(self.kind, Kind::Bytes) {
                    "bytes"
                } else {
                    "path"
                },
            );
            let mut files = Vec::new();
            for (index, (name, input)) in self.inputs.iter().enumerate() {
                if index > 0 {
                    files.push(b'\n');
                }
                files.extend(name.replace('\n', " ").as_bytes());
                files.push(b'\t');
                files.extend(input.as_bytes());
            }
            command.env("HOSTILE_FILES", OsString::from_vec(files));
        })
    }
}

fn spawn_child(attack: &Attack, configure: impl FnOnce(&mut Command)) -> Outcome {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "hostile_child_entry",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("HOSTILE_CHILD", "1")
        .env("HOSTILE_ARGS", attack.args.join("\u{1f}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in &attack.env {
        command.env(key, value);
    }
    configure(&mut command);

    let started = Instant::now();
    let mut child = command.spawn().expect("can't start the attack child");
    let pid = child.id();
    let drain = |mut stream: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stream.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let stdout = drain(Box::new(child.stdout.take().unwrap()));
    let stderr = drain(Box::new(child.stderr.take().unwrap()));

    let mut peak_polled_kb = 0;
    let mut forced = None;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        let rss_kb = current_rss_kb(pid);
        peak_polled_kb = peak_polled_kb.max(rss_kb);
        if rss_kb / 1024 > attack.max_rss_mb {
            forced = Some(Termination::OverMemory(rss_kb / 1024));
        } else if started.elapsed() > attack.timeout {
            forced = Some(Termination::Timeout);
        }
        if forced.is_some() {
            let _ = child.kill();
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let (stdout, stderr) = (stdout.join().unwrap(), stderr.join().unwrap());

    let termination = forced.unwrap_or_else(|| match (status.signal(), status.code()) {
        (Some(signal), _) => Termination::Signal(signal),
        (None, Some(0)) => Termination::Clean,
        (None, code) => Termination::Exit(code.unwrap_or(-1)),
    });
    parse_output(
        &stdout,
        &stderr,
        termination,
        peak_polled_kb,
        started.elapsed(),
    )
}

fn parse_output(
    stdout: &str,
    stderr: &str,
    termination: Termination,
    peak_polled_kb: u64,
    elapsed: Duration,
) -> Outcome {
    let mut cases: Vec<Case> = Vec::new();
    let mut mismatches = Vec::new();
    let (mut reported_kb, mut counts) = (0, (0, 0));
    for line in stdout.lines() {
        // The first marker follows libtest's "test name ..." on the same line.
        let Some(at) = line.find("@@") else { continue };
        let line = &line[at + 2..];
        let (tag, rest) = line.split_once(' ').unwrap_or((line, ""));
        match tag {
            "CASE" => cases.push(Case {
                name: rest.to_string(),
                verdict: None,
            }),
            "RESULT" => {
                let mut parts = rest.splitn(3, ' ');
                let ok = parts.next() == Some("ok");
                let kind = parts.next().unwrap_or_default().to_string();
                let detail = parts.next().unwrap_or_default().to_string();
                if let Some(case) = cases.last_mut() {
                    case.verdict = Some(Verdict { ok, kind, detail });
                }
            }
            "MISMATCH" => mismatches.push(rest.to_string()),
            "RSS" => reported_kb = rest.trim().parse().unwrap_or(0),
            "COUNTS" => {
                let (ok, err) = rest.split_once(' ').unwrap_or(("0", "0"));
                counts = (ok.parse().unwrap_or(0), err.parse().unwrap_or(0));
            }
            _ => {}
        }
    }
    Outcome {
        cases,
        termination,
        peak_rss_mb: peak_polled_kb.max(reported_kb) / 1024,
        stderr: stderr.to_string(),
        mismatches,
        counts,
        elapsed,
    }
}

fn current_rss_kb(pid: u32) -> u64 {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        status
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))
            .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse().ok())
            .unwrap_or(0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let output = Command::new("ps")
            .args(["-o", "rss=", "-p", &pid.to_string()])
            .output();
        output
            .ok()
            .and_then(|output| String::from_utf8_lossy(&output.stdout).trim().parse().ok())
            .unwrap_or(0)
    }
}

// ---------------------------------------------------------------------------
// The child side
// ---------------------------------------------------------------------------

/// Does nothing in a normal run. The attack harness starts this same test with
/// `HOSTILE_CHILD` set, and then it carries out the attack described by the
/// environment.
#[test]
fn hostile_child_entry() {
    if std::env::var_os("HOSTILE_CHILD").is_some() {
        child::main();
    }
}

mod child {
    use super::*;

    unsafe extern "C" {
        fn setrlimit(resource: i32, limit: *const [u64; 2]) -> i32;
        fn signal(signal: i32, handler: usize) -> usize;
        fn getrusage(who: i32, usage: *mut [i64; 18]) -> i32;
    }

    const RLIMIT_FSIZE: i32 = 1;
    const SIGXFSZ: i32 = 25;
    const SIG_IGN: usize = 1;

    pub fn main() {
        println!();
        if let Ok(limit) = std::env::var("HOSTILE_FSIZE") {
            let limit: u64 = limit.parse().unwrap();
            // Writes past the limit fail with an error, instead of killing the process.
            unsafe {
                signal(SIGXFSZ, SIG_IGN);
                setrlimit(RLIMIT_FSIZE, &[limit, limit]);
            }
        }
        let args: Vec<String> = std::env::var("HOSTILE_ARGS")
            .unwrap_or_default()
            .split('\u{1f}')
            .filter(|arg| !arg.is_empty())
            .map(str::to_string)
            .collect();
        let options = Options::parse(&args);

        if let Some(sweep) = options.get("sweep") {
            sweep_main(&sweep.to_string(), options.get("exhaustive").is_some());
        } else {
            attack_main(&options);
        }

        // ru_maxrss is in bytes on macOS and kilobytes on Linux.
        let mut usage = [0i64; 18];
        unsafe { getrusage(0, &mut usage) };
        let kb = if cfg!(target_os = "macos") {
            usage[4] / 1024
        } else {
            usage[4]
        };
        println!("@@RSS {kb}");
    }

    struct Options(HashMap<String, String>);

    impl Options {
        fn parse(args: &[String]) -> Self {
            Self(
                args.iter()
                    .map(|arg| match arg.split_once('=') {
                        Some((key, value)) => (key.to_string(), value.to_string()),
                        None => (arg.to_string(), String::new()),
                    })
                    .collect(),
            )
        }

        fn get(&self, key: &str) -> Option<&String> {
            self.0.get(key)
        }
    }

    fn attack_main(options: &Options) {
        let bytes_mode = std::env::var("HOSTILE_KIND").unwrap() == "bytes";
        let files = std::env::var_os("HOSTILE_FILES").unwrap();
        let threads: usize = options.get("threads").map_or(1, |n| n.parse().unwrap());
        let repeat: usize = options.get("repeat").map_or(1, |n| n.parse().unwrap());
        for entry in files.as_bytes().split(|byte| *byte == b'\n') {
            let at = entry.iter().position(|byte| *byte == b'\t').unwrap();
            let name = String::from_utf8_lossy(&entry[..at]).into_owned();
            let input = OsString::from_vec(entry[at + 1..].to_vec());

            println!("@@CASE {name}");
            let sharp = if bytes_mode {
                Sharp::from_bytes(std::fs::read(&input).unwrap()).allow_svg()
            } else {
                Sharp::from_path(PathBuf::from(&input)).allow_svg()
            };
            // The same input on several threads at once, over and over.
            let results: Vec<_> = std::thread::scope(|scope| {
                let handles: Vec<_> = (0..threads)
                    .map(|_| {
                        scope.spawn(|| {
                            let mut last = None;
                            for _ in 0..repeat {
                                last = Some(execute(configure(sharp.clone(), options), options));
                            }
                            last.unwrap()
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| handle.join().unwrap())
                    .collect()
            });
            report(results.into_iter().next().unwrap());
        }
    }

    fn report(result: Result<String, SharpError>) {
        match result {
            Ok(detail) => println!("@@RESULT ok ok {detail}"),
            Err(error) => {
                let kind = match &error {
                    SharpError::InvalidArgument(_) => "InvalidArgument",
                    SharpError::Vips { .. } => "Vips",
                    SharpError::InputTooLarge { .. }
                    | SharpError::InputDimensionsTooLarge { .. } => "InputTooLarge",
                    SharpError::OutputTooLarge { .. } => "OutputTooLarge",
                    SharpError::Io { .. } => "Io",
                    _ => "Other",
                };
                println!(
                    "@@RESULT err {kind} {}",
                    error.to_string().replace('\n', " ")
                );
            }
        }
    }

    /// Applies `key=value` options. `ops=` is a `;`-separated list of
    /// `rotate:90`, `flip`, `flop`, `resize:WxH` and `extract:l,t,w,h`, any of
    /// which can be repeated with `*N`.
    fn configure(mut sharp: Sharp, options: &Options) -> Sharp {
        if let Some(value) = options.get("failon") {
            sharp = sharp.fail_on(match value.as_str() {
                "none" => FailOn::None,
                "truncated" => FailOn::Truncated,
                "error" => FailOn::Error,
                _ => FailOn::Warning,
            });
        }
        if let Some(value) = options.get("limit") {
            sharp = sharp.limit_input_pixels(value.parse().unwrap());
        }
        if let Some(value) = options.get("fit") {
            sharp = sharp.fit(match value.as_str() {
                "cover" => Fit::Cover,
                "contain" => Fit::Contain,
                "fill" => Fit::Fill,
                "inside" => Fit::Inside,
                _ => Fit::Outside,
            });
        }
        if options.get("orient").is_some() {
            sharp = sharp.auto_orient();
        }
        for op in options
            .get("ops")
            .map(String::as_str)
            .unwrap_or_default()
            .split(';')
        {
            if op.is_empty() {
                continue;
            }
            let (op, repeat) = op
                .split_once('*')
                .map_or((op, 1), |(op, n)| (op, n.parse().unwrap()));
            let (name, arg) = op.split_once(':').unwrap_or((op, ""));
            for _ in 0..repeat {
                sharp = match name {
                    "rotate" => sharp.rotate(match arg {
                        "90" => Angle::D90,
                        "180" => Angle::D180,
                        _ => Angle::D270,
                    }),
                    "flip" => sharp.flip(),
                    "flop" => sharp.flop(),
                    "extract" => {
                        let n: Vec<u32> = arg.split(',').map(|n| n.parse().unwrap()).collect();
                        sharp.extract(n[0], n[1], n[2], n[3])
                    }
                    "resize" => {
                        let (w, h) = arg.split_once('x').unwrap();
                        match (w, h) {
                            ("", h) => sharp.resize_height(h.parse().unwrap()),
                            (w, "") => sharp.resize_width(w.parse().unwrap()),
                            (w, h) => sharp.resize(w.parse().unwrap(), h.parse().unwrap()),
                        }
                    }
                    other => panic!("unknown op {other}"),
                };
            }
        }
        if options.get("noenlarge").is_some() {
            sharp = sharp.without_enlargement();
        }
        sharp = match options.get("fmt").map(String::as_str) {
            Some("jpeg") => sharp.jpeg(),
            Some("webp") => sharp.webp(),
            Some("avif") => sharp.avif(),
            Some("png") | None => sharp.png(),
            Some(other) => panic!("unknown fmt {other}"),
        };
        if let Some(value) = options.get("quality") {
            sharp = sharp.quality(value.parse().unwrap());
        }
        sharp
    }

    fn execute(sharp: Sharp, options: &Options) -> Result<String, SharpError> {
        if options.get("meta").is_some() {
            return sharp
                .metadata()
                .map(|m| format!("{}x{} {} pages={}", m.width, m.height, m.format, m.pages));
        }
        if let Some(path) = options.get("tofile") {
            return sharp.to_file(path).map(|()| "wrote".to_string());
        }
        let bytes = sharp.to_vec()?;
        let described = Sharp::from_bytes(bytes.clone())
            .allow_svg()
            .metadata()
            .map(|m| format!("{}x{} {}", m.width, m.height, m.format))
            .unwrap_or_default();
        Ok(format!("{} bytes {described}", bytes.len()))
    }

    // -- sweeps -------------------------------------------------------------

    /// Corrupts one seed in many ways and runs every pipeline on each result.
    fn sweep_main(seed_name: &str, exhaustive: bool) {
        let original = seed(seed_name);
        let mut mutations: Vec<(String, Vec<u8>)> = Vec::new();

        // CMYK conversion builds colour transforms, which makes each pipeline ~10x slower.
        let scale = if seed_name == "cmyk.jpg" || seed_name.starts_with("icc-") {
            4
        } else {
            1
        };
        let offsets: Vec<usize> = if exhaustive || original.len() <= 80 {
            (0..original.len()).collect()
        } else {
            let mut offsets: Vec<usize> = (0..24 / scale).collect();
            offsets.extend((1..=40 / scale).map(|i| original.len() * i / (41 / scale + 1)));
            offsets.extend(original.len() - 8 / scale..original.len());
            offsets
        };
        for offset in offsets {
            mutations.push((format!("truncate@{offset}"), original[..offset].to_vec()));
        }

        let positions: Vec<usize> = if exhaustive {
            (0..original.len()).collect()
        } else {
            // A fixed pseudo-random walk, with the header (where sizes live) over-represented.
            let mut state = 0x2545_f491_4f6c_dd1du64;
            (0..48 / scale)
                .map(|i| {
                    state = state
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    let range = if i % 2 == 0 {
                        original.len().min(128)
                    } else {
                        original.len()
                    };
                    (state >> 33) as usize % range
                })
                .collect()
        };
        for position in positions {
            for how in 0..3 {
                let mut bytes = original.clone();
                bytes[position] = match how {
                    0 => 0x00,
                    1 => 0xff,
                    _ => bytes[position] ^ 0x55,
                };
                mutations.push((format!("flip@{position}/{how}"), bytes));
            }
        }

        let (mut ok, mut err) = (0usize, 0usize);
        for (name, bytes) in mutations {
            println!("@@CASE {seed_name} {name}");
            for step in exercise(&bytes) {
                match step {
                    Ok(()) => ok += 1,
                    Err(()) => err += 1,
                }
            }
            println!("@@RESULT ok done");
        }
        println!("@@COUNTS {ok} {err}");
    }

    /// Every way a service might feed a damaged upload through the library.
    /// A successful resize must still produce what was asked for.
    fn exercise(bytes: &[u8]) -> Vec<Result<(), ()>> {
        let mut steps = Vec::new();
        // Header lies large enough to matter are covered, with memory budgets,
        // by `header_lies`; here the limit keeps a flipped size byte from turning
        // a 400 byte file into a gigabyte of work.
        let input = || {
            Sharp::from_bytes(bytes.to_vec())
                .allow_svg()
                .limit_input_pixels(4_000_000)
        };
        let check = |tag: &str,
                     result: Result<Vec<u8>, SharpError>,
                     expected: Option<(u32, u32)>| match result {
            Ok(output) => {
                if let Some(expected) = expected {
                    let got = Sharp::from_bytes(output)
                        .metadata()
                        .map(|m| (m.width, m.height));
                    if got.as_ref().ok() != Some(&expected) {
                        println!("@@MISMATCH {tag}: asked for {expected:?}, got {got:?}");
                    }
                }
                Ok(())
            }
            Err(_) => Err(()),
        };

        steps.push(input().metadata().map(|_| ()).map_err(|_| ()));
        for fail_on in [
            FailOn::None,
            FailOn::Truncated,
            FailOn::Error,
            FailOn::Warning,
        ] {
            let result = input().fail_on(fail_on).resize(8, 8).png().to_vec();
            steps.push(check(
                &format!("resize with {fail_on:?}"),
                result,
                Some((8, 8)),
            ));
        }
        // Rotating first needs the whole image in memory, and the JPEG, WebP and
        // SVG decoders are reloaded at reduced size for the resize that follows.
        let result = input()
            .fail_on(FailOn::None)
            .auto_orient()
            .rotate(Angle::D90)
            .resize(8, 8)
            .fit(Fit::Contain)
            .background(Color::rgba(1, 2, 3, 128))
            .webp()
            .to_vec();
        steps.push(check("rotate then resize", result, Some((8, 8))));
        steps.push(check("no resize", input().jpeg().to_vec(), None));
        steps
    }
}

// ---------------------------------------------------------------------------
// Sweeps: truncation and byte flips in every format
// ---------------------------------------------------------------------------

fn sweep(seed_name: &str, exhaustive: bool) {
    let mut attack = Attack::new(Kind::Bytes, Vec::new(), &[]);
    attack.args.push(format!("sweep={seed_name}"));
    if exhaustive {
        attack.args.push("exhaustive".to_string());
    }
    attack.timeout = Duration::from_secs(if exhaustive { 900 } else { 120 });
    attack.max_rss_mb = 800;
    let outcome = spawn_child(&attack, |command| {
        command
            .env("HOSTILE_KIND", "bytes")
            .env("HOSTILE_FILES", "");
    });
    outcome.assert_survived();
    // A sweep that rejects nothing, or accepts nothing, isn't exercising what it should.
    assert!(
        outcome.counts.0 > 0 && outcome.counts.1 > 0,
        "{seed_name}: {:?}",
        outcome.counts
    );
}

macro_rules! sweeps {
    ($($test:ident: $seed:literal,)*) => {
        mod damaged_input {
            use super::*;
            $(
                #[test]
                fn $test() {
                    sweep($seed, false);
                }
            )*
        }
        mod exhaustive {
            use super::*;
            $(
                #[test]
                #[ignore = "exhaustive: every byte of the seed; takes minutes"]
                fn $test() {
                    sweep($seed, true);
                }
            )*
        }
    };
}

sweeps! {
    baseline_jpeg: "baseline.jpg",
    progressive_jpeg: "progressive.jpg",
    jpeg_with_orientation: "orientation-6.jpg",
    cmyk_jpeg: "cmyk.jpg",
    png: "plain.png",
    interlaced_png: "interlaced.png",
    png_with_alpha: "alpha.png",
    sixteen_bit_png: "rgb16.png",
    png_with_icc_profile: "icc-profile.png",
    jpeg_with_icc_profile: "icc-profile.jpg",
    lossy_webp: "lossy.webp",
    lossless_webp: "lossless.webp",
    animated_webp: "animated.webp",
    avif: "image.avif",
    gif: "plain.gif",
    animated_gif: "animated.gif",
    tiff: "plain.tif",
    multipage_tiff: "multipage.tif",
    svg: "plain.svg",
}

// ---------------------------------------------------------------------------
// Lies in headers
// ---------------------------------------------------------------------------

mod header_lies {
    use super::*;

    /// Every one of these must be refused, in the header pass and in the
    /// shrink-on-load pass that reloads the image, without crashing or
    /// allocating what the header asks for. (With `FailOn::None` an image
    /// within the limit but missing its pixels is padded and accepted, as
    /// documented, so that's not tried here.)
    fn assert_refused(files: Vec<(String, Vec<u8>)>) {
        for args in [&["fmt=png"][..], &["ops=resize:8x8", "fmt=jpeg"]] {
            let outcome = Attack::many_bytes(files.clone(), args)
                .max_rss_mb(400)
                .run();
            outcome.assert_all_err();
        }
        // The header-only path must survive them too, whatever it answers.
        Attack::many_bytes(files, &["meta"])
            .max_rss_mb(400)
            .run()
            .assert_survived();
    }

    fn named<T: std::fmt::Display>(label: &str, lies: Vec<(T, Vec<u8>)>) -> Vec<(String, Vec<u8>)> {
        lies.into_iter()
            .map(|(size, bytes)| (format!("{label} {size}"), bytes))
            .collect()
    }

    const LIES: &[(u32, u32)] = &[
        (0, 0),
        (0, 10),
        (10, 0),
        (1, 0x7fff_ffff),
        (0x7fff_ffff, 1),
        (0x8000_0000, 1),
        (1, u32::MAX),
        (u32::MAX, u32::MAX),
        (65535, 65535),
        (16384, 16384),
        (100_000, 2000),
        (40_000, 40_000),
        (0x7fff_ffff, 0x7fff_ffff),
    ];

    #[test]
    fn png_sizes_that_are_zero_overflow_or_far_beyond_the_limit_are_refused() {
        let mut files = Vec::new();
        for &(w, h) in LIES {
            for (depth, color) in [(8, 2), (16, 6), (1, 0), (8, 3)] {
                files.push((
                    format!("png {w}x{h} depth {depth} type {color}"),
                    png_claiming(w, h, depth, color),
                ));
            }
        }
        assert_refused(files);
    }

    #[test]
    fn png_bomb_from_the_common_helper_is_refused() {
        assert_refused(vec![("png_bomb".into(), png_bomb(65535, 65535))]);
    }

    #[test]
    fn png_that_claims_the_largest_allowed_size_but_has_no_pixels_fails_cheaply() {
        // 16383 x 16383 is just under the default limit, so only the missing data can stop it.
        let outcome = Attack::bytes("png", &png_claiming(16383, 16383, 16, 6), &["fmt=png"])
            .max_rss_mb(400)
            .run();
        outcome.assert_all_err();
    }

    #[test]
    fn jpeg_sizes_that_are_zero_or_beyond_the_limit_are_refused() {
        let sizes = [
            (0, 0),
            (0, 100),
            (100, 0),
            (65535, 65535),
            (65500, 65500),
            (32768, 32768),
            (1, 65535),
            (65535, 1),
            (16383, 16383),
        ];
        for name in ["baseline.jpg", "progressive.jpg", "cmyk.jpg"] {
            // A progressive JPEG's coefficients are buffered, see the BUG test below.
            let sizes = sizes
                .iter()
                .filter(|size| **size != (16383, 16383) || name != "progressive.jpg");
            let lies = sizes
                .map(|&(w, h)| (format!("{w}x{h}"), jpeg_claiming(seed(name), w, h)))
                .collect();
            assert_refused(named(name, lies));
        }
    }

    #[test]
    fn webp_sizes_that_are_zero_or_beyond_the_format_are_refused() {
        let mut files = Vec::new();
        for (w, h) in [
            (0, 0),
            (0, 100),
            (100, 0),
            (16383, 16383),
            (16383, 1),
            (1, 16383),
        ] {
            files.push((
                format!("lossy {w}x{h}"),
                webp_lossy_claiming(seed("lossy.webp"), w, h),
            ));
        }
        for (w, h) in [(16384, 16384), (1, 16384), (16384, 1), (8000, 8000)] {
            files.push((
                format!("lossless {w}x{h}"),
                webp_lossless_claiming(seed("lossless.webp"), w, h),
            ));
        }
        for (w, h) in [
            (1 << 24, 1 << 24),
            (65535, 65535),
            (1 << 24, 1),
            (100_000, 100_000),
        ] {
            files.push((
                format!("canvas {w}x{h}"),
                webp_canvas_claiming(seed("animated.webp"), w, h),
            ));
        }
        assert_refused(files);
    }

    #[test]
    fn tiff_sizes_that_are_zero_or_beyond_the_limit_are_refused() {
        let sizes = [
            (0, 0),
            (65536, 65536),
            (u32::MAX, u32::MAX),
            (1 << 31, 1 << 31),
            (100_000, 100_000),
            (16383, 16383),
            (u32::MAX, 1),
            (1, u32::MAX),
        ];
        let lies = sizes
            .iter()
            .map(|&(w, h)| (format!("{w}x{h}"), tiff_claiming(seed("plain.tif"), w, h)))
            .collect();
        assert_refused(named("tiff", lies));
    }

    #[test]
    fn tiff_with_a_hostile_strip_layout_or_directory_chain_is_refused_or_harmless() {
        let tiff = seed("plain.tif");
        let mut chain_to_itself = tiff.clone();
        let directory = u32::from_le_bytes(tiff[4..8].try_into().unwrap()) as usize;
        let entries = u16::from_le_bytes([tiff[directory], tiff[directory + 1]]) as usize;
        let next = directory + 2 + 12 * entries;
        chain_to_itself[next..next + 4].copy_from_slice(&(directory as u32).to_le_bytes());
        let mut directory_out_of_file = tiff.clone();
        directory_out_of_file[4..8].copy_from_slice(&0xffff_fff0u32.to_le_bytes());

        let files = vec![
            (
                "rows per strip 0".to_string(),
                tiff_with_tag(tiff.clone(), 0, 278, 0),
            ),
            (
                "rows per strip 2^32-1".to_string(),
                tiff_with_tag(tiff.clone(), 0, 278, u32::MAX),
            ),
            (
                "directory chain loops to itself".to_string(),
                chain_to_itself,
            ),
            (
                "directory offset outside the file".to_string(),
                directory_out_of_file,
            ),
        ];
        // Whether or not these decode, none may crash or hang.
        Attack::many_bytes(files, &["fmt=png"])
            .max_rss_mb(400)
            .timeout(20)
            .run()
            .assert_survived();
    }

    #[test]
    fn avif_sizes_that_are_zero_or_beyond_the_limit_are_refused() {
        let sizes = [
            (0, 0),
            (65535, 65535),
            (u32::MAX, u32::MAX),
            (16384, 16384),
            (100_000, 1),
            (1, 100_000),
            (1 << 31, 1 << 31),
        ];
        let lies = sizes
            .iter()
            .map(|&(w, h)| (format!("{w}x{h}"), avif_claiming(seed("image.avif"), w, h)))
            .collect();
        assert_refused(named("avif", lies));
    }

    #[test]
    fn gif_logical_screen_sizes_are_ignored_in_favour_of_the_real_frame() {
        for name in ["plain.gif", "animated.gif"] {
            let mut files = Vec::new();
            for (w, h) in [
                (0, 0),
                (65535, 65535),
                (1, 65535),
                (65535, 1),
                (16383, 16383),
            ] {
                files.push((format!("{name} {w}x{h}"), gif_claiming(seed(name), w, h)));
            }
            let outcome = Attack::many_bytes(files, &["fmt=png"])
                .max_rss_mb(400)
                .run();
            outcome.assert_all_ok();
            for case in &outcome.cases {
                assert!(
                    case.verdict.as_ref().unwrap().detail.contains("24x16")
                        || name == "animated.gif",
                    "{case:?}"
                );
            }
        }
    }

    #[test]
    fn pixel_limit_is_enforced_from_the_header_for_every_format() {
        let files = vec![
            (
                "jpeg".to_string(),
                jpeg_claiming(seed("baseline.jpg"), 32768, 32768),
            ),
            (
                "tiff".to_string(),
                tiff_claiming(seed("plain.tif"), 65536, 65536),
            ),
            (
                "avif".to_string(),
                avif_claiming(seed("image.avif"), 65535, 65535),
            ),
            ("png".to_string(), png_claiming(40_000, 40_000, 8, 2)),
        ];
        for args in [
            &["fmt=png"][..],
            &["failon=none", "fmt=png"],
            &["failon=none", "ops=resize:8x8", "fmt=jpeg"],
        ] {
            let outcome = Attack::many_bytes(files.clone(), args)
                .max_rss_mb(100)
                .run();
            outcome.assert_all_err();
            for case in &outcome.cases {
                assert_eq!(
                    case.verdict.as_ref().unwrap().kind,
                    "InputTooLarge",
                    "{}",
                    case.name
                );
            }
        }
    }

    // The default limit is 268 million pixels, and nothing looks at their
    // shape. A file of a few hundred bytes that claims to be 16,000,000 pixels
    // wide and 16 high passes it, and the decoders then size their buffers by
    // the width: a TIFF reaches 2.8 GB, an AVIF 1 GB and a PNG 650 MB before
    // the missing data is noticed and the load fails (a progressive JPEG
    // claiming 16383 x 16383 takes 650 MB). With the default four
    // pipelines that is 10 GB from four small uploads. Node's sharp has the
    // same default limit and the same behaviour.
    // TIFF allows up to 10,000 samples per pixel, and libtiff allocates a strip of
    // that size before anything fails. This 416 byte file claims only 781 x 128, so
    // no pixel limit stops it, and it got processes killed at 2.6 GB. Sharp has the
    // same check, and this was missing until a security review found it.
    #[test]
    fn a_tiff_claiming_thousands_of_channels_is_refused_from_its_header() {
        let bytes = include_bytes!("hostile/seeds/many-samples.tif");
        let outcome = Attack::bytes("many samples", bytes, &["fmt=png"])
            .max_rss_mb(100)
            .timeout(20)
            .run();
        outcome.assert_all_err();
        assert!(
            outcome.only().detail.contains("channels"),
            "{:?}",
            outcome.only()
        );
        assert!(matches!(
            Sharp::from_bytes(bytes.as_slice()).png().to_vec(),
            Err(SharpError::TooManyChannels {
                channels: 10_000,
                limit: 5
            })
        ));
    }

    // Within the default pixel limit, so nothing rejects it, and a progressive JPEG
    // has to be buffered whole. Services should set a lower limit_input_pixels.
    #[test]
    #[ignore = "LIMITATION: a tiny progressive JPEG claiming 16383 x 16383 uses about 500 MB, as in sharp; lower limit_input_pixels to prevent it"]
    fn a_tiny_progressive_jpeg_within_the_pixel_limit_stays_small() {
        let bytes = jpeg_claiming(seed("progressive.jpg"), 16383, 16383);
        let outcome = Attack::bytes("progressive jpeg", &bytes, &["fmt=png"])
            .max_rss_mb(600)
            .timeout(30)
            .run();
        assert!(
            outcome.peak_rss_mb <= 300,
            "{} bytes used {} MB",
            bytes.len(),
            outcome.peak_rss_mb
        );
    }

    #[test]
    fn a_lower_pixel_limit_stops_a_tiny_progressive_jpeg() {
        let bytes = jpeg_claiming(seed("progressive.jpg"), 16383, 16383);
        let outcome = Attack::bytes("progressive jpeg", &bytes, &["limit=40000000", "fmt=png"])
            .max_rss_mb(100)
            .timeout(30)
            .run();
        outcome.assert_all_err();
        assert_eq!(outcome.only().kind, "InputTooLarge");
    }

    #[test]
    fn tiny_files_claiming_very_wide_images_do_not_allocate_gigabytes() {
        let lies = [
            (
                "tiff 16000000 x 16",
                tiff_claiming(seed("plain.tif"), 16_000_000, 16),
            ),
            (
                "avif 16711704 x 16",
                avif_claiming(seed("image.avif"), 16_711_704, 16),
            ),
            ("png 16000000 x 16", png_claiming(16_000_000, 16, 8, 2)),
        ];
        let mut failures = Vec::new();
        for (name, bytes) in lies {
            let outcome = Attack::bytes(name, &bytes, &["fmt=png"])
                .max_rss_mb(600)
                .timeout(30)
                .run();
            if outcome.termination != Termination::Clean || outcome.peak_rss_mb > 300 {
                failures.push(format!(
                    "{name}: {} bytes used {} MB ({:?})",
                    bytes.len(),
                    outcome.peak_rss_mb,
                    outcome.termination
                ));
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn pixel_limit_boundary_is_exact() {
        let png = solid_png(100, 100);
        assert!(
            Sharp::from_bytes(png.clone())
                .limit_input_pixels(10_000)
                .to_vec()
                .is_ok()
        );
        match Sharp::from_bytes(png).limit_input_pixels(9_999).to_vec() {
            Err(SharpError::InputTooLarge {
                pixels: 10_000,
                limit: 9_999,
            }) => {}
            other => panic!("{other:?}"),
        }
    }
}

// ---------------------------------------------------------------------------
// Bypassing `limit_input_pixels`
// ---------------------------------------------------------------------------

mod pixel_limit {
    use super::*;

    #[test]
    fn only_the_first_page_of_a_tiff_is_loaded_so_a_huge_later_page_is_never_allocated() {
        let tiff = seed("multipage.tif");
        let huge_second_page = tiff_with_tag(
            tiff_with_tag(tiff, 1, TIFF_WIDTH, 60_000),
            1,
            TIFF_HEIGHT,
            60_000,
        );
        // (By default libvips' warning about the damaged page fails the whole load.)
        let outcome = Attack::bytes("tiff", &huge_second_page, &["failon=none", "fmt=png"])
            .max_rss_mb(200)
            .run();
        outcome.assert_all_ok();
        assert!(
            outcome.only().detail.contains("16x16 png"),
            "{:?}",
            outcome.only()
        );
        Attack::bytes("tiff", &huge_second_page, &["fmt=png"])
            .max_rss_mb(200)
            .run()
            .assert_survived();
    }

    #[test]
    fn a_gif_with_a_hundred_thousand_frames_is_cheap_because_only_one_is_decoded() {
        let header = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff";
        let frame = b"\x21\xf9\x04\x00\x01\x00\x00\x00\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00";
        let mut gif = header.to_vec();
        for _ in 0..100_000 {
            gif.extend(frame);
        }
        gif.push(0x3b);
        let outcome = Attack::bytes("gif", &gif, &["fmt=png"])
            .max_rss_mb(200)
            .timeout(30)
            .run();
        outcome.assert_all_ok();
    }

    #[test]
    fn svg_size_attributes_and_view_box_are_checked_against_the_limit() {
        let cases = [
            (
                "width and height 100000",
                svg(r#"width="100000" height="100000""#, ""),
            ),
            (
                "view box alone 100000",
                svg(r#"viewBox="0 0 100000 100000""#, ""),
            ),
            (
                "units that become millions of pixels",
                svg(r#"width="1e6in" height="1e6in""#, ""),
            ),
        ];
        for (name, bytes) in cases {
            match Sharp::from_bytes(bytes).allow_svg().to_vec() {
                Err(
                    SharpError::InputTooLarge { .. } | SharpError::InputDimensionsTooLarge { .. },
                ) => {}
                other => panic!("{name}: {other:?}"),
            }
        }
    }

    #[test]
    fn svg_that_declares_a_small_size_but_draws_a_huge_one_renders_at_the_declared_size() {
        let bytes = svg(
            r#"width="10" height="10" viewBox="0 0 1000000000 1000000000""#,
            r#"<rect width="1000000000" height="1000000000" fill="red"/>"#,
        );
        let outcome = Attack::bytes("svg", &bytes, &["fmt=png"])
            .max_rss_mb(100)
            .run();
        outcome.assert_all_ok();
        assert!(
            outcome.only().detail.contains("10x10"),
            "{:?}",
            outcome.only()
        );
    }

    #[test]
    fn svg_upscale_beyond_what_the_renderer_can_do_is_refused() {
        let bytes = svg(
            r#"width="100" height="100""#,
            r#"<rect width="100" height="100"/>"#,
        );
        for target in ["32768x32768", "100000x100000", "64000x10"] {
            let outcome = Attack::bytes(
                "svg",
                &bytes,
                &[&format!("ops=resize:{target}"), "limit=20000"],
            )
            .max_rss_mb(200)
            .run();
            outcome.assert_all_err();
            assert_eq!(outcome.only().kind, "InvalidArgument");
        }
    }

    // The pixel limit is checked once, on the SVG at its declared size. The
    // reload that scales the SVG up for the resize happens after that and isn't
    // checked again, so `limit_input_pixels` doesn't limit what is rendered. With
    // the limit at 20,000 pixels, a 100 x 100 SVG can be rendered at
    // 32767 x 32767 (a billion pixels). Node's sharp has the same hole when the
    // size comes from `resize`; it does enforce the limit when the size comes
    // from the `density` option ("Input image exceeds pixel limit").
    #[test]
    fn svg_scaled_up_by_shrink_on_load_still_respects_limit_input_pixels() {
        let bytes = svg(
            r#"width="100" height="100""#,
            r#"<rect width="100" height="100" fill="red"/>"#,
        );
        let outcome = Attack::bytes(
            "svg",
            &bytes,
            &["limit=20000", "ops=resize:6000x6000", "fmt=png"],
        )
        .max_rss_mb(600)
        .run();
        outcome.assert_survived();
        let verdict = outcome.only();
        assert!(
            !verdict.ok,
            "a 10,000 pixel SVG was rendered at 36,000,000 pixels with a limit of 20,000: {verdict:?}"
        );
        assert_eq!(verdict.kind, "InputTooLarge");
    }
}

// ---------------------------------------------------------------------------
// SVG: files, network and expansion
// ---------------------------------------------------------------------------

mod svg_security {
    use super::*;
    use std::net::TcpListener;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];

    /// A green SVG with an `<image>` over it. If the image loads, the middle turns red.
    fn with_image(href: &str) -> Vec<u8> {
        svg(
            r#"width="20" height="20""#,
            &format!(
                r##"<rect width="20" height="20" fill="#00ff00"/><image width="20" height="20" xlink:href="{href}"/>"##
            ),
        )
    }

    fn red_square_png() -> Vec<u8> {
        common::rgb_png(20, 20, |_, _| [255, 0, 0])
    }

    fn middle_pixel(sharp: Sharp) -> [u8; 4] {
        let pixels = decode_png(&sharp.png().to_vec().unwrap());
        let pixel = pixels.at(10, 10);
        [pixel[0], pixel[1], pixel[2], *pixel.get(3).unwrap_or(&255)]
    }

    fn data_uri(png: &[u8]) -> String {
        const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::from("data:image/png;base64,");
        for chunk in png.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    #[test]
    fn an_embedded_data_uri_image_does_render_so_the_other_tests_can_detect_a_leak() {
        let svg = with_image(&data_uri(&red_square_png()));
        assert_eq!(middle_pixel(Sharp::from_bytes(svg).allow_svg()), RED);
    }

    #[test]
    fn svg_cannot_read_local_files_by_absolute_url() {
        let secret = temp_path("secret.png");
        std::fs::write(&secret, red_square_png()).unwrap();
        let svg = with_image(&format!("file://{}", secret.display()));

        assert_eq!(
            middle_pixel(Sharp::from_bytes(svg.clone()).allow_svg()),
            GREEN,
            "from_bytes"
        );
        let file = secret.with_file_name("evil.svg");
        std::fs::write(&file, &svg).unwrap();
        assert_eq!(
            middle_pixel(Sharp::from_path(&file).allow_svg()),
            GREEN,
            "from_path"
        );
        // Also through the shrink-on-load path, which loads the SVG a second time.
        let resized = Sharp::from_path(&file).allow_svg().resize(10, 10);
        assert_eq!(
            middle_pixel(resized.resize(40, 40)),
            GREEN,
            "from_path after resize"
        );
    }

    // Node's sharp reads the file when it is given a path, because libvips then
    // knows the SVG's directory and lets it load images from there. That is why
    // from_path here goes through a source.
    #[test]
    fn svg_cannot_read_files_next_to_it_by_relative_url() {
        let dir = temp_path("x").parent().unwrap().to_path_buf();
        std::fs::write(dir.join("neighbour.png"), red_square_png()).unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/deeper.png"), red_square_png()).unwrap();
        for href in [
            "neighbour.png",
            "./neighbour.png",
            "sub/deeper.png",
            "../neighbour.png",
        ] {
            let file = dir.join("sub/evil.svg");
            std::fs::write(&file, with_image(href)).unwrap();
            assert_eq!(
                middle_pixel(Sharp::from_path(&file).allow_svg()),
                GREEN,
                "{href}"
            );
        }
        // The same file named like a raster image still goes through the SVG loader.
        let disguised = dir.join("evil.png");
        std::fs::write(&disguised, with_image("neighbour.png")).unwrap();
        assert_eq!(
            middle_pixel(Sharp::from_path(&disguised).allow_svg()),
            GREEN,
            "disguised as .png"
        );
    }

    #[test]
    fn svg_cannot_read_local_files_through_filters_patterns_or_css() {
        let secret = temp_path("secret2.png");
        std::fs::write(&secret, red_square_png()).unwrap();
        let url = format!("file://{}", secret.display());
        let css = temp_path("x.css");
        std::fs::write(&css, "rect{fill:#ff0000 !important}").unwrap();
        let cases = [
            (
                "feImage",
                svg(
                    r#"width="20" height="20""#,
                    &format!(
                        r##"<filter id="f"><feImage xlink:href="{url}" width="20" height="20"/></filter><rect width="20" height="20" fill="#00ff00" filter="url(#f)"/>"##
                    ),
                ),
            ),
            (
                "pattern",
                svg(
                    r#"width="20" height="20""#,
                    &format!(
                        r##"<rect width="20" height="20" fill="#00ff00"/><defs><pattern id="p" width="20" height="20" patternUnits="userSpaceOnUse"><image width="20" height="20" xlink:href="{url}"/></pattern></defs><rect width="20" height="20" fill="url(#p)"/>"##
                    ),
                ),
            ),
            (
                "css import",
                svg(
                    r#"width="20" height="20""#,
                    &format!(
                        r##"<style>@import url("file://{}"); rect{{fill:#00ff00}}</style><rect width="20" height="20"/>"##,
                        css.display()
                    ),
                ),
            ),
            (
                "nested svg image",
                with_image(&format!("file://{}", secret.display())),
            ),
        ];
        for (name, bytes) in cases {
            let pixel = middle_pixel(Sharp::from_bytes(bytes).allow_svg());
            assert_ne!(pixel, RED, "{name} read a local file");
        }
    }

    #[test]
    fn svg_cannot_make_network_requests() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let cases = [
            ("image", with_image(&format!("{base}/image.png"))),
            (
                "use",
                svg(
                    r#"width="20" height="20""#,
                    &format!(r##"<use xlink:href="{base}/other.svg#a"/>"##),
                ),
            ),
            (
                "feImage",
                svg(
                    r#"width="20" height="20""#,
                    &format!(
                        r##"<filter id="f"><feImage xlink:href="{base}/fe.png"/></filter><rect width="20" height="20" filter="url(#f)"/>"##
                    ),
                ),
            ),
            (
                "css import",
                svg(
                    r#"width="20" height="20""#,
                    &format!(
                        r#"<style>@import url("{base}/x.css");</style><rect width="20" height="20"/>"#
                    ),
                ),
            ),
            (
                "css url",
                svg(
                    r#"width="20" height="20""#,
                    &format!(r#"<rect width="20" height="20" style="fill:url({base}/p.svg#x)"/>"#),
                ),
            ),
        ];
        for (name, bytes) in cases {
            let _ = Sharp::from_bytes(bytes).allow_svg().to_vec();
            assert!(
                listener.accept().is_err(),
                "{name} connected to the listener"
            );
        }
    }

    // (A child process, because parsing a malformed SVG is not safe to do on two
    // threads at once; see `malformed_svg_on_several_threads_must_not_crash`.)
    #[test]
    fn external_entities_are_not_resolved() {
        let secret = temp_path("secret.txt");
        std::fs::write(&secret, "TOPSECRET").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        for system in [
            format!("file://{}", secret.display()),
            format!("http://{}/entity", listener.local_addr().unwrap()),
        ] {
            let doc = format!(
                r#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY xxe SYSTEM "{system}">]><svg xmlns="http://www.w3.org/2000/svg" width="200" height="40"><text y="20">&xxe;</text></svg>"#
            );
            // An undefined entity is a parse error.
            Attack::bytes("xxe", doc.as_bytes(), &["fmt=png"])
                .run()
                .assert_all_err();
            assert!(listener.accept().is_err(), "connected to {system}");
        }
    }

    #[test]
    fn exponential_entity_expansion_is_refused() {
        let mut entities = String::from(r#"<!ENTITY a0 "lol">"#);
        for i in 1..10 {
            entities += &format!(r#"<!ENTITY a{i} "{}">"#, format!("&a{};", i - 1).repeat(10));
        }
        let laughs = format!(
            r#"<?xml version="1.0"?><!DOCTYPE svg [{entities}]><svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><text y="50">&a9;</text></svg>"#
        );
        let quadratic = format!(
            r#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY x "{}">]><svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><text y="50">{}</text></svg>"#,
            "A".repeat(50_000),
            "&x;".repeat(50_000)
        );
        let files = vec![
            ("billion laughs".to_string(), laughs.into_bytes()),
            ("quadratic blowup".to_string(), quadratic.into_bytes()),
        ];
        Attack::many_bytes(files, &["fmt=png"])
            .timeout(20)
            .max_rss_mb(400)
            .run()
            .assert_all_err();
    }

    #[test]
    fn compressed_svg_that_expands_enormously_is_refused() {
        // 12 MB of comment, deflated to about 12 KB.
        let outcome = Attack::bytes(
            "svgz",
            include_bytes!("hostile/seeds/bomb.svgz"),
            &["fmt=png"],
        )
        .timeout(30)
        .max_rss_mb(600)
        .run();
        outcome.assert_all_err();
    }

    #[test]
    fn deeply_nested_svg_elements_are_refused_by_the_parser() {
        let depth = 100_000;
        let bytes = svg(
            r#"width="100" height="100""#,
            &format!(
                "{}<rect width='5' height='5'/>{}",
                "<g>".repeat(depth),
                "</g>".repeat(depth)
            ),
        );
        Attack::bytes("deep", &bytes, &["fmt=png"])
            .timeout(30)
            .max_rss_mb(400)
            .run()
            .assert_all_err();
    }

    #[test]
    fn references_that_loop_back_do_not_hang() {
        let cases = [
            (
                "use of itself",
                svg(
                    r#"width="100" height="100""#,
                    r##"<g id="a"><use xlink:href="#a"/></g>"##,
                ),
            ),
            (
                "use cycle",
                svg(
                    r#"width="100" height="100""#,
                    r##"<g id="a"><use xlink:href="#b"/></g><g id="b"><use xlink:href="#a"/></g>"##,
                ),
            ),
            (
                "pattern filled with itself",
                svg(
                    r#"width="100" height="100""#,
                    r##"<defs><pattern id="p" width="10" height="10" patternUnits="userSpaceOnUse"><rect width="10" height="10" fill="url(#p)"/></pattern></defs><rect width="100" height="100" fill="url(#p)"/>"##,
                ),
            ),
        ];
        let files = cases
            .into_iter()
            .map(|(name, bytes)| (name.to_string(), bytes))
            .collect();
        Attack::many_bytes(files, &["fmt=png"])
            .timeout(20)
            .max_rss_mb(400)
            .run()
            .assert_survived();
    }
}

// ---------------------------------------------------------------------------
// SVG that crashes or stalls the process
// ---------------------------------------------------------------------------

mod svg_resource_attacks {
    use super::*;

    fn mask_chain(depth: usize) -> Vec<u8> {
        let masks: String = (1..=depth)
            .map(|i| format!(r##"<mask id="m{i}"><rect width="100" height="100" fill="white" mask="url(#m{})"/></mask>"##, i - 1))
            .collect();
        svg(
            r#"width="100" height="100""#,
            &format!(
                r##"<defs><mask id="m0"><rect width="100" height="100" fill="white"/></mask>{masks}</defs><rect width="100" height="100" mask="url(#m{depth})"/>"##
            ),
        )
    }

    fn use_chain(depth: usize) -> Vec<u8> {
        let groups: String = (1..=depth)
            .map(|i| format!(r##"<g id="g{i}"><use xlink:href="#g{}"/></g>"##, i - 1))
            .collect();
        svg(
            r#"width="100" height="100""#,
            &format!(
                r##"<defs><g id="g0"><rect width="100" height="100"/></g>{groups}</defs><use xlink:href="#g{depth}"/>"##
            ),
        )
    }

    fn filter_chain(depth: usize) -> Vec<u8> {
        let filters: String = (1..=depth)
            .map(|i| format!(r##"<filter id="f{i}"><feImage xlink:href="#r{}"/></filter><rect id="r{i}" width="100" height="100" filter="url(#f{i})"/>"##, i - 1))
            .collect();
        svg(
            r#"width="100" height="100""#,
            &format!(
                r##"<defs><rect id="r0" width="100" height="100"/>{filters}</defs><use xlink:href="#r{depth}"/>"##
            ),
        )
    }

    fn nested_svg(depth: usize) -> Vec<u8> {
        svg(
            r#"width="100" height="100""#,
            &format!(
                "{}<rect width='5' height='5'/>{}",
                "<svg width='100' height='100'>".repeat(depth),
                "</svg>".repeat(depth)
            ),
        )
    }

    fn nested_opacity(depth: usize) -> Vec<u8> {
        svg(
            r#"width="100" height="100""#,
            &format!(
                "{}<rect width='5' height='5'/>{}",
                "<g opacity='0.9'>".repeat(depth),
                "</g>".repeat(depth)
            ),
        )
    }

    /// Run every attack in its own child, so one crash doesn't hide the rest.
    fn assert_each_survives(attacks: Vec<(&str, Vec<u8>)>) {
        let handles: Vec<_> = attacks
            .into_iter()
            .map(|(name, bytes)| {
                let name = name.to_string();
                std::thread::spawn(move || {
                    let outcome = Attack::bytes(&name, &bytes, &["fmt=png"])
                        .timeout(30)
                        .max_rss_mb(600)
                        .run();
                    let reported = outcome.cases.iter().all(|case| case.verdict.is_some())
                        && !outcome.cases.is_empty();
                    let termination = match outcome.termination {
                        Termination::Clean if !reported => Termination::Exit(-1),
                        other => other,
                    };
                    (name, termination, outcome.stderr)
                })
            })
            .collect();
        let failures: Vec<String> = handles
            .into_iter()
            .filter_map(|handle| {
                let (name, termination, stderr) = handle.join().unwrap();
                (termination != Termination::Clean).then(|| {
                    format!(
                        "{name}: {termination:?} {}",
                        stderr.lines().next().unwrap_or("")
                    )
                })
            })
            .collect();
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn shallow_svg_reference_chains_render() {
        assert_each_survives(vec![
            ("masks 20", mask_chain(20)),
            ("uses 20", use_chain(20)),
            ("filters 3", filter_chain(3)),
            ("nested svg 20", nested_svg(20)),
            ("nested opacity groups 20", nested_opacity(20)),
        ]);
    }

    // Two threads parsing malformed SVG at the same time corrupt the heap: the
    // allocator reports a pointer freed that was never allocated, inside
    // libxml2's xmlCopyError / xmlResetError, called from librsvg. It happens
    // with metadata() as well as full pipelines, on macOS and Linux, with a
    // handful of bytes such as `<svg xmlns="http://www.w3.org/2000/svg"><g></svg>`.
    // Valid SVG, and damaged files of every other format, are fine. Node's
    // sharp (exit status 134 on 64 concurrent metadata() calls) and anything
    // else on libvips 8.18.7 with this libxml2 is affected the same way. A
    // service can't avoid it: two uploads at the same moment is enough. A
    // process-wide lock around every libvips load (where the parsing happens)
    // would avoid it until the library is fixed.
    #[test]
    fn malformed_svg_on_several_threads_must_not_crash() {
        let malformed = [
            ("mismatched tags", svg("", "<g><rect></g>")),
            ("unterminated", br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="5""#.to_vec()),
            ("undefined entity", svg("", "&bogus;")),
        ];
        for (name, bytes) in malformed {
            for args in [&["meta"][..], &["fmt=png"]] {
                let mut args = args.to_vec();
                args.extend(["threads=4", "repeat=300"]);
                let outcome = Attack::bytes(name, &bytes, &args).timeout(60).run();
                assert_eq!(
                    outcome.termination,
                    Termination::Clean,
                    "{name} {args:?}: {:?}",
                    outcome.termination
                );
            }
        }
    }

    // A few KB of SVG kills the process: librsvg recurses once per level while
    // rendering, on a libvips worker thread. On macOS that thread has 512 KB of
    // stack and the crash comes at roughly 150 masks, 100 chained `use`s, 8
    // chained filters, 200 nested `svg`s or 250 nested groups, all under
    // libxml2's own nesting limit (and masks still crash at 5000, where Linux
    // librsvg gives up with an error). On Linux the limits are higher, but a
    // filter chain of 500 still gets there. Node's sharp dies the same way, from
    // the same libvips and librsvg (exit status 132, SIGILL).
    /// Runs in this process on purpose: rejected input must never reach the parser.
    #[test]
    fn dangerous_svg_never_reaches_the_parser_by_default() {
        let dangerous = [
            mask_chain(5000),
            use_chain(100),
            filter_chain(500),
            nested_svg(250),
            nested_opacity(250),
            svg("", "<g><rect></g>"),
            svg("", "&bogus;"),
        ];
        for bytes in dangerous {
            let source = || Sharp::from_bytes(bytes.clone());
            assert!(matches!(
                source().metadata(),
                Err(SharpError::UnsupportedInput { .. })
            ));
            assert!(matches!(
                source().png().to_vec(),
                Err(SharpError::UnsupportedInput { .. })
            ));
        }
    }

    #[test]
    #[ignore = "LIMITATION: with allow_svg, SVG recursion overflows the stack and kills the process, which is why SVG is opt-in"]
    fn svg_recursion_must_not_crash_the_process() {
        assert_each_survives(vec![
            ("masks 150", mask_chain(150)),
            ("masks 5000", mask_chain(5000)),
            ("uses 100", use_chain(100)),
            ("filters 8", filter_chain(8)),
            ("filters 500", filter_chain(500)),
            ("nested svg 250", nested_svg(250)),
            ("nested opacity groups 250", nested_opacity(250)),
        ]);
    }

    // Text layout is quadratic: 24,000 characters take about 12 seconds on
    // macOS and 48,000 more than 40 (Linux is several times faster). There is no way to bound the time a pipeline takes.
    // sharp has no timeout either.
    #[test]
    #[ignore = "LIMITATION: with allow_svg, a 120 KB SVG can occupy a pipeline for minutes, which is why SVG is opt-in"]
    fn svg_text_layout_time_is_bounded() {
        let bytes = svg(
            r#"width="100" height="100""#,
            &format!("<text y='50'>{}</text>", "lol".repeat(40_000)),
        );
        let outcome = Attack::bytes("text", &bytes, &["fmt=png"])
            .timeout(10)
            .run();
        assert_ne!(
            outcome.termination,
            Termination::Timeout,
            "still rendering after {:?}",
            outcome.elapsed
        );
    }

    #[test]
    #[ignore = "LIMITATION: with allow_svg, a 300 byte SVG filter occupies a pipeline for over 10 seconds, which is why SVG is opt-in"]
    fn svg_filter_time_is_bounded() {
        let bytes = svg(
            r#"width="2000" height="2000""#,
            r##"<filter id="f"><feMorphology operator="dilate" radius="100000"/></filter><rect width="2000" height="2000" fill="red" filter="url(#f)"/>"##,
        );
        let outcome = Attack::bytes("morphology", &bytes, &["fmt=png"])
            .timeout(5)
            .run();
        assert_ne!(
            outcome.termination,
            Termination::Timeout,
            "still rendering after {:?}",
            outcome.elapsed
        );
    }
}

// ---------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------

mod paths {
    use super::*;

    unsafe extern "C" {
        fn mkfifo(path: *const std::ffi::c_char, mode: u32) -> i32;
        fn geteuid() -> u32;
    }

    fn is_root() -> bool {
        unsafe { geteuid() == 0 }
    }

    fn err_kind(result: sharp_rs::Result<Vec<u8>>) -> &'static str {
        match result {
            Err(SharpError::Io { .. }) => "Io",
            Err(SharpError::InvalidArgument(_)) => "InvalidArgument",
            Err(SharpError::Vips { .. }) => "Vips",
            Ok(_) => "Ok",
            Err(_) => "Other",
        }
    }

    #[test]
    fn a_nul_byte_in_the_path_is_an_invalid_argument() {
        let path = PathBuf::from(OsString::from_vec(b"/tmp/a\0b.png".to_vec()));
        assert_eq!(
            err_kind(Sharp::from_path(&path).to_vec()),
            "InvalidArgument"
        );
        assert!(Sharp::from_path(&path).metadata().is_err());
        let existing = temp_path("real.png");
        std::fs::write(&existing, solid_png(4, 4)).unwrap();
        let nul_suffix = PathBuf::from(OsString::from_vec(
            [existing.as_os_str().as_bytes(), b"\0.jpg"].concat(),
        ));
        assert!(Sharp::from_path(nul_suffix).to_vec().is_err());
    }

    #[test]
    fn a_path_that_is_not_utf8_is_handled_as_raw_bytes() {
        let name = OsString::from_vec(b"caf\xe9-\xff.png".to_vec());
        let path = temp_path("x").with_file_name(&name);
        // Some file systems (APFS) refuse names that aren't valid UTF-8.
        if std::fs::write(&path, solid_png(6, 4)).is_ok() {
            assert_eq!(Sharp::from_path(&path).metadata().unwrap().width, 6);
            assert!(Sharp::from_path(&path).resize(3, 2).to_vec().is_ok());
        }
        let missing =
            temp_path("x").with_file_name(OsString::from_vec(b"missing-\xfe.png".to_vec()));
        assert_eq!(err_kind(Sharp::from_path(missing).to_vec()), "Io");
    }

    #[test]
    fn a_directory_is_an_error() {
        let dir = temp_path("x").parent().unwrap().to_path_buf();
        assert!(Sharp::from_path(&dir).metadata().is_err());
        assert!(Sharp::from_path(&dir).to_vec().is_err());
    }

    #[test]
    fn an_empty_path_is_an_error() {
        assert_eq!(err_kind(Sharp::from_path("").to_vec()), "Io");
    }

    #[test]
    fn endless_character_devices_are_refused_without_reading_forever() {
        for device in ["/dev/zero", "/dev/urandom"] {
            for args in [&["meta"][..], &["fmt=png"]] {
                let outcome = Attack::path(device, args).timeout(20).max_rss_mb(200).run();
                outcome.assert_all_err();
            }
        }
    }

    #[test]
    fn a_symlink_loop_is_an_error() {
        let dir = temp_path("x").parent().unwrap().to_path_buf();
        let (a, b) = (dir.join("loop-a"), dir.join("loop-b"));
        std::os::unix::fs::symlink(&b, &a).unwrap();
        std::os::unix::fs::symlink(&a, &b).unwrap();
        assert_eq!(err_kind(Sharp::from_path(&a).to_vec()), "Io");
        assert!(Sharp::from_path(&a).metadata().is_err());
    }

    #[test]
    fn a_symlink_to_a_real_image_works() {
        let real = temp_path("real.png");
        std::fs::write(&real, solid_png(7, 5)).unwrap();
        let link = real.with_file_name("link.png");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(Sharp::from_path(&link).metadata().unwrap().width, 7);
    }

    #[test]
    fn an_unreadable_file_is_an_error_that_names_the_file() {
        if is_root() {
            return;
        }
        let path = temp_path("locked.png");
        std::fs::write(&path, solid_png(4, 4)).unwrap();
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o000))
            .unwrap();
        // In a child, because libvips has one error buffer per process and
        // another test's failure can take this one's text.
        for args in [&["meta"][..], &["fmt=png"]] {
            let outcome = Attack::path(&path, args).run();
            outcome.assert_all_err();
            assert!(
                outcome.only().detail.contains("locked.png"),
                "{:?}",
                outcome.only()
            );
        }
    }

    #[test]
    fn very_long_names_are_errors_not_overflows() {
        let dir = temp_path("x").parent().unwrap().to_path_buf();
        for path in [
            dir.join("a".repeat(300)),
            dir.join("a/".repeat(3000)),
            PathBuf::from("x".repeat(100_000)),
        ] {
            assert_eq!(err_kind(Sharp::from_path(&path).to_vec()), "Io");
        }
    }

    #[test]
    fn brackets_in_a_file_name_are_part_of_the_name_and_not_load_options() {
        let dir = temp_path("x").parent().unwrap().to_path_buf();
        // `page=99` and `shrink=...` would make libvips fail or change the size if parsed.
        for name in [
            "photo[page=99].png",
            "photo[shrink=100000].png",
            "photo.png[page=1]",
            "[n=-1]photo.png",
        ] {
            let path = dir.join(name);
            std::fs::write(&path, solid_png(12, 8)).unwrap();
            let metadata = Sharp::from_path(&path).metadata().unwrap();
            assert_eq!((metadata.width, metadata.height), (12, 8), "{name}");
            let pixels = decode_png(&Sharp::from_path(&path).png().to_vec().unwrap());
            assert_eq!((pixels.width, pixels.height), (12, 8), "{name}");
        }
        let jpeg = dir.join("shrunk[shrink=8].jpg");
        std::fs::write(&jpeg, seed("baseline.jpg")).unwrap();
        assert_eq!(Sharp::from_path(&jpeg).metadata().unwrap().width, 24);
    }

    #[test]
    fn an_image_that_is_really_another_format_is_decoded_by_content_not_by_name() {
        let dir = temp_path("x").parent().unwrap().to_path_buf();
        for (name, content, format) in [
            ("png-named.jpg", seed("plain.png"), "png"),
            ("jpeg-named.png", seed("baseline.jpg"), "jpeg"),
            ("svg-named.jpg", seed("plain.svg"), "svg"),
            ("gif-named.webp", seed("plain.gif"), "gif"),
        ] {
            let path = dir.join(name);
            std::fs::write(&path, content).unwrap();
            assert_eq!(
                Sharp::from_path(&path)
                    .allow_svg()
                    .metadata()
                    .unwrap()
                    .format,
                format,
                "{name}"
            );
        }
    }

    #[test]
    fn data_appended_to_an_image_is_ignored() {
        let mut polyglot = seed("plain.png");
        polyglot.extend(b"PK\x03\x04 and some text <script>alert(1)</script>");
        let mut jpeg_zip = seed("baseline.jpg");
        jpeg_zip.extend(b"PK\x03\x04".iter().chain(&[0; 200]));
        for (name, bytes) in [("png+zip", polyglot), ("jpeg+zip", jpeg_zip)] {
            let result = Sharp::from_bytes(bytes)
                .fail_on(FailOn::None)
                .resize(8, 8)
                .png()
                .to_vec();
            assert!(result.is_ok(), "{name}: {result:?}");
        }
    }

    #[test]
    fn leading_bytes_before_the_magic_number_are_not_a_valid_image() {
        let mut shifted = b"GARBAGE".to_vec();
        shifted.extend(seed("plain.png"));
        assert!(Sharp::from_bytes(shifted).to_vec().is_err());
    }

    // A FIFO with no writer blocks open() forever, so a single request that
    // names one occupies a pipeline permanently. Opening non-blocking and
    // requiring a regular file would turn this into an error. Node's sharp has
    // the same problem, since it opens the path the same way.
    #[test]
    fn a_fifo_is_an_error_not_a_hang() {
        let fifo = temp_path("pipe");
        let c_path = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { mkfifo(c_path.as_ptr(), 0o600) }, 0);
        let outcome = Attack::path(&fifo, &["fmt=png"]).timeout(5).run();
        assert_ne!(
            outcome.termination,
            Termination::Timeout,
            "still blocked after {:?}",
            outcome.elapsed
        );
        outcome.assert_all_err();
    }
}

// ---------------------------------------------------------------------------
// Writing files
// ---------------------------------------------------------------------------

mod to_file {
    use super::*;

    fn is_root() -> bool {
        unsafe extern "C" {
            fn geteuid() -> u32;
        }
        unsafe { geteuid() == 0 }
    }

    fn corrupt_png() -> Vec<u8> {
        let mut png = seed("plain.png");
        png.truncate(png.len() / 2);
        png
    }

    #[test]
    fn writing_onto_a_directory_is_an_error() {
        let dir = temp_path("x").parent().unwrap().to_path_buf();
        let result = Sharp::from_bytes(solid_png(4, 4)).png().to_file(&dir);
        assert!(matches!(result, Err(SharpError::Io { .. })), "{result:?}");
    }

    #[test]
    fn writing_into_a_missing_directory_is_an_error() {
        let path = temp_path("x").parent().unwrap().join("missing/dir/out.png");
        assert!(matches!(
            Sharp::from_bytes(solid_png(4, 4)).to_file(&path),
            Err(SharpError::Io { .. })
        ));
    }

    #[test]
    fn an_unusable_extension_is_refused_before_anything_is_written() {
        for name in ["out.bmp", "out", "out.png.bak", "out.pn g", ".png"] {
            let path = temp_path("x").parent().unwrap().join(name);
            let result = Sharp::from_bytes(solid_png(4, 4)).to_file(&path);
            assert!(
                matches!(result, Err(SharpError::InvalidArgument(_))),
                "{name}: {result:?}"
            );
            assert!(!path.exists(), "{name} was created");
        }
    }

    #[test]
    fn extensions_are_matched_without_regard_to_case() {
        for name in ["out.PNG", "out.Jpg", "out.WEBP"] {
            let path = temp_path("x").parent().unwrap().join(name);
            Sharp::from_bytes(solid_png(4, 4)).to_file(&path).unwrap();
            assert!(path.exists());
        }
    }

    #[test]
    fn a_failed_pipeline_leaves_no_output_file_behind() {
        let path = temp_path("out.png");
        assert!(Sharp::from_bytes(corrupt_png()).to_file(&path).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn a_failed_pipeline_does_not_touch_an_existing_output_file() {
        let path = temp_path("out.png");
        std::fs::write(&path, b"PRECIOUS").unwrap();
        for sharp in [
            Sharp::from_bytes(corrupt_png()),
            Sharp::from_bytes(solid_png(4, 4)).resize(0, 5),
            Sharp::from_bytes(solid_png(4, 4)).quality(5),
            Sharp::from_bytes(b"not an image".to_vec()),
            Sharp::from_bytes(png_bomb(60_000, 60_000)),
        ] {
            assert!(sharp.to_file(&path).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), b"PRECIOUS");
        }
    }

    #[test]
    fn a_read_only_output_file_is_an_error_and_is_left_alone() {
        if is_root() {
            return;
        }
        let path = temp_path("readonly.png");
        std::fs::write(&path, b"PRECIOUS").unwrap();
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o444))
            .unwrap();
        assert!(matches!(
            Sharp::from_bytes(solid_png(4, 4)).to_file(&path),
            Err(SharpError::Io { .. })
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"PRECIOUS");
    }

    #[test]
    fn a_read_only_directory_is_an_error() {
        if is_root() {
            return;
        }
        let dir = temp_path("x").parent().unwrap().join("readonly-dir");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o555))
            .unwrap();
        let result = Sharp::from_bytes(solid_png(4, 4)).to_file(dir.join("out.png"));
        assert!(matches!(result, Err(SharpError::Io { .. })));
    }

    #[test]
    fn output_may_overwrite_the_input_file() {
        let path = temp_path("both.png");
        std::fs::write(&path, solid_png(40, 30)).unwrap();
        Sharp::from_path(&path)
            .resize(10, 10)
            .to_file(&path)
            .unwrap();
        assert_eq!(Sharp::from_path(&path).metadata().unwrap().width, 10);
    }

    #[test]
    fn a_failed_in_place_rewrite_leaves_the_input_intact() {
        let path = temp_path("both.png");
        let mut damaged = seed("plain.png");
        damaged.truncate(damaged.len() - 40);
        std::fs::write(&path, &damaged).unwrap();
        assert!(Sharp::from_path(&path).to_file(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), damaged);
    }

    // `to_file` truncates the destination and then writes, so when the write
    // fails part-way (disk full, quota, crash) the previous good file is gone
    // and a partial image remains. Writing a temporary file beside it and
    // renaming it over the destination would keep the old one. Node's sharp
    // behaves the same way, since libvips writes straight to the destination.
    #[test]
    fn a_write_that_fails_part_way_keeps_the_previous_output() {
        let path = temp_path("out.png");
        std::fs::write(&path, b"PRECIOUS").unwrap();
        let input = temp_path("in.png");
        std::fs::write(&input, seed("plain.png")).unwrap();

        // The output is about 1 KB; the child may write only 200 bytes.
        let outcome = Attack::path(&input, &[&format!("tofile={}", path.display())])
            .env("HOSTILE_FSIZE", "200")
            .run();
        outcome.assert_survived();
        assert!(!outcome.only().ok, "the write should have failed");
        let now = std::fs::read(&path).unwrap();
        assert!(
            now == b"PRECIOUS",
            "the previous output was replaced by a partial file of {} bytes",
            now.len()
        );
    }
}

// ---------------------------------------------------------------------------
// Boundary values
// ---------------------------------------------------------------------------

mod boundaries {
    use super::*;

    fn invalid(result: sharp_rs::Result<Vec<u8>>) -> String {
        match result {
            Err(SharpError::InvalidArgument(message)) => message,
            other => panic!("expected InvalidArgument, got {other:?}"),
        }
    }

    fn size(sharp: Sharp) -> (u32, u32) {
        let pixels = decode_png(&sharp.png().to_vec().unwrap());
        (pixels.width, pixels.height)
    }

    #[test]
    fn quality_outside_one_to_one_hundred_is_refused_for_every_lossy_format() {
        for quality in [0, 101, 200, 255] {
            for sharp in [
                Sharp::from_bytes(solid_png(8, 8)).jpeg(),
                Sharp::from_bytes(solid_png(8, 8)).webp(),
                Sharp::from_bytes(solid_png(8, 8)).avif(),
            ] {
                assert!(invalid(sharp.quality(quality).to_vec()).contains("quality"));
            }
        }
    }

    #[test]
    fn quality_at_both_ends_works_for_every_lossy_format() {
        for quality in [1, 100] {
            for sharp in [
                Sharp::from_bytes(solid_png(16, 16)).jpeg(),
                Sharp::from_bytes(solid_png(16, 16)).webp(),
                Sharp::from_bytes(solid_png(16, 16)).avif(),
            ] {
                assert!(!sharp.quality(quality).to_vec().unwrap().is_empty());
            }
        }
    }

    #[test]
    fn png_has_no_quality() {
        invalid(
            Sharp::from_bytes(solid_png(8, 8))
                .png()
                .quality(50)
                .to_vec(),
        );
    }

    #[test]
    fn resize_dimensions_that_are_zero_or_do_not_fit_a_signed_int_are_refused() {
        for (w, h) in [
            (0, 5),
            (5, 0),
            (0, 0),
            (u32::MAX, 5),
            (5, u32::MAX),
            (1 << 31, 1),
            (i32::MAX as u32 + 1, i32::MAX as u32 + 1),
        ] {
            invalid(Sharp::from_bytes(solid_png(8, 8)).resize(w, h).to_vec());
        }
        invalid(Sharp::from_bytes(solid_png(8, 8)).resize_width(0).to_vec());
        invalid(
            Sharp::from_bytes(solid_png(8, 8))
                .resize_height(u32::MAX)
                .to_vec(),
        );
    }

    #[test]
    fn resize_to_one_pixel_works_for_every_fit_and_input_shape() {
        for (w, h) in [(1, 1), (1, 1000), (1000, 1), (3, 7), (2, 2)] {
            for fit in [
                Fit::Cover,
                Fit::Contain,
                Fit::Fill,
                Fit::Inside,
                Fit::Outside,
            ] {
                for without_enlargement in [false, true] {
                    let mut sharp = Sharp::from_bytes(solid_png(w, h)).resize(1, 1).fit(fit);
                    if without_enlargement {
                        sharp = sharp.without_enlargement();
                    }
                    let (out_w, out_h) = size(sharp);
                    assert!(out_w >= 1 && out_h >= 1, "{w}x{h} {fit:?}");
                    if matches!(fit, Fit::Cover | Fit::Contain | Fit::Fill) && !without_enlargement
                    {
                        assert_eq!((out_w, out_h), (1, 1), "{w}x{h} {fit:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn extreme_aspect_ratios_never_round_to_zero() {
        let tall = || Sharp::from_bytes(solid_png(1, 1000));
        let wide = || Sharp::from_bytes(solid_png(1000, 1));
        assert_eq!(size(tall().resize_width(1)), (1, 1000));
        assert_eq!(size(tall().resize_height(1)), (1, 1));
        assert_eq!(size(wide().resize_width(1)), (1, 1));
        assert_eq!(size(wide().resize_height(1)), (1000, 1));
        assert_eq!(size(wide().resize_width(7).fit(Fit::Inside)), (7, 1));
        assert_eq!(size(tall().resize(7, 3).fit(Fit::Cover)), (7, 3));
        assert_eq!(size(tall().resize(7, 3).fit(Fit::Contain)), (7, 3));
    }

    #[test]
    fn exact_cover_and_contain_sizes_hold_across_a_grid_of_awkward_requests() {
        for (w, h) in [(1, 1), (1, 1000), (1000, 1), (3, 7), (100, 75), (97, 89)] {
            for (tw, th) in [
                (1, 1),
                (7, 3),
                (3, 7),
                (1000, 1),
                (1, 1000),
                (33, 1),
                (5000, 2),
            ] {
                for fit in [Fit::Cover, Fit::Contain, Fit::Fill] {
                    let sharp = Sharp::from_bytes(solid_png(w, h)).resize(tw, th).fit(fit);
                    match sharp.png().to_vec() {
                        Ok(png) => {
                            let pixels = decode_png(&png);
                            assert_eq!(
                                (pixels.width, pixels.height),
                                (tw, th),
                                "{w}x{h} -> {tw}x{th} {fit:?}"
                            );
                        }
                        // libvips refuses to scale a 1-pixel axis by thousands, and scaling a
                        // sliver can pass through a billion pixels on its way to being cropped.
                        Err(SharpError::Vips { .. } | SharpError::OutputTooLarge { .. }) => {
                            assert!(w == 1 || h == 1, "{w}x{h} -> {tw}x{th} {fit:?}");
                        }
                        Err(other) => panic!("{w}x{h} -> {tw}x{th} {fit:?}: {other}"),
                    }
                }
            }
        }
    }

    #[test]
    fn extract_at_the_exact_edges_works_and_one_past_is_refused() {
        let image = || Sharp::from_bytes(solid_png(40, 30));
        assert_eq!(size(image().extract(0, 0, 40, 30)), (40, 30));
        assert_eq!(size(image().extract(39, 29, 1, 1)), (1, 1));
        assert_eq!(size(image().extract(10, 0, 30, 30)), (30, 30));
        for (l, t, w, h) in [
            (0, 0, 41, 30),
            (0, 0, 40, 31),
            (1, 0, 40, 30),
            (0, 1, 40, 30),
            (40, 0, 1, 1),
            (0, 30, 1, 1),
        ] {
            assert!(
                invalid(image().extract(l, t, w, h).to_vec()).contains("outside"),
                "{l},{t},{w},{h}"
            );
        }
    }

    #[test]
    fn extract_with_values_that_would_overflow_is_refused() {
        let image = || Sharp::from_bytes(solid_png(40, 30));
        for (l, t, w, h) in [
            (u32::MAX, 0, 1, 1),
            (0, u32::MAX, 1, 1),
            (0, 0, u32::MAX, 1),
            (0, 0, 1, u32::MAX),
            (i32::MAX as u32, 0, i32::MAX as u32, 1),
            (i32::MAX as u32, i32::MAX as u32, 1, 1),
            (1 << 31, 0, 1, 1),
            (0, 0, 0, 5),
            (0, 0, 5, 0),
        ] {
            invalid(image().extract(l, t, w, h).to_vec());
        }
    }

    #[test]
    fn extract_after_a_resize_that_rounds_uses_the_rounded_size() {
        // 100 x 75 resized to 33 wide is 33 x 25 (24.75 rounds up).
        let resized = || Sharp::from_bytes(solid_png(100, 75)).resize_width(33);
        assert_eq!(size(resized().extract(0, 0, 33, 25)), (33, 25));
        invalid(resized().extract(0, 0, 33, 26).to_vec());
        invalid(resized().extract(0, 0, 34, 25).to_vec());
        // The same, when the resize also reloads the image at a smaller size.
        let jpeg = || Sharp::from_bytes(seed("baseline.jpg")).resize_width(7);
        let (w, h) = size(jpeg());
        assert_eq!((w, h), (7, 5));
        assert_eq!(size(jpeg().extract(0, 0, w, h)), (7, 5));
        invalid(jpeg().extract(0, 0, w, h + 1).to_vec());
    }

    #[test]
    fn extract_before_a_resize_sees_the_full_size_image() {
        let sharp = Sharp::from_bytes(solid_png(100, 75))
            .extract(10, 10, 80, 40)
            .resize_width(20);
        assert_eq!(size(sharp), (20, 10));
        invalid(
            Sharp::from_bytes(seed("baseline.jpg"))
                .extract(0, 0, 25, 16)
                .resize_width(4)
                .to_vec(),
        );
    }

    #[test]
    fn contain_into_a_canvas_larger_than_the_input_pads_with_the_background() {
        let canvas = Sharp::from_bytes(solid_png(4, 4))
            .resize(300, 200)
            .fit(Fit::Contain)
            .background(Color::rgb(255, 0, 0));
        let pixels = decode_png(&canvas.png().to_vec().unwrap());
        assert_eq!((pixels.width, pixels.height), (300, 200));
        assert_eq!(pixels.at(0, 0), [255, 0, 0]);
    }

    #[test]
    fn enormous_sizes_that_overflow_libvips_internals_are_refused_without_crashing() {
        let outcome = Attack::bytes(
            "png",
            &solid_png(8, 8),
            &["ops=resize:2147483647x2147483647", "fmt=png"],
        )
        .timeout(20)
        .max_rss_mb(400)
        .run();
        outcome.assert_all_err();
        for fit in ["contain", "cover", "fill", "inside", "outside"] {
            let outcome = Attack::bytes(
                fit,
                &solid_png(8, 8),
                &["ops=resize:2147483647x1", &format!("fit={fit}"), "fmt=png"],
            )
            .timeout(20)
            .max_rss_mb(400)
            .run();
            outcome.assert_survived();
        }
    }

    #[test]
    fn oversized_output_is_refused_before_it_reaches_the_encoder() {
        for format in ["jpeg", "webp", "avif"] {
            let outcome = Attack::bytes(
                format,
                &solid_png(8, 8),
                &["ops=resize:100000x100000", &format!("fmt={format}")],
            )
            .timeout(20)
            .max_rss_mb(400)
            .run();
            outcome.assert_all_err();
            assert_eq!(
                outcome.only().kind,
                "OutputTooLarge",
                "{:?}",
                outcome.only()
            );
        }
    }

    #[test]
    fn tens_of_megabytes_of_junk_are_refused_without_copying_it_many_times() {
        let mut noise = vec![0u8; 64 << 20];
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        for chunk in noise.chunks_mut(8) {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            chunk.copy_from_slice(&state.to_le_bytes()[..chunk.len()]);
        }
        let mut png_header_then_noise = seed("plain.png")[..60].to_vec();
        png_header_then_noise.extend(&noise);
        let mut jpeg_header_then_noise = seed("baseline.jpg")[..300].to_vec();
        jpeg_header_then_noise.extend(&noise);
        // Each input is read in the child, copied once by `from_bytes` and once more by libvips.
        let files = vec![
            ("zeros".to_string(), vec![0u8; 64 << 20]),
            ("noise".to_string(), noise),
            ("png header then noise".to_string(), png_header_then_noise),
        ];
        Attack::many_bytes(files, &["fmt=png"])
            .timeout(60)
            .max_rss_mb(500)
            .run()
            .assert_all_err();
        // A JPEG has no checksum, so noise after its header can be decoded as image data.
        let files = vec![("jpeg header then noise".to_string(), jpeg_header_then_noise)];
        Attack::many_bytes(files, &["fmt=png"])
            .timeout(60)
            .max_rss_mb(500)
            .run()
            .assert_survived();
    }

    #[test]
    fn the_maximum_number_of_chained_operations_works() {
        let outcome = Attack::bytes(
            "png",
            &solid_png(40, 30),
            &["ops=flop*24;flip*20;rotate:90*20", "fmt=png"],
        )
        .timeout(30)
        .run();
        outcome.assert_all_ok();
    }

    #[test]
    fn a_long_chain_of_extracts_works() {
        let outcome = Attack::bytes(
            "png",
            &solid_png(40, 30),
            &["ops=extract:0,0,40,30*64", "fmt=png"],
        )
        .timeout(30)
        .run();
        outcome.assert_all_ok();
    }

    // Each operation adds a level of recursion when the pipeline is evaluated
    // and when the result is released, in C, on whatever thread runs the
    // pipeline. About 1400 queued flips is enough to overflow a 512 KB stack
    // (macOS worker threads); about 5000 overflows 8 MB (Linux main thread).
    // Anything that builds a Sharp from a list of user-chosen steps can be
    // crashed with it. Node's sharp can't queue this many: its rotate, flip
    // and flop are single settings.
    #[test]
    fn thousands_of_chained_operations_must_not_crash() {
        for ops in [
            "ops=flop*20000",
            "ops=flip*20000",
            "ops=rotate:90*20000",
            "ops=extract:0,0,40,30*20000",
        ] {
            let outcome = Attack::bytes("png", &solid_png(40, 30), &[ops, "fmt=png"])
                .timeout(60)
                .run();
            assert_eq!(
                outcome.termination,
                Termination::Clean,
                "{ops}: {:?}",
                outcome.termination
            );
        }
    }

    // The output size is whatever the caller asks for, and nothing caps it. A
    // 1 x 1000 image resized to 5000 wide keeps its aspect ratio and becomes
    // 5000 x 5,000,000 (25 billion pixels), from a 70 byte PNG and a modest
    // `resize_width`. Memory grows with the compressed output, about 100 MB/s,
    // until the process is killed. sharp does the same.
    #[test]
    fn requesting_gigapixel_output_is_refused() {
        let narrow = solid_png(1, 1000);
        for (name, args) in [
            ("aspect ratio blow-up", vec!["ops=resize:5000x", "fmt=png"]),
            (
                "100000 x 100000 upscale",
                vec!["ops=resize:100000x100000", "fmt=png"],
            ),
            (
                "10,000,000 x 10,000,000 contain",
                vec!["ops=resize:10000000x10000000", "fit=contain", "fmt=png"],
            ),
        ] {
            let outcome = Attack::bytes(name, &narrow, &args)
                .timeout(10)
                .max_rss_mb(1000)
                .run();
            assert!(
                matches!(outcome.termination, Termination::Clean),
                "{name}: {:?} after {:?}, {} MB",
                outcome.termination,
                outcome.elapsed,
                outcome.peak_rss_mb
            );
            assert!(!outcome.only().ok, "{name} was accepted");
        }
    }

    // `limit_input_pixels` counts pixels but not their size. A 16383 x 16383
    // 16-bit RGBA PNG is allowed by default (268 million pixels, 2 GB decoded)
    // and any operation that needs random access holds all of it. The
    // repro below is scaled to 6000 x 6000, which a caller who thinks of 36
    // million pixels as "small" would allow: about 290 MB for a 1 MB upload,
    // per concurrent pipeline.
    #[test]
    #[ignore = "LIMITATION: rotate, flip and auto_orient hold the image in memory, bounded only by limit_input_pixels, as in sharp"]
    fn rotating_a_large_sixteen_bit_image_stays_within_a_memory_budget() {
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 6000, 6000);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Sixteen);
            encoder.set_compression(png::Compression::Fastest);
            let mut writer = encoder.write_header().unwrap();
            let mut stream = writer.stream_writer().unwrap();
            let row = vec![0u8; 6000 * 8];
            for _ in 0..6000 {
                stream.write_all(&row).unwrap();
            }
            stream.finish().unwrap();
        }
        let outcome = Attack::bytes(
            "png",
            &png,
            &["limit=36000000", "ops=rotate:90;resize:100x100", "fmt=jpeg"],
        )
        .timeout(60)
        .max_rss_mb(2000)
        .run();
        outcome.assert_all_ok();
        assert!(
            outcome.peak_rss_mb < 100,
            "{} MB for a {} KB upload",
            outcome.peak_rss_mb,
            png.len() / 1024
        );
    }
}

// ---------------------------------------------------------------------------
// Side effects
// ---------------------------------------------------------------------------

mod side_effects {
    use super::*;

    // libvips logs warnings through GLib, which writes them to stderr: from
    // inside a server, one bad upload produces lines such as
    // "VIPS-WARNING **: 12:27:13.047: Image width is zero in IHDR". Sizes that
    // overflow also print "GLib-GObject-CRITICAL". Node's sharp silences
    // these with its own log handler.
    #[test]
    fn bad_input_does_not_write_to_stderr() {
        let files = vec![
            ("zero width".to_string(), png_claiming(0, 10, 8, 2)),
            ("truncated".to_string(), seed("plain.png")[..600].to_vec()),
            (
                "damaged jpeg".to_string(),
                seed("baseline.jpg")[..300].to_vec(),
            ),
        ];
        let outcome = Attack::many_bytes(files, &["failon=none", "fmt=png"]).run();
        outcome.assert_survived();
        assert!(
            outcome.stderr.trim().is_empty(),
            "stderr: {}",
            outcome.stderr.trim()
        );
    }

    #[test]
    fn overflowing_sizes_do_not_write_to_stderr() {
        let outcome = Attack::bytes(
            "png",
            &solid_png(8, 8),
            &["ops=resize:2147483647x2147483647", "fmt=png"],
        )
        .run();
        outcome.assert_survived();
        assert!(
            outcome.stderr.trim().is_empty(),
            "stderr: {}",
            outcome.stderr.trim()
        );
    }

    // libvips reports problems in headers as warnings and then fails without
    // an error message, so the error carries no reason.
    #[test]
    fn load_errors_say_what_is_wrong() {
        for (name, bytes) in [
            ("zero width png", png_claiming(0, 10, 8, 2)),
            ("png with a bad header type", {
                let mut png = seed("plain.png");
                png[12] = b'X';
                png
            }),
        ] {
            let error = Sharp::from_bytes(bytes).to_vec().unwrap_err().to_string();
            assert!(!error.contains("no details"), "{name}: {error}");
        }
    }

    #[test]
    fn errors_name_the_stage_that_failed() {
        let error = Sharp::from_bytes(b"not an image at all".to_vec())
            .to_vec()
            .unwrap_err();
        assert!(
            matches!(
                error,
                SharpError::Vips {
                    operation: "load",
                    ..
                }
            ),
            "{error:?}"
        );
        assert!(matches!(
            Sharp::from_bytes(Vec::<u8>::new()).to_vec(),
            Err(SharpError::InvalidArgument(_))
        ));
    }
}

// ---------------------------------------------------------------------------
// Many hostile inputs at once
// ---------------------------------------------------------------------------

mod concurrency {
    use super::*;

    /// Everything but SVG, whose damaged files can't be parsed on two threads at once.
    fn raster_seeds() -> impl Iterator<Item = &'static (&'static str, &'static [u8])> + Clone {
        SEEDS.iter().filter(|(name, _)| !name.ends_with(".svg"))
    }

    #[test]
    fn damaged_inputs_on_many_threads_all_come_back_without_deadlock_or_panic() {
        let handles: Vec<_> = (0..8)
            .map(|thread| {
                std::thread::spawn(move || {
                    let mut finished = 0;
                    for (index, (name, bytes)) in raster_seeds().cycle().take(60).enumerate() {
                        let mut bytes = bytes.to_vec();
                        let at = (index * 31 + thread * 7) % bytes.len();
                        if index % 2 == 0 {
                            bytes.truncate(at);
                        } else {
                            bytes[at] ^= 0xa5;
                        }
                        let result = Sharp::from_bytes(bytes)
                            .fail_on(FailOn::Warning)
                            .resize(8, 8)
                            .png()
                            .to_vec();
                        // Whatever the answer, it must be well formed.
                        if let Err(error) = &result {
                            assert!(!error.to_string().is_empty(), "{name}");
                        }
                        finished += 1;
                    }
                    finished
                })
            })
            .collect();
        for handle in handles {
            assert_eq!(handle.join().unwrap(), 60);
        }
    }

    #[cfg(feature = "tokio")]
    #[tokio::test]
    async fn damaged_inputs_through_the_async_api_fail_cleanly() {
        let tasks: Vec<_> = (0..24)
            .map(|index| {
                let (_, seed) = raster_seeds().nth(index % raster_seeds().count()).unwrap();
                let mut bytes = seed.to_vec();
                bytes.truncate(seed.len() / 2 + index);
                tokio::spawn(Sharp::from_bytes(bytes).resize(8, 8).png().to_vec_async())
            })
            .collect();
        for task in tasks {
            let _ = task.await.expect("the task must not panic");
        }
    }
}
