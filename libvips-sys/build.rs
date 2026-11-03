use std::env;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    // 1. Try system pkg-config first
    if pkg_config::Config::new().atleast_version("8.10").probe("vips").is_ok() {
        println!("cargo:warning=Using system-installed libvips via pkg-config");
        return;
    }

    // 2. Fallback to vendor crate
    println!("cargo:warning=System libvips not found. Using pre-bundled vendor crate...");

    let lib_dir = env::var("DEP_VIPS_VENDOR_LIBDIR").expect(
        "Failed to find DEP_VIPS_VENDOR_LIBDIR. Is the vendor crate missing for your target?"
    );

    // Tell rustc where to find the static/dynamic libraries
    println!("cargo:rustc-link-search=native={}", lib_dir);
    println!("cargo:rustc-link-lib=vips");

    let target = env::var("TARGET").unwrap();
    if target.contains("windows") {
        println!("cargo:rustc-link-lib=glib-2.0");
        println!("cargo:rustc-link-lib=gobject-2.0");
    }
}
