fn main() {
    let icon_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icon.ico");
    println!("cargo:rerun-if-changed={}", icon_path.display());

    #[cfg(windows)]
    {
        let mut resources = winresource::WindowsResource::new();
        let icon = icon_path.to_string_lossy().into_owned();
        resources.set_icon(&icon);
        resources.set("ProductName", "Pirsa");
        resources.set("FileDescription", "Pirsa");
        resources.set("CompanyName", "Pirsa contributors");
        resources.set("LegalCopyright", "MIT License");
        resources.set("OriginalFilename", "pirsa.exe");
        resources.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        resources.set("FileVersion", env!("CARGO_PKG_VERSION"));

        resources
            .compile()
            .expect("failed to compile Windows icon resources");
    }
}
