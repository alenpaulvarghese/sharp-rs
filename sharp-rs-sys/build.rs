//! Locates libvips and tells Cargo how to link it, trying in order:
//!
//! 1. `LIBVIPS_DIR`: an explicit directory holding the shared library.
//! 2. The `bundled` feature: a checksum-pinned prebuilt from the same npm packages
//!    Node's `sharp` installs. This is the build that's been tested and fuzzed, so
//!    it's preferred to whatever version happens to be on the machine.
//! 3. `pkg-config`: a system install (`brew install vips`, `apt install libvips-dev`).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=LIBVIPS_DIR");

    // docs.rs has no network access and never links anything.
    if env::var_os("DOCS_RS").is_some() {
        return;
    }

    if let Some(dir) = env::var_os("LIBVIPS_DIR") {
        link_dir(Path::new(&dir));
        return;
    }

    #[cfg(feature = "bundled")]
    if bundled::link() {
        return;
    }

    if let Ok(library) = pkg_config::Config::new()
        .atleast_version("8.15")
        .probe("vips")
    {
        if let Some(dir) = library.link_paths.first() {
            println!("cargo:libdir={}", dir.display());
        }
        return;
    }

    panic!(
        "libvips not found: no prebuilt was used and pkg-config has no `vips` >= 8.15.\n\
         Install libvips, set LIBVIPS_DIR to the directory holding it, or enable `bundled`."
    );
}

/// Emits link directives for the libvips shared library in `dir` (or `dir/lib`).
fn link_dir(dir: &Path) {
    let lib_dir = if dir.join("lib").is_dir() {
        dir.join("lib")
    } else {
        dir.to_path_buf()
    };
    let names: Vec<String> = fs::read_dir(&lib_dir)
        .unwrap_or_else(|e| panic!("cannot read libvips directory {}: {e}", lib_dir.display()))
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    let has = |name: &str| names.iter().any(|n| n == name);

    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:libdir={}", lib_dir.display());

    let lib = if has("libvips.lib") {
        "libvips" // MSVC searches for the literal `<name>.lib`.
    } else if has("vips.lib") || has("libvips.dylib") || has("libvips.so") {
        "vips"
    } else if let Some(versioned) = names.iter().find(|n| is_versioned_cpp_lib(n)) {
        link_unversioned_alias(&lib_dir, versioned);
        "vips-cpp"
    } else {
        panic!("no libvips shared library found in {}", lib_dir.display());
    };
    println!("cargo:rustc-link-lib=dylib={lib}");

    // sharp's prebuilts statically contain GLib; a stock libvips install does not.
    if names
        .iter()
        .any(|n| n.starts_with("libgobject-2.0") || n.starts_with("gobject-2.0"))
    {
        println!("cargo:rustc-link-lib=dylib=gobject-2.0");
        println!("cargo:rustc-link-lib=dylib=glib-2.0");
    }
}

fn is_versioned_cpp_lib(name: &str) -> bool {
    name.starts_with("libvips-cpp.") && (name.ends_with(".dylib") || name.contains(".so."))
}

/// `-lvips-cpp` needs an unversioned file name, which the prebuilts don't ship.
/// The binary still records the versioned name at link time, so only the linker sees this.
fn link_unversioned_alias(lib_dir: &Path, versioned: &str) {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("link");
    fs::create_dir_all(&out_dir).unwrap();

    let extension = if versioned.ends_with(".dylib") {
        "dylib"
    } else {
        "so"
    };
    let alias = out_dir.join(format!("libvips-cpp.{extension}"));
    let _ = fs::remove_file(&alias);

    let target = lib_dir.join(versioned);
    fs::hard_link(&target, &alias)
        .or_else(|_| fs::copy(&target, &alias).map(|_| ()))
        .unwrap_or_else(|e| panic!("cannot create {}: {e}", alias.display()));

    println!("cargo:rustc-link-search=native={}", out_dir.display());
}

#[cfg(feature = "bundled")]
mod bundled {
    use super::link_dir;
    use sha2::{Digest, Sha256};
    use std::env;
    use std::fs;
    use std::io::Read;
    use std::path::{Path, PathBuf};

    /// `@img/sharp-libvips-*` release; contains libvips 8.18.7.
    const VERSION: &str = "1.3.4";
    const MAX_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;

    /// Rust target -> npm package and the SHA-256 of its tarball.
    const PREBUILTS: &[(&str, &str, &str)] = &[
        (
            "aarch64-apple-darwin",
            "sharp-libvips-darwin-arm64",
            "e8350e62344d027995ef46cdd97a5ea1c88bc54ab82ab8c3fcb0c076d839675f",
        ),
        (
            "x86_64-apple-darwin",
            "sharp-libvips-darwin-x64",
            "02a59a80669f04591bb050398e3fe2aa1a736624339e6aeafb9a7f33d3599b4f",
        ),
        (
            "x86_64-unknown-linux-gnu",
            "sharp-libvips-linux-x64",
            "e371cb713fc8822c96a0d3fb60a3d092799d0aefab6d7f1fb3b72d8d75f1d109",
        ),
        (
            "aarch64-unknown-linux-gnu",
            "sharp-libvips-linux-arm64",
            "495e6c63c797c6b080a9dbd827a8cc0790b77f8f7d5d82f1764dadfc5068a845",
        ),
        (
            "x86_64-unknown-linux-musl",
            "sharp-libvips-linuxmusl-x64",
            "c6312802c16511458a1cf3d990c3e2b9dba555932caf297025ba0bec34ee5cbe",
        ),
        (
            "aarch64-unknown-linux-musl",
            "sharp-libvips-linuxmusl-arm64",
            "d98395f7aa0f73e5f7306bdff30af7c310d15d9e003addbc36efb3c6613bfa59",
        ),
        (
            "x86_64-pc-windows-msvc",
            "sharp-libvips-win32-x64",
            "3d6d4c909ffcf72d70b7d42a29fd8c69b71fd8afa786ce46cd88ebadfd187114",
        ),
        (
            "aarch64-pc-windows-msvc",
            "sharp-libvips-win32-arm64",
            "f06011a56e6e50684c6b9e410b877edc7a7731d6273643619b7965dc2bdcde23",
        ),
    ];

    /// Returns false if this target has no prebuilt, so a system install can be tried.
    pub fn link() -> bool {
        let target = env::var("TARGET").unwrap();
        let Some((_, package, sha256)) = PREBUILTS.iter().find(|(t, _, _)| *t == target) else {
            return false;
        };

        // musl binaries are static by default, which can't load a shared library.
        // CARGO_CFG_TARGET_FEATURE omits that default, so require the explicit opt-out;
        // without it the build succeeds but the binary fails at runtime.
        let rustflags = env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_default();
        if target.ends_with("-musl") && !rustflags.contains("-crt-static") {
            panic!(
                "the bundled libvips is a shared library, which `{target}` can't link by default.\n\
                 Build with RUSTFLAGS=\"-C target-feature=-crt-static\"."
            );
        }

        let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
        // OUT_DIR is <target-dir>[/<triple>]/<profile>/build/<pkg-hash>/out
        let profile_dir = out_dir
            .ancestors()
            .nth(3)
            .expect("unexpected OUT_DIR layout");
        // Shared across profiles so debug and release don't each download it.
        let cache_dir = profile_dir
            .parent()
            .unwrap_or(profile_dir)
            .join("libvips-prebuilt");

        let tarball = fetch(package, sha256, &cache_dir);
        let lib_dir = out_dir.join("libvips");
        unpack(&tarball, &lib_dir);
        link_dir(&lib_dir);

        // Windows finds DLLs next to the executable, and this gives Linux and
        // macOS deployments one directory to ship from (see the README).
        copy_runtime_libs(&lib_dir, profile_dir);
        true
    }

    fn fetch(package: &str, sha256: &str, cache_dir: &Path) -> Vec<u8> {
        let file_name = format!("{package}-{VERSION}.tgz");
        let cached = cache_dir.join(&file_name);
        if let Ok(bytes) = fs::read(&cached) {
            if hex_sha256(&bytes) == sha256 {
                return bytes;
            }
        }

        let url = format!("https://registry.npmjs.org/@img/{package}/-/{file_name}");
        let bytes = ureq::get(&url)
            .call()
            .and_then(|mut response| {
                response
                    .body_mut()
                    .with_config()
                    .limit(MAX_DOWNLOAD_BYTES)
                    .read_to_vec()
            })
            .unwrap_or_else(|e| {
                panic!(
                    "failed to download prebuilt libvips from {url}: {e}\n\
                     If this machine is offline, install libvips or set LIBVIPS_DIR."
                )
            });

        let actual = hex_sha256(&bytes);
        if actual != sha256 {
            panic!("checksum mismatch for {url}: expected {sha256}, got {actual}");
        }

        // Write-then-rename so an interrupted build can't leave a partial cache entry.
        fs::create_dir_all(cache_dir).unwrap();
        let partial = cache_dir.join(format!("{file_name}.{}.partial", std::process::id()));
        fs::write(&partial, &bytes).unwrap();
        fs::rename(&partial, &cached).unwrap();
        bytes
    }

    fn hex_sha256(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// Extracts the shared libraries from `package/lib`, ignoring everything else.
    fn unpack(tarball: &[u8], lib_dir: &Path) {
        let _ = fs::remove_dir_all(lib_dir);
        fs::create_dir_all(lib_dir).unwrap();

        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(tarball));
        for entry in archive.entries().expect("invalid prebuilt tarball") {
            let mut entry = entry.expect("invalid prebuilt tarball");
            let path = entry.path().expect("invalid prebuilt tarball").into_owned();
            let Ok(relative) = path.strip_prefix("package/lib") else {
                continue;
            };
            let Some(name) = relative.to_str().filter(|name| is_library_file(name)) else {
                continue;
            };
            let mut contents = Vec::with_capacity(entry.size() as usize);
            entry
                .read_to_end(&mut contents)
                .expect("invalid prebuilt tarball");
            fs::write(lib_dir.join(name), contents).unwrap();
        }
    }

    /// Also rejects anything nested, so the archive can't write outside `lib_dir`.
    fn is_library_file(name: &str) -> bool {
        !name.contains(['/', '\\'])
            && (name.ends_with(".dylib")
                || name.ends_with(".dll")
                || name.ends_with(".lib")
                || name.contains(".so."))
    }

    fn copy_runtime_libs(lib_dir: &Path, dest_dir: &Path) {
        let pid = std::process::id();
        for entry in fs::read_dir(lib_dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap();
            if path.extension().is_some_and(|extension| extension != "lib") {
                let dest = dest_dir.join(name);
                if files_identical(&path, &dest) {
                    continue;
                }
                let partial = dest_dir.join(format!("{}.{pid}.partial", name.to_string_lossy()));
                fs::copy(&path, &partial).unwrap();
                if let Err(err) = fs::rename(&partial, &dest) {
                    let _ = fs::remove_file(&partial);
                    if !files_identical(&path, &dest) {
                        panic!("cannot place {}: {err}", dest.display());
                    }
                }
            }
        }
    }

    fn files_identical(a: &Path, b: &Path) -> bool {
        let (Ok(meta_a), Ok(meta_b)) = (fs::metadata(a), fs::metadata(b)) else {
            return false;
        };
        if meta_a.len() != meta_b.len() {
            return false;
        }
        matches!((fs::read(a), fs::read(b)), (Ok(bytes_a), Ok(bytes_b)) if bytes_a == bytes_b)
    }
}
