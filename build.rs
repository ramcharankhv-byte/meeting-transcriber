use std::{env, fs, path::PathBuf};

// Links Moonshine into our program and puts onnxruntime.dll next to the .exe.
fn main() {
    let lib = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("vendor/moonshine/lib");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-link-search=native={}", lib.display());
    for name in ["moonshine", "moonshine-utils", "bin-tokenizer", "ort-utils"] {
        println!("cargo:rustc-link-lib=static={name}");
    }
    println!("cargo:rustc-link-lib=dylib=onnxruntime");

    // Windows ships its own, older onnxruntime.dll. A copy beside the .exe is found first.
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let profile = env::var("PROFILE").unwrap();
    let exe_dir = out.ancestors().find(|dir| dir.ends_with(&profile)).unwrap();
    fs::copy(lib.join("onnxruntime.dll"), exe_dir.join("onnxruntime.dll")).unwrap();
}
