//! On Windows, gives the executable its icon (`icon/anubus_icon.ico`) and its
//! name in Explorer's properties. Nothing elsewhere.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../icon/anubus_icon.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../icon/anubus_icon.ico");
        res.set("ProductName", "Anubus");
        res.set("FileDescription", "Anubus: a classic Macintosh emulator");
        // No resource compiler on this host: the build goes on without
        // the icon, and says so.
        if let Err(e) = res.compile() {
            println!("cargo:warning=no Windows icon resource: {e}");
        }
    }
}
