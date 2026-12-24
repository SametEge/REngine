//! The program that Setup carries, and the icon, version details and manifest of Setup itself.
use std::{env, fs, io, path::PathBuf};

/// The same icon as the editor.
const ICON: &str = "../../crates/rengine_editor/kanat.ico";
/// The line of `LICENSE-MIT` with both licenses, as in the editor.
const COPYRIGHT: &str = "Copyright (c) 2026 REngine contributors. MIT OR Apache-2.0";

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=setup.manifest");
    println!("cargo:rerun-if-changed={ICON}");
    carry()?;
    let target = |name: &str| env::var(format!("CARGO_CFG_TARGET_{name}"));
    if target("OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .set_manifest_file("setup.manifest")
            .set("ProductName", "REngine")
            .set("FileDescription", "REngine Setup")
            .set("CompanyName", "Samet Ege")
            .set("LegalCopyright", COPYRIGHT)
            .set("OriginalFilename", "REngine-Setup.exe")
            .compile_for("rengine_setup")?;
    }
    if target("ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/PDBALTPATH:%_PDB%");
        // Take libraries only from Windows and never from the folder of downloads, where a
        // foreign file with the name of a system library could lie beside Setup.
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    Ok(())
}

/// Put the archive of the packaging command into the program. Every other build carries nothing
/// and says so.
fn carry() -> io::Result<()> {
    println!("cargo:rerun-if-env-changed=RENGINE_PACKAGE");
    let out = env::var_os("OUT_DIR")
        .map(PathBuf::from)
        .unwrap_or_default();
    let package = env::var_os("RENGINE_PACKAGE").map(PathBuf::from);
    for name in ["package.json", "package.zip"] {
        let place = out.join(name);
        if let Some(folder) = &package {
            let source = folder.join(name);
            println!("cargo:rerun-if-changed={}", source.display());
            fs::copy(source, place)?;
        } else {
            fs::write(place, [])?;
        }
    }
    Ok(())
}
