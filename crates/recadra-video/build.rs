//! Compiles the HLSL shaders with the compiler that is part of Windows, so shader
//! errors appear at build time and nothing has to be compiled at startup.

use std::env;
use std::ffi::{CString, c_char, c_void};
use std::fs;
use std::path::Path;

/// Entry points as (file, function, profile).
const SHADERS: &[(&str, &str, &str)] = &[
    ("layer", "vs_layer", "vs_5_0"),
    ("layer", "ps_sampled", "ps_5_0"),
    ("layer", "ps_bicubic", "ps_5_0"),
    ("layer", "ps_lanczos", "ps_5_0"),
    ("layer", "ps_area", "ps_5_0"),
    ("passes", "vs_full", "vs_5_0"),
    ("passes", "ps_nv12", "ps_5_0"),
    ("passes", "ps_yuy2", "ps_5_0"),
    ("passes", "ps_premultiply", "ps_5_0"),
    ("passes", "ps_color_correction", "ps_5_0"),
    ("passes", "ps_chroma_key", "ps_5_0"),
    ("passes", "ps_sharpen", "ps_5_0"),
    ("passes", "ps_transition", "ps_5_0"),
    ("passes", "ps_luma", "ps_5_0"),
    ("passes", "ps_chroma", "ps_5_0"),
];

#[repr(C)]
struct Blob {
    vtable: *const BlobVtable,
}

#[repr(C)]
struct BlobVtable {
    query_interface: *const c_void,
    add_ref: *const c_void,
    release: unsafe extern "system" fn(*mut Blob) -> u32,
    pointer: unsafe extern "system" fn(*mut Blob) -> *const u8,
    size: unsafe extern "system" fn(*mut Blob) -> usize,
}

#[link(name = "d3dcompiler")]
unsafe extern "system" {
    fn D3DCompile(
        source: *const c_void,
        source_size: usize,
        source_name: *const c_char,
        defines: *const c_void,
        include: *const c_void,
        entry: *const c_char,
        target: *const c_char,
        flags1: u32,
        flags2: u32,
        code: *mut *mut Blob,
        errors: *mut *mut Blob,
    ) -> i32;
}

/// Copies a blob and releases it. Null becomes an empty vector.
fn take(blob: *mut Blob) -> Vec<u8> {
    if blob.is_null() {
        return Vec::new();
    }
    // SAFETY: the compiler returned a valid ID3DBlob, which is released once.
    unsafe {
        let vtable = &*(*blob).vtable;
        let bytes =
            std::slice::from_raw_parts((vtable.pointer)(blob), (vtable.size)(blob)).to_vec();
        (vtable.release)(blob);
        bytes
    }
}

fn main() {
    let dir = Path::new("src/shaders");
    println!("cargo:rerun-if-changed=src/shaders");
    println!("cargo:rerun-if-changed=build.rs");
    let out = env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    const STRICT: u32 = 1 << 11;
    const WARNINGS_ARE_ERRORS: u32 = 1 << 18;
    const OPTIMIZE: u32 = 1 << 15;
    for (file, entry, profile) in SHADERS {
        let path = dir.join(format!("{file}.hlsl"));
        let source = fs::read(&path).expect("shader source is readable");
        let name = CString::new(path.to_str().expect("path is UTF-8")).expect("no zero byte");
        let entry_c = CString::new(*entry).expect("no zero byte");
        let profile_c = CString::new(*profile).expect("no zero byte");
        let (mut code, mut errors) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: all strings are terminated and the source length is passed along.
        // An include pointer of 1 selects the standard file include handler.
        let result = unsafe {
            D3DCompile(
                source.as_ptr().cast(),
                source.len(),
                name.as_ptr(),
                std::ptr::null(),
                std::ptr::without_provenance(1),
                entry_c.as_ptr(),
                profile_c.as_ptr(),
                STRICT | WARNINGS_ARE_ERRORS | OPTIMIZE,
                0,
                &mut code,
                &mut errors,
            )
        };
        let messages = take(errors);
        if result < 0 {
            panic!(
                "{entry} in {file}.hlsl:\n{}",
                String::from_utf8_lossy(&messages)
            );
        }
        fs::write(Path::new(&out).join(format!("{entry}.cso")), take(code))
            .expect("OUT_DIR is writable");
    }
}
