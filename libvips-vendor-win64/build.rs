use std::env;
use std::path::PathBuf;

fn main() {
    let dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let vendor_dir = PathBuf::from(dir).join("vendor");
    
    // Export standard paths to dependent crates
    println!("cargo:libdir={}", vendor_dir.join("lib").display());
    println!("cargo:bindir={}", vendor_dir.join("bin").display());
}
