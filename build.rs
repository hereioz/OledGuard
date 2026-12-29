fn main() {
    println!("cargo:rerun-if-changed=assets");
    winresource::WindowsResource::new()
        .set_icon_with_id("assets/icon.ico", "1")
        .set_manifest_file("assets/app.manifest")
        .set("ProductName", "OLED Guard")
        .set("FileDescription", "OLED Guard")
        .set("OriginalFilename", "OledGuard.exe")
        .compile()
        .expect("embedding the icon and manifest failed");
}
