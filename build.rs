fn main() {
    println!("cargo:rerun-if-changed=assets/wave.ico");
    #[cfg(windows)]
    if std::path::Path::new("assets/wave.ico").exists() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/wave.ico");
        res.set("ProductName", "Wave");
        res.set("FileDescription", "Wave Browser");
        res.compile().expect("failed to embed icon");
    }
}
