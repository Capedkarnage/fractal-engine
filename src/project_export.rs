use std::{
    fs, io,
    path::{Component, Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

use anyhow::{Context, Result, bail};
use engine::{ProjectSettings, StartupScene};

use crate::{project_build, project_manager};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ExportTarget {
    #[default]
    Linux,
    Windows,
}

impl ExportTarget {
    pub fn folder(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Windows => "windows",
        }
    }

    pub fn destination(project: &Path, target: ExportTarget) -> Result<PathBuf> {
        let base = project.join("export");
        match fs::symlink_metadata(&base) {
            Ok(metadata) if !metadata.file_type().is_dir() => {
                bail!("The project export path must be a non-symlink directory.");
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&base).context("Cannot create the project export folder")?;
            }
            Err(error) => return Err(error).context("Cannot inspect the project export folder"),
        }
        Ok(base.join(target.folder()))
    }

    fn triple(self) -> &'static str {
        match self {
            Self::Linux => "x86_64-unknown-linux-gnu",
            Self::Windows => "x86_64-pc-windows-gnu",
        }
    }

    fn files(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Linux => (
                "fractal-game",
                "libengine.so",
                "libfractal_user_scripts.so",
                ".so",
            ),
            Self::Windows => (
                "fractal-game.exe",
                "engine.dll",
                "fractal_user_scripts.dll",
                ".dll",
            ),
        }
    }
}

fn validate_main_scene(project: &Path) -> Result<()> {
    let settings = ProjectSettings::load_optional(project.join(ProjectSettings::FILE_NAME))?
        .context("The project has no project.fproj")?;
    let StartupScene::File(scene) = settings.startup_scene else {
        bail!("Set a main scene in the asset browser before exporting.");
    };
    let path = Path::new(&scene);
    if path.components().next() != Some(Component::Normal("res".as_ref()))
        || path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        bail!("The main scene must be inside the project's res directory.");
    }
    let root = project.join("res").canonicalize()?;
    let scene = project
        .join(path)
        .canonicalize()
        .context("Cannot find the main scene")?;
    if !scene.starts_with(root) || !scene.is_file() {
        bail!("The main scene must be a file inside the project's res directory.");
    }
    Ok(())
}

fn run_cargo(
    engine: &Path,
    project: &Path,
    args: &[&str],
    target: ExportTarget,
    progress: &mut dyn FnMut(&str),
) -> Result<String> {
    let mut command = Command::new("cargo");
    command
        .args(args)
        .env("FRACTAL_PROJECT_DIR", project)
        .env("CARGO_TARGET_DIR", engine.join("target"))
        .current_dir(engine);
    #[cfg(target_os = "linux")]
    if target == ExportTarget::Windows
        && std::env::var_os("CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER").is_none()
    {
        command.env(
            "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER",
            "x86_64-w64-mingw32-gcc",
        );
    }
    let _ = target;
    let (status, text) = project_build::run_command(&mut command, progress)?;
    if !status.success() {
        bail!(
            "Export build failed ({}). Install the {} Rust target and its linker.\n{text}",
            status,
            target.triple()
        );
    }
    Ok(text)
}

fn rust_std_library(target: ExportTarget) -> Result<PathBuf> {
    let output = Command::new("rustc")
        .args(["--print", "target-libdir", "--target", target.triple()])
        .output()
        .context("Cannot locate the Rust target libraries")?;
    if !output.status.success() {
        bail!(
            "Cannot locate Rust target libraries: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let directory = PathBuf::from(String::from_utf8(output.stdout)?.trim());
    let suffix = target.files().3;
    let mut matches = Vec::new();
    for entry in fs::read_dir(&directory).with_context(|| {
        format!(
            "Rust target libraries are missing at '{}'",
            directory.display()
        )
    })? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if (name.starts_with("libstd-") || name.starts_with("std-")) && name.ends_with(suffix) {
            matches.push(entry.path());
        }
    }
    match matches.as_slice() {
        [path] => Ok(path.clone()),
        _ => bail!(
            "Expected one Rust standard library for {}, found {}.",
            target.triple(),
            matches.len()
        ),
    }
}

fn windows_runtime_library(name: &str) -> Result<PathBuf> {
    if let Some(directory) = std::env::var_os("FRACTAL_WINDOWS_RUNTIME_DIR") {
        let path = PathBuf::from(directory).join(name);
        if path.is_file() {
            return Ok(path);
        }
        bail!("Windows runtime library '{}' is missing.", path.display());
    }
    let linker =
        std::env::var_os("CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER").unwrap_or_else(|| {
            if cfg!(target_os = "windows") {
                "gcc".into()
            } else {
                "x86_64-w64-mingw32-gcc".into()
            }
        });
    for argument in [
        format!("-print-file-name={name}"),
        "-print-prog-name=ld".to_owned(),
    ] {
        let output = Command::new(&linker)
            .arg(argument)
            .output()
            .context("Cannot locate the Windows compiler runtime")?;
        if !output.status.success() {
            bail!(
                "The Windows linker could not locate its runtime: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let path = PathBuf::from(String::from_utf8(output.stdout)?.trim());
        if path.components().count() == 1 {
            continue;
        }
        let path = if path.file_name().is_some_and(|file| file == name) {
            path
        } else {
            path.parent().unwrap_or_else(|| Path::new("")).join(name)
        };
        if path.is_file() {
            return Ok(path);
        }
    }
    bail!("Cannot find {name}; set FRACTAL_WINDOWS_RUNTIME_DIR to the MinGW runtime DLL directory.")
}

#[cfg(test)]
pub fn export(
    engine: &Path,
    project: &Path,
    destination: &Path,
    target: ExportTarget,
    replace: bool,
) -> Result<String> {
    export_with_progress(engine, project, destination, target, replace, &mut |_| {})
}

pub fn export_with_progress(
    engine: &Path,
    project: &Path,
    destination: &Path,
    target: ExportTarget,
    replace: bool,
    progress: &mut dyn FnMut(&str),
) -> Result<String> {
    progress("Validating project and main scene.");
    let project = project_manager::validate_project(project)?;
    validate_main_scene(&project)?;
    if let Ok(metadata) = fs::symlink_metadata(destination) {
        if !metadata.file_type().is_dir() {
            bail!("The export destination is not a directory.");
        }
        if !replace {
            bail!("The export destination already exists; confirm replacement first.");
        }
    }
    let name = destination
        .file_name()
        .context("Choose a destination folder name")?;
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .context("The export destination's parent folder must exist")?;
    let resources = project.join("res").canonicalize()?;
    if parent.starts_with(&resources) {
        bail!("The export destination cannot be inside the project's res directory.");
    }
    let destination = parent.join(name);

    let _lock = project_build::lock_builds(engine)?;
    let triple = target.triple();
    progress(&format!("Building the {triple} game runtime."));
    let mut output = run_cargo(
        engine,
        &project,
        &[
            "build",
            "--release",
            "--target",
            triple,
            "--package",
            "engine",
            "--lib",
            "--bin",
            "fractal-game",
            "--color",
            "never",
        ],
        target,
        progress,
    )?;
    progress(&format!("Building the {triple} project scripts."));
    output.push_str(&run_cargo(
        engine,
        &project,
        &[
            "build",
            "--release",
            "--target",
            triple,
            "--package",
            "fractal-user-scripts",
            "--lib",
            "--color",
            "never",
        ],
        target,
        progress,
    )?);
    let standard_library = rust_std_library(target)?;
    let built = engine.join("target").join(triple).join("release");
    let (executable, engine_library, scripts, _) = target.files();

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let staging = parent.join(format!(
        ".fractal-export-{}-{}",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&staging).context("Cannot create the export staging directory")?;
    let new_export = staging.join("new");
    let result = (|| -> Result<()> {
        progress("Packaging game runtime and libraries.");
        fs::create_dir(&new_export)?;
        for file in [executable, engine_library, scripts] {
            fs::copy(built.join(file), new_export.join(file))
                .with_context(|| format!("Cannot package '{file}'"))?;
        }
        if target == ExportTarget::Windows {
            for name in ["libgcc_s_seh-1.dll", "libwinpthread-1.dll"] {
                fs::copy(windows_runtime_library(name)?, new_export.join(name))
                    .with_context(|| format!("Cannot package '{name}'"))?;
            }
        }
        fs::copy(
            &standard_library,
            new_export.join(standard_library.file_name().unwrap()),
        )?;
        fs::copy(
            project.join(ProjectSettings::FILE_NAME),
            new_export.join(ProjectSettings::FILE_NAME),
        )?;
        progress("Compressing and obfuscating project resources.");
        engine::core::resource_pack::write_pack(
            &project.join("res"),
            &new_export.join(engine::core::resource_pack::FILE_NAME),
        )?;
        let native = cfg!(target_arch = "x86_64")
            && match target {
                ExportTarget::Linux => cfg!(target_os = "linux"),
                ExportTarget::Windows => cfg!(target_os = "windows"),
            };
        if native {
            progress("Checking the packaged game and main scene.");
            let check = Command::new(new_export.join(executable))
                .arg("--self-check")
                .env_remove("LD_LIBRARY_PATH")
                .output()
                .context("Cannot validate the exported game")?;
            if !check.status.success() {
                bail!(
                    "The exported game failed validation:\n{}",
                    String::from_utf8_lossy(&check.stderr)
                );
            }
        }
        let previous = staging.join("previous");
        progress("Installing the completed export.");
        let had_previous = match fs::symlink_metadata(&destination) {
            Ok(metadata) if !metadata.file_type().is_dir() => {
                bail!("The export destination is not a directory.");
            }
            Ok(_) if !replace => {
                bail!("The export destination already exists; confirm replacement first.")
            }
            Ok(_) => {
                fs::rename(&destination, &previous).context("Cannot move the previous export")?;
                true
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.into()),
        };
        if let Err(error) = fs::rename(&new_export, &destination) {
            if had_previous {
                fs::rename(&previous, &destination).with_context(|| {
                    format!(
                        "Cannot restore the previous export; it remains at '{}'",
                        previous.display()
                    )
                })?;
            }
            return Err(error).context("Cannot install the new export");
        }
        Ok(())
    })();
    if !(result.is_err() && staging.join("previous").exists())
        && let Err(error) = fs::remove_dir_all(&staging)
        && error.kind() != io::ErrorKind::NotFound
    {
        let warning = format!(
            "warning: Cannot remove export staging folder '{}': {error}",
            staging.display()
        );
        progress(&warning);
        eprintln!("{warning}");
    }
    result.with_context(|| format!("Export failed for '{}'", destination.display()))?;
    Ok(format!(
        "Exported to '{}'.\n{output}",
        destination.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "fractal-export-test-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn project(&self) -> PathBuf {
            let project = project_manager::create_project(&self.0.join("project")).unwrap();
            let mut settings =
                ProjectSettings::load_optional(project.join(ProjectSettings::FILE_NAME))
                    .unwrap()
                    .unwrap();
            settings.startup_scene = StartupScene::File("res/main.fscn".to_owned());
            settings
                .save(project.join(ProjectSettings::FILE_NAME))
                .unwrap();
            fs::write(project.join("res/smoke.rs"), r#"
                use std::any::Any;
                use serde::{Deserialize, Serialize};
                use crate::core::components::script_runtime::{ScriptComponent, register_script_component};
                #[derive(Default, Deserialize, Serialize)]
                pub struct ExportSmoke;
                pub const COMPONENT_NAME: &str = "Export Smoke Script";
                impl ScriptComponent for ExportSmoke {
                    fn as_any(&self) -> &dyn Any { self }
                }
                register_script_component!(ExportSmoke);
            "#).unwrap();
            let engine = Path::new(env!("CARGO_MANIFEST_DIR"));
            let fingerprint =
                project_build::fingerprint(&project_build::engine_library(engine)).unwrap();
            let (_, changed) = project_build::build_project(engine, &project, fingerprint).unwrap();
            assert!(
                !changed,
                "engine library changed while building the test project"
            );
            let library = project_build::cached_scripts(&project, fingerprint, engine).unwrap();
            engine::core::components::script_runtime::load_library(engine, &library).unwrap();
            let mut scene = engine::core::scene::Scene::new();
            let object = scene.create_object("Exported Scene");
            object.add_boxed_component(
                engine::core::components::script_runtime::create_component("Export Smoke Script")
                    .unwrap()
                    .unwrap(),
            );
            scene.save(project.join("res/main.fscn")).unwrap();
            project
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            if let Err(error) = fs::remove_dir_all(&self.0) {
                eprintln!(
                    "Cannot remove test directory '{}': {error}",
                    self.0.display()
                );
            }
        }
    }

    #[test]
    fn exports_use_project_platform_folders() {
        let directory = TestDirectory::new();
        let project = project_manager::create_project(&directory.0.join("project")).unwrap();
        assert_eq!(
            ExportTarget::destination(&project, ExportTarget::Linux).unwrap(),
            project.join("export/linux")
        );
        assert_eq!(
            ExportTarget::destination(&project, ExportTarget::Windows).unwrap(),
            project.join("export/windows")
        );
    }

    #[test]
    fn export_requires_a_main_scene_and_does_not_overwrite() {
        let directory = TestDirectory::new();
        let project = project_manager::create_project(&directory.0.join("project")).unwrap();
        assert!(validate_main_scene(&project).is_err());
        let settings_path = project.join(ProjectSettings::FILE_NAME);
        let mut settings = ProjectSettings::load_optional(&settings_path)
            .unwrap()
            .unwrap();
        settings.startup_scene = StartupScene::File("../outside.fscn".to_owned());
        settings.save(&settings_path).unwrap();
        assert!(validate_main_scene(&project).is_err());
        fs::write(project.join("res/main.fscn"), "valid path").unwrap();
        settings.startup_scene = StartupScene::File("res/main.fscn".to_owned());
        settings.save(&settings_path).unwrap();
        assert!(validate_main_scene(&project).is_ok());
        let output = directory.0.join("existing");
        fs::create_dir(&output).unwrap();
        fs::write(output.join("keep"), "original").unwrap();
        assert!(
            export(
                Path::new(env!("CARGO_MANIFEST_DIR")),
                &project,
                &output,
                ExportTarget::Linux,
                false,
            )
            .is_err()
        );
        assert_eq!(fs::read_to_string(output.join("keep")).unwrap(), "original");
    }

    #[test]
    #[ignore = "builds a complete Linux release"]
    fn exports_and_runs_linux_game() {
        let directory = TestDirectory::new();
        let project = directory.project();
        let destination = directory.0.join("linux");
        export(
            Path::new(env!("CARGO_MANIFEST_DIR")),
            &project,
            &destination,
            ExportTarget::Linux,
            false,
        )
        .unwrap();
        let output = Command::new(destination.join("fractal-game"))
            .arg("--self-check")
            .current_dir(&directory.0)
            .env_remove("LD_LIBRARY_PATH")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "status: {}; stdout: {}; stderr: {}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("Export Smoke Script"));
        assert!(
            destination
                .join(engine::core::resource_pack::FILE_NAME)
                .is_file()
        );
        assert!(!destination.join("res").exists());
        fs::write(
            destination.join("previous-export"),
            "keep until replacement succeeds",
        )
        .unwrap();
        #[cfg(target_os = "linux")]
        {
            std::os::unix::fs::symlink("main.fscn", project.join("res/link")).unwrap();
            assert!(
                export(
                    Path::new(env!("CARGO_MANIFEST_DIR")),
                    &project,
                    &destination,
                    ExportTarget::Linux,
                    true,
                )
                .is_err()
            );
            assert!(destination.join("previous-export").is_file());
            fs::remove_file(project.join("res/link")).unwrap();
        }
        export(
            Path::new(env!("CARGO_MANIFEST_DIR")),
            &project,
            &destination,
            ExportTarget::Linux,
            true,
        )
        .unwrap();
        assert!(!destination.join("previous-export").exists());
        assert!(
            destination
                .join(engine::core::resource_pack::FILE_NAME)
                .is_file()
        );
    }

    #[test]
    #[ignore = "cross-builds a complete Windows release"]
    fn exports_windows_game() {
        let directory = TestDirectory::new();
        let project = directory.project();
        let destination = directory.0.join("windows");
        export(
            Path::new(env!("CARGO_MANIFEST_DIR")),
            &project,
            &destination,
            ExportTarget::Windows,
            false,
        )
        .unwrap();
        for file in [
            "fractal-game.exe",
            "engine.dll",
            "fractal_user_scripts.dll",
            "libgcc_s_seh-1.dll",
            "libwinpthread-1.dll",
            engine::core::resource_pack::FILE_NAME,
        ] {
            assert!(destination.join(file).is_file(), "{file}");
        }
        let imports = Command::new("x86_64-w64-mingw32-objdump")
            .args(["-p"])
            .arg(destination.join("fractal-game.exe"))
            .output()
            .unwrap();
        assert!(imports.status.success());
        assert!(String::from_utf8_lossy(&imports.stdout).contains("engine.dll"));
        #[cfg(target_os = "linux")]
        {
            let prefix = directory.0.join("wine");
            let output = Command::new("timeout")
                .args(["90s", "wine"])
                .arg(destination.join("fractal-game.exe"))
                .arg("--self-check")
                .current_dir(&directory.0)
                .env("WINEPREFIX", &prefix)
                .env("WINEARCH", "win64")
                .env("WINEDEBUG", "-all,+loaddll")
                .env("WINEDLLOVERRIDES", "mscoree,mshtml=")
                .env("DISPLAY", "")
                .output()
                .expect("run the Windows game with Wine");
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                output.status.success(),
                "status: {}; stdout: {}; stderr: {}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                stderr
                    .chars()
                    .rev()
                    .take(10000)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect::<String>()
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("Export Smoke Script"));
            let waited = Command::new("timeout")
                .args(["30s", "wineserver", "-w"])
                .env("WINEPREFIX", &prefix)
                .status()
                .unwrap();
            assert!(waited.success(), "Wine processes did not exit");
        }
    }
}
