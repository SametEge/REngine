//! Icon and version details for Explorer, and a program that starts on a clean Windows.
fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=oyun.ico");
    println!("cargo:rerun-if-changed=build.rs");
    let target = |name: &str| std::env::var(format!("CARGO_CFG_TARGET_{name}"));
    if target("OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("oyun.ico")
            .set("ProductName", "REngine game")
            .set("FileDescription", "REngine game")
            .compile_for("rengine_player")?;
    }
    if target("ENV").as_deref() == Ok("msvc") {
        // Name the debug file without its folder.
        println!("cargo:rustc-link-arg-bins=/PDBALTPATH:%_PDB%");
        // A new Windows has the universal C runtime but not vcruntime140.dll, which belongs to
        // a separate download. Take that small part from the static library instead.
        for library in [
            "libvcruntimed",
            "vcruntime",
            "vcruntimed",
            "libcmtd",
            "msvcrt",
            "msvcrtd",
            "libucrt",
            "libucrtd",
        ] {
            println!("cargo:rustc-link-arg-bins=/NODEFAULTLIB:{library}.lib");
        }
        for library in ["libcmt", "libvcruntime", "ucrt"] {
            println!("cargo:rustc-link-arg-bins=/DEFAULTLIB:{library}.lib");
        }
    }
    Ok(())
}
