// Embeds the icon and version details in SketchLoads.exe on Windows (as SketchFlow does).
fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/sketchloads.ico");
        res.set("ProductName", "SketchLoads");
        res.set("FileDescription", "SketchLoads");
        res.set("CompanyName", "Mohamed Mustafa");
        res.set("LegalCopyright", "© 2026 Mohamed Mustafa");
        if let Err(e) = res.compile() {
            println!("cargo:warning=icon resource not embedded: {}", e);
        }
    }
}
