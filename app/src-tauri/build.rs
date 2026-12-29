fn main() {
    // 只換圖示時也要重做執行檔的資源。
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
