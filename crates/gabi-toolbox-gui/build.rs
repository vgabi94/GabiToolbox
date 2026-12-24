fn main() {
    println!("cargo:rerun-if-changed=../../assets/toolbox.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut rc = winresource::WindowsResource::new();
        rc.set_icon("../../assets/toolbox.ico")
            .set("FileDescription", "Gabi's Toolbox")
            .set("ProductName", "Gabi's Toolbox")
            .set("LegalCopyright", "Copyright © 2026 Gabriel-Eugen Vaduva");
        // MS resource compiler takes apostrophes literally inside double quotes.
        let path =
            std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("toolbox.rc");
        rc.write_resource_file(&path).unwrap();
        let data = std::fs::read_to_string(&path).unwrap().replace("\\'", "'");
        std::fs::write(&path, data).unwrap();
        rc.set_resource_file(path.to_str().unwrap())
            .compile()
            .unwrap();
    }
}
