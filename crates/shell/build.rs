fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/mickyview.ico");
        res.set("ProductName", "MickyView");
        res.set("FileDescription", "MickyView Windows Shell Thumbnail Provider (PSD/PDF)");
        res.set("LegalCopyright", "MickyView (MIT License)");
        if let Err(e) = res.compile() {
            println!("cargo:warning=winresource failed: {e}");
        }
    }
    println!("cargo:rerun-if-changed=../../assets/mickyview.ico");
}
