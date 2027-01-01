//! Finds libvpx and makes the bindings to it.
//!
//! `VPX_LIB_DIR` and `VPX_INCLUDE_DIR` name it where there is no pkg-config.

use std::env;
use std::path::PathBuf;

const HEADERS: &str = "#include <vpx/vp8cx.h>\n#include <vpx/vp8dx.h>\n\
                       #include <vpx/vpx_decoder.h>\n#include <vpx/vpx_encoder.h>\n";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=VPX_LIB_DIR");
    println!("cargo:rerun-if-env-changed=VPX_INCLUDE_DIR");

    let includes = if let Some(dir) = env::var_os("VPX_LIB_DIR") {
        println!("cargo:rustc-link-search=native={}", PathBuf::from(dir).display());
        println!("cargo:rustc-link-lib=vpx");
        env::var_os("VPX_INCLUDE_DIR").map(PathBuf::from).into_iter().collect()
    } else {
        pkg_config::probe_library("vpx").expect("libvpx (on Debian: libvpx-dev)").include_paths
    };

    let bindings = bindgen::builder()
        .header_contents("vpx.h", HEADERS)
        .clang_args(includes.iter().map(|dir| format!("-I{}", dir.display())))
        .allowlist_item("^[vV].*")
        .rustified_enum("^v.*")
        .generate_comments(false)
        .layout_tests(false)
        .generate()
        .expect("the headers of libvpx can be read");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets it"));
    bindings.write_to_file(out.join("ffi.rs")).expect("the bindings can be written");
}
