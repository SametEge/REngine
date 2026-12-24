//! Icon, version details and manifest for Windows, and a program that starts on a clean Windows.

/// The line of `LICENSE-MIT` with both licenses.
const COPYRIGHT: &str = "Copyright (c) 2026 REngine contributors. MIT OR Apache-2.0";

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=kanat.ico");
    println!("cargo:rerun-if-changed=rengine.manifest");
    let target = |name: &str| std::env::var(format!("CARGO_CFG_TARGET_{name}"));
    if target("OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("kanat.ico")
            .set_manifest_file("rengine.manifest")
            .set("ProductName", "REngine")
            .set("FileDescription", "REngine")
            .set("CompanyName", "Samet Ege")
            .set("LegalCopyright", COPYRIGHT)
            .set("OriginalFilename", "rengine_editor.exe")
            .compile_for("rengine_editor")?;
    }
    if target("ENV").as_deref() == Ok("msvc") {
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
        // The program names its debug file. Without this the folder of the builder is part of it.
        println!("cargo:rustc-link-arg-bins=/PDBALTPATH:%_PDB%");
    }
    Ok(())
}
