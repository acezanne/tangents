//! Windows only: embeds the app icon (`assets/tangents.ico`, drawn by `src/app_icon.rs`) and a
//! little version info into `tangents.exe`, so it shows in Explorer, the taskbar and Alt-Tab.
//!
//! On every other target this does nothing. A missing resource compiler is a warning, not an
//! error: the executable still links, without its icon.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/tangents.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/tangents.ico")
        .set("ProductName", "tangents")
        .set("FileDescription", "tangents")
        .set("OriginalFilename", "tangents.exe")
        .set("InternalName", "tangents");
    if let Err(e) = res.compile() {
        println!("cargo:warning=tangents.exe built without its icon: {e}");
    }
}
