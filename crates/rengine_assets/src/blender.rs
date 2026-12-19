//! Local Blender jobs. Call from a bounded background worker only.
//!
//! The assistant selects a preset or an existing model. Only the compiled-in script,
//! sanitized geometry, a fixed file layout and bounded numeric values reach Blender.
//! Startup flags are defense in depth. This process is not an OS sandbox.

use std::{
    env, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use thiserror::Error;

use crate::{MAX_GLB_BYTES, Model, ModelError};

mod export;

/// Shape names supported when creating a new Blender model.
pub const SHAPES: &[&str] = &[
    "torus", "monkey", "cone", "cylinder", "sphere", "cube", "crate", "barrel",
];

/// Failures safe to surface without disclosing the host setup or Blender logs.
#[derive(Debug, Error)]
pub enum BlenderError {
    /// No executable was found in a trusted install location.
    #[error(
        "Blender was not found. Install Blender 4.2 or newer or set RENGINE_BLENDER to its executable"
    )]
    Missing,
    /// A tool argument exceeded the supported domain.
    #[error("unknown Blender preset or invalid dimensions")]
    InvalidJob,
    /// The local process or its temporary storage was unavailable.
    #[error("could not run the local Blender worker")]
    Unavailable,
    /// The worker did not complete within its deadline.
    #[error("Blender job timed out")]
    Timeout,
    /// Blender exited unsuccessfully or did not create its expected output.
    #[error("Blender could not complete this job. Check the version and glTF add-on")]
    Failed,
    /// Invalid input data or output produced by Blender.
    #[error(transparent)]
    Model(#[from] ModelError),
}

impl From<io::Error> for BlenderError {
    fn from(_: io::Error) -> Self {
        Self::Unavailable
    }
}

fn executable() -> Result<PathBuf, BlenderError> {
    if let Some(path) = env::var_os("RENGINE_BLENDER") {
        let path = PathBuf::from(path);
        if path.is_absolute()
            && path.is_file()
            && path.file_name()
                == Some(std::ffi::OsStr::new(if cfg!(windows) {
                    "blender.exe"
                } else {
                    "blender"
                }))
        {
            return Ok(path);
        }
        return Err(BlenderError::Missing);
    }
    #[cfg(windows)]
    {
        let root = PathBuf::from(env::var_os("ProgramFiles").ok_or(BlenderError::Missing)?)
            .join("Blender Foundation");
        let candidates = fs::read_dir(root).map_err(|_| BlenderError::Missing)?;
        if let Some(path) = candidates
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("Blender "))
            .map(|entry| entry.path().join("blender.exe"))
            .filter(|path| path.is_absolute() && path.is_file())
            .max()
        {
            return Ok(path);
        }
    }
    #[cfg(not(windows))]
    for name in [
        "/Applications/Blender.app/Contents/MacOS/Blender",
        "/usr/bin/blender",
        "/usr/local/bin/blender",
        "/opt/blender/blender",
    ] {
        if Path::new(name).is_file() {
            return Ok(PathBuf::from(name));
        }
    }
    Err(BlenderError::Missing)
}

fn wait(mut child: Child, deadline: Duration) -> Result<(), BlenderError> {
    let start = Instant::now();
    let outcome = loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err(BlenderError::Failed),
            Err(_) => break BlenderError::Unavailable,
            Ok(None) if start.elapsed() >= deadline => break BlenderError::Timeout,
            Ok(None) => thread::sleep(Duration::from_millis(40)),
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    Err(outcome)
}

fn run(dir: &Path, task: &str, height: f32, ratio: f32) -> Result<(), BlenderError> {
    let script = dir.join("bridge.py");
    fs::write(&script, include_bytes!("blender/bridge.py"))?;
    let mut command = Command::new(executable()?);
    command
        .current_dir(dir)
        .env_clear()
        .env("HOME", dir)
        .env("USERPROFILE", dir)
        .env("TEMP", dir)
        .env("TMP", dir)
        .env("TMPDIR", dir)
        .env("APPDATA", dir)
        .env("LOCALAPPDATA", dir)
        .env("BLENDER_USER_RESOURCES", dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .args([
            "--background",
            "--factory-startup",
            "--disable-autoexec",
            "--offline-mode",
            "--python-exit-code",
            "1",
            "--python",
        ])
        .arg(script)
        .args(["--", task, &height.to_string(), &ratio.to_string()]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        for name in ["SystemRoot", "WINDIR"] {
            if let Some(value) = env::var_os(name) {
                command.env(name, value);
            }
        }
    }
    wait(
        command.spawn()?,
        Duration::from_secs(if task == "check" { 30 } else { 120 }),
    )
}

fn output(path: PathBuf, limit: usize) -> Result<Vec<u8>, BlenderError> {
    let metadata = fs::symlink_metadata(&path).map_err(|_| BlenderError::Failed)?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return Err(BlenderError::Failed);
    }
    let mut result = Vec::new();
    fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut result)?;
    if result.is_empty() || result.len() > limit {
        return Err(BlenderError::Failed);
    }
    Ok(result)
}

/// Probe Blender, including the glTF operators, and return its display version.
pub fn check() -> Result<String, BlenderError> {
    let dir = tempfile::tempdir()?;
    run(dir.path(), "check", 1.0, 1.0)?;
    let version = output(dir.path().join("version.txt"), 64)?;
    let version = std::str::from_utf8(&version).map_err(|_| BlenderError::Failed)?;
    if !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(BlenderError::Failed);
    }
    Ok(format!("Blender {version}"))
}

/// Create a preset or optimize a static GLB. Height is in meters, ratio is the
/// target fraction of triangles to keep. A provided input supersedes the preset.
/// The result is a new validated GLB. The source and the user's open Blender session
/// stay untouched.
pub fn process(
    input: Option<&[u8]>,
    shape: &str,
    height: f32,
    ratio: f32,
) -> Result<Vec<u8>, BlenderError> {
    if !(0.01..=1000.).contains(&height)
        || !(0.01..=1.).contains(&ratio)
        || (input.is_none() && !SHAPES.contains(&shape))
    {
        return Err(BlenderError::InvalidJob);
    }
    let dir = tempfile::tempdir()?;
    let task = if let Some(bytes) = input {
        let model = Model::from_glb(bytes)?;
        fs::write(dir.path().join("input.glb"), export::encode(&model)?)?;
        "optimize"
    } else {
        shape
    };
    run(dir.path(), task, height, ratio)?;
    let bytes = output(dir.path().join("output.glb"), MAX_GLB_BYTES)?;
    let model = Model::from_glb(&bytes)?;
    if (model.size()[1] - height).abs() > 0.001 * height {
        return Err(BlenderError::Failed);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_jobs_fail_before_starting_blender() {
        for (shape, height, ratio) in [
            ("../path", 1., 1.),
            ("cube", f32::NAN, 1.),
            ("barrel", 1., 0.),
        ] {
            assert!(matches!(
                process(None, shape, height, ratio),
                Err(BlenderError::InvalidJob)
            ));
        }
        assert!(matches!(
            process(Some(b"bad"), "", 1., 1.),
            Err(BlenderError::Model(_))
        ));
    }

    #[test]
    fn sanitized_copy_retains_embedded_base_color() -> Result<(), BlenderError> {
        let original = Model::from_glb(&crate::glb::tests::textured_quad()?)?;
        let result = Model::from_glb(&export::encode(&original)?)?;
        assert_eq!(result.size(), original.size());
        assert_eq!(result.indices(), original.indices());
        assert_eq!(result.textures(), original.textures());
        assert_eq!(result.vertices()[0].uv, original.vertices()[0].uv);
        assert_eq!(result.vertices()[0].color, original.vertices()[0].color);
        Ok(())
    }

    #[test]
    #[ignore = "requires Blender 4.2 or newer with glTF support"]
    fn native_blender_textured_copy() -> Result<(), BlenderError> {
        let input = crate::glb::tests::textured_quad()?;
        let original = Model::from_glb(&input)?;
        let output = process(Some(&input), "", 2., 1.)?;
        let result = Model::from_glb(&output)?;
        assert_eq!(result.triangles(), original.triangles());
        assert_eq!(result.parts()[0].texture, Some(0));
        assert_eq!(result.textures(), original.textures());
        assert!((result.size()[1] - 2.).abs() < 1e-4);
        for v in result.vertices() {
            assert!((v.uv[0] - v.position[0] - 0.5).abs() < 1e-5);
            assert!((v.uv[1] + v.position[1] - 0.5).abs() < 1e-5);
            assert!((v.color[0] - 0.8).abs() < 0.005);
            assert!((v.color[1] - 0.5).abs() < 0.005);
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires Blender 4.2 or newer with glTF support"]
    fn native_blender_roundtrip() -> Result<(), BlenderError> {
        eprintln!("Testing {}", check()?);
        for shape in SHAPES {
            let bytes = process(None, shape, 2., 1.)?;
            let original = Model::from_glb(&bytes)?;
            eprintln!(
                "{shape}: {} triangles, {:?} m",
                original.triangles(),
                original.size()
            );
            if matches!(*shape, "barrel" | "crate") {
                let first = original.vertices()[0].color;
                assert!(original.vertices().iter().any(|v| v.color != first));
            }
            if *shape == "torus" {
                let optimized = process(Some(&bytes), "", 1.5, 0.5)?;
                let result = Model::from_glb(&optimized)?;
                assert!(result.triangles() < original.triangles());
                assert!((result.size()[1] - 1.5).abs() < 1e-4);
            }
        }
        Ok(())
    }
}
