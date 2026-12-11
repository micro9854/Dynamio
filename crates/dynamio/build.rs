fn main() {
    slint_build::compile("ui/main.slint").expect("Slint UI failed to compile");

    // Windows: the app icon and version info shown in Explorer, Task Manager and the installer.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=../../packaging/dynamio.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../packaging/dynamio.ico")
            .set("ProductName", "Dynamio")
            .set("FileDescription", "Dynamio desktop shell")
            .set("LegalCopyright", "MIT OR Apache-2.0");
        res.compile().expect("could not embed the Windows resources");
    }
}
