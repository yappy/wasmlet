fn main() {
    println!("cargo:rerun-if-env-changed=WASM_PACK_VERSION");
    if let Ok(version) = std::env::var("WASM_PACK_VERSION") {
        println!("cargo:rustc-env=WASM_PACK_VERSION={}", version.trim());
    }
}
