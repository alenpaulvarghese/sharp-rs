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

    /// `@img/sharp-libvips-*` release.
    const VERSION: &str = "1.3.5";
    const MAX_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;

    /// Rust target -> npm package and the SHA-256 of its tarball.
    const PREBUILTS: &[(&str, &str, &str)] = &[
        (
            "aarch64-apple-darwin",
            "sharp-libvips-darwin-arm64",
            "621dcd7e48eabaa250f822f6cba9aabc77fc1349c448e1c2e46837c9049f4e70",
        ),
        (
            "x86_64-apple-darwin",
            "sharp-libvips-darwin-x64",
            "7738f7ad3b97c4ff5bbb9ccc272e71717ba7b55c224fdd30fedfbf5a3ede20d4",
        ),
        (
            "x86_64-unknown-linux-gnu",
            "sharp-libvips-linux-x64",
            "608d489355053a22215a3f6cf0f5741f907c3b5ff38b7fb5c9f4e84e8298e008",
        ),
        (
            "aarch64-unknown-linux-gnu",
            "sharp-libvips-linux-arm64",
            "f84ec2e063e030d8aaa223f6461b01788544a8aac4b989d7e33b0c6e3797bc1b",
        ),
        (
            "armv7-unknown-linux-gnueabihf",
            "sharp-libvips-linux-arm",
            "c91d56b600270fc6d8e04d9f48ace7c19f396223c51701a6b6f14637df585219",
        ),
        (
            "riscv64gc-unknown-linux-gnu",
            "sharp-libvips-linux-riscv64",
            "48cad5a9fe74f8c42e34d450046f8590054065e5a9e15938351c3b681845c055",
        ),
        (
            "powerpc64le-unknown-linux-gnu",
            "sharp-libvips-linux-ppc64",
            "29baae2bbcfc9925479c78c217d6b627d35abcf616d414193712d97c3865abce",
        ),
        (
            "s390x-unknown-linux-gnu",
            "sharp-libvips-linux-s390x",
            "7a54b969b7566cbf453f55197b590be66815a4f535647cda22442cfd461fd8ca",
        ),
        (
            "x86_64-unknown-linux-musl",
            "sharp-libvips-linuxmusl-x64",
            "477d52ada4f4eb410c65d38c4593c998c0f85d3433d574ae55d0d9130cb1649e",
        ),
        (
            "aarch64-unknown-linux-musl",
            "sharp-libvips-linuxmusl-arm64",
            "25dcf22711d68d794b89a424e5c9e765527ed5bc8d641ba45d3868c6a84026f7",
        ),
        (
            "x86_64-pc-windows-msvc",
            "sharp-libvips-win32-x64",
            "2075a0d74eab0b2d7ac9aa3f9e32135e97e16012b0e3319962e4a9c0275ce539",
        ),
        (
            "aarch64-pc-windows-msvc",
            "sharp-libvips-win32-arm64",
            "a72cc899066aba39ead5a8f11ffb3f02c25a162d9bbf6b149d4a0bd5656917de",
        ),
        (
            "i686-pc-windows-msvc",
            "sharp-libvips-win32-ia32",
            "2b67b02a998ffabd5d9dde01b05cf126f7ccf41d6e9de339e3370f426e879dc3",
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
        if let Ok(bytes) = fs::read(&cached)
            && hex_sha256(&bytes) == sha256
        {
            return bytes;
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
