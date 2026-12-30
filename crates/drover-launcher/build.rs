use std::env;

fn main() {
    println!("cargo:rerun-if-changed=../../assets/AppIcon.ico");
    // Marks the shim; must match SHIM_IMAGE_VERSION in drover-common
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/VERSION:17490.20310");
    }

    #[cfg(windows)]
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/AppIcon.ico");
        res.compile().expect("failed to compile Windows resources");
    }
}
