//! Two jobs:
//! 1. Turn `seeds/manifest.tsv` into a Rust table that embeds every seed image.
//! 2. Let the fuzz binaries find the bundled libvips, which the sharp-rs-sys build
//!    script copies next to them (a dependency can't set an rpath itself).

use std::env;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=seeds/manifest.tsv");
    println!("cargo:rerun-if-changed=build.rs");

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let seeds = manifest_dir.join("seeds");
    let manifest = fs::read_to_string(seeds.join("manifest.tsv")).expect("seeds/manifest.tsv");

    let mut table = String::from("pub static SEEDS: &[Seed] = &[\n");
    for line in manifest.lines().filter(|line| !line.trim().is_empty()) {
        let fields: Vec<&str> = line.split('\t').collect();
        let [file, kind, width, height, orientation] = fields[..] else {
            panic!("bad manifest line: {line}");
        };
        let kind = match kind {
            "jpeg" => "Jpeg",
            "png" => "Png",
            "webp" => "Webp",
            "avif" => "Avif",
            "gif" => "Gif",
            "tiff" => "Tiff",
            "svg" => "Svg",
            other => panic!("unknown kind {other}"),
        };
        println!("cargo:rerun-if-changed=seeds/{file}");
        writeln!(
            table,
            "    Seed {{ name: {file:?}, kind: Kind::{kind}, width: {width}, height: {height}, \
             orientation: {orientation}, bytes: include_bytes!({path:?}) }},",
            path = seeds.join(file).display().to_string(),
        )
        .unwrap();
    }
    table.push_str("];\n");
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("seeds.rs"),
        table,
    )
    .unwrap();

    let origin = if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        "@executable_path"
    } else {
        "$ORIGIN"
    };
    println!("cargo:rustc-link-arg-bins=-Wl,-rpath,{origin}");

    // With `cargo fuzz`, which always passes `--target`, sharp-rs-sys leaves the
    // library in `<profile>/build/` rather than next to the binaries. Point there too.
    // (This is a local fuzzing convenience; the path is absolute on purpose.)
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    if let Some(build_dir) = out_dir.ancestors().nth(3) {
        println!(
            "cargo:rustc-link-arg-bins=-Wl,-rpath,{}",
            build_dir.display()
        );
    }
}
