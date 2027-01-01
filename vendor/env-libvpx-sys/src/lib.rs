//! Bindings to libvpx.
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, improper_ctypes)]
#![allow(unsafe_op_in_unsafe_fn, clippy::all)]

pub use vpx_codec_err_t::*;

/// How VP9 spreads the quality over a picture. The public headers lack it.
#[repr(i32)]
pub enum AQ_MODE {
    NO_AQ = 0,
    VARIANCE_AQ = 1,
    COMPLEXITY_AQ = 2,
    CYCLIC_REFRESH_AQ = 3,
    EQUATOR360_AQ = 4,
    LOOKAHEAD_AQ = 5,
}

include!(concat!(env!("OUT_DIR"), "/ffi.rs"));
