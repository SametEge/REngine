//! Embed the Kanat icon for Explorer, application shortcuts and native windows.
fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=kanat.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("kanat.ico")
            .set("ProductName", "REngine")
            .set("FileDescription", "REngine")
            .compile_for("rengine_editor")?;
    }
    Ok(())
}
