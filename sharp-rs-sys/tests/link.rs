use sharp_rs_sys::{vips_init, vips_version};

#[test]
fn links_and_initializes_libvips() {
    let name = std::ffi::CString::new("sharp-rs-sys-test").unwrap();
    unsafe {
        assert_eq!(vips_init(name.as_ptr()), 0);
        let (major, minor) = (vips_version(0), vips_version(1));
        assert!(
            (major, minor) >= (8, 15),
            "unexpected libvips {major}.{minor}"
        );
    }
}
