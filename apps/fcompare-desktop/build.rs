// Embed the icon into the Windows executable (Explorer, shortcuts, Alt-Tab).
// Build scripts are compiled for the host; gate on the actual target as well.
#[cfg(windows)]
fn main() {
    println!("cargo:rerun-if-changed=assets/fcompare.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/fcompare.ico")
            .set("ProductName", "fcompare")
            .set(
                "FileDescription",
                "fcompare — featherweight compare toolbox",
            )
            .set("CompanyName", "fcompare contributors")
            .compile()
            .expect("failed to embed the Windows icon");
    }
}

#[cfg(not(windows))]
fn main() {}
