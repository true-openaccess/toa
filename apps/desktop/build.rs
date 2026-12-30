fn main() {
    println!("cargo:rerun-if-changed=../viewer-ui");
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
