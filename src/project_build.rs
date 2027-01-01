// SPDX-License-Identifier: GPL-3.0-only
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    sync::mpsc,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use fractal_engine_runtime::core::components::script_runtime;

pub type EngineFingerprint = (u64, SystemTime);

pub fn find_engine_root() -> Result<PathBuf> {
    let is_engine = |path: &Path| {
        path.join("Cargo.toml").is_file()
            && path.join("src/build.rs").is_file()
            && path.join("script-library/Cargo.toml").is_file()
    };
    if let Some(path) = std::env::var_os("FRACTAL_ENGINE_DIR") {
        let path = PathBuf::from(path)
            .canonicalize()
            .context("Cannot open FRACTAL_ENGINE_DIR")?;
        if !is_engine(&path) {
            bail!("FRACTAL_ENGINE_DIR does not point to the engine source directory.");
        }
        return Ok(path);
    }
    let executable = std::env::current_exe()?;
    if let Some(path) = executable.ancestors().find(|path| is_engine(path)) {
        return Ok(path.to_path_buf());
    }
    let built_from = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if is_engine(&built_from) {
        return Ok(built_from);
    }
    bail!("Cannot find the engine source directory; set FRACTAL_ENGINE_DIR to its location.")
}

pub fn engine_library(engine_root: &Path) -> PathBuf {
    engine_root
        .join("target")
        .join(if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        })
        .join(format!(
            "{}fractal_engine_runtime{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_SUFFIX
        ))
}

pub fn fingerprint(path: &Path) -> Result<EngineFingerprint> {
    let metadata = fs::metadata(path)
        .with_context(|| format!("Cannot inspect engine library '{}'", path.display()))?;
    Ok((metadata.len(), metadata.modified()?))
}

pub fn cached_scripts(
    project: &Path,
    fingerprint: EngineFingerprint,
    engine: &Path,
) -> Result<PathBuf> {
    let time = fingerprint.1.duration_since(UNIX_EPOCH)?;
    let version = format!(
        "{}-{}-{}",
        fingerprint.0,
        time.as_secs(),
        time.subsec_nanos()
    );
    let library = script_runtime::built_library_path(engine);
    let name = library
        .file_name()
        .context("Script library has no filename")?;
    Ok(project
        .join(".fractal")
        .join("scripts")
        .join(version)
        .join(name))
}

fn copy_atomic(source: &Path, destination: &Path) -> Result<()> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let parent = destination.parent().context("Destination has no parent")?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(
        ".script-{}-{}.tmp",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let mut created = false;
    let result = (|| -> Result<()> {
        let mut input = File::open(source)?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        created = true;
        io::copy(&mut input, &mut output)?;
        output.sync_all()?;
        drop(output);
        fs::rename(&temp, destination)?;
        Ok(())
    })();
    if result.is_err()
        && created
        && let Err(error) = fs::remove_file(&temp)
        && error.kind() != io::ErrorKind::NotFound
    {
        eprintln!(
            "Cannot remove temporary build file '{}': {error}",
            temp.display()
        );
    }
    result.with_context(|| format!("Cannot stage scripts at '{}'", destination.display()))
}

fn open_build_lock(engine: &Path) -> Result<File> {
    let directory = engine.join("target");
    fs::create_dir_all(&directory)?;
    Ok(OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("fractal-project-build.lock"))?)
}

pub fn lock_builds(engine: &Path) -> Result<File> {
    let lock = open_build_lock(engine)?;
    lock.lock().context("Cannot acquire project build lock")?;
    Ok(lock)
}

pub fn try_lock_builds(engine: &Path) -> Result<File> {
    let lock = open_build_lock(engine)?;
    lock.try_lock()
        .context("Another project build is in progress; try again")?;
    Ok(lock)
}

#[cfg(test)]
pub fn build_project(
    engine: &Path,
    project: &Path,
    original_engine: EngineFingerprint,
) -> Result<(String, bool)> {
    build_project_with_progress(engine, project, original_engine, &mut |_| {})
}

pub fn run_command(
    command: &mut Command,
    progress: &mut dyn FnMut(&str),
) -> Result<(std::process::ExitStatus, String)> {
    fn read_output<R: Read + Send + 'static>(
        stream: R,
        sender: mpsc::Sender<String>,
    ) -> std::thread::JoinHandle<io::Result<()>> {
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut bytes = Vec::new();
            loop {
                bytes.clear();
                if reader.read_until(b'\n', &mut bytes)? == 0 {
                    return Ok(());
                }
                let line = String::from_utf8_lossy(&bytes).trim_end().to_owned();
                if sender.send(line).is_err() {
                    return Ok(());
                }
            }
        })
    }

    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Cannot start build command")?;
    let (sender, receiver) = mpsc::channel();
    let stdout = read_output(
        child.stdout.take().context("Cannot capture build stdout")?,
        sender.clone(),
    );
    let stderr = read_output(
        child.stderr.take().context("Cannot capture build stderr")?,
        sender.clone(),
    );
    drop(sender);
    let mut output = String::new();
    for line in receiver {
        progress(&line);
        output.push_str(&line);
        output.push('\n');
    }
    for thread in [stdout, stderr] {
        thread
            .join()
            .map_err(|_| anyhow::anyhow!("Build output reader stopped unexpectedly"))?
            .context("Cannot read build output")?;
    }
    Ok((
        child.wait().context("Cannot wait for build command")?,
        output,
    ))
}

pub fn build_project_with_progress(
    engine: &Path,
    project: &Path,
    original_engine: EngineFingerprint,
    progress: &mut dyn FnMut(&str),
) -> Result<(String, bool)> {
    progress("Validating project and waiting for the build lock.");
    crate::project_manager::validate_project(project)?;
    let _lock = lock_builds(engine)?;
    if fingerprint(&engine_library(engine))? != original_engine {
        return Ok((String::new(), true));
    }
    progress("Building engine and project scripts.");
    let mut command = Command::new("cargo");
    command.args([
        "build",
        "--package",
        "fractal-engine-runtime",
        "--package",
        "fractal-user-scripts",
        "--color",
        "never",
    ]);
    if cfg!(feature = "editor") {
        command.args([
            "--features",
            "fractal-engine-runtime/editor,fractal-user-scripts/editor",
        ]);
    }
    command
        .args(script_runtime::compile_profile_args())
        .env("FRACTAL_PROJECT_DIR", project)
        .env("CARGO_TARGET_DIR", engine.join("target"))
        .env_remove("CARGO_BUILD_TARGET")
        .current_dir(engine);
    let (status, text) = run_command(&mut command, progress)?;
    if !status.success() {
        bail!("Build failed ({status}):\n{text}");
    }
    if fingerprint(&engine_library(engine))? != original_engine {
        return Ok((text, true));
    }
    let destination = cached_scripts(project, original_engine, engine)?;
    progress("Caching the compiled project scripts.");
    copy_atomic(&script_runtime::built_library_path(engine), &destination)?;
    Ok((text, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_output_is_reported_as_it_is_read() {
        let mut lines = Vec::new();
        let (status, output) = run_command(Command::new("rustc").arg("--version"), &mut |line| {
            lines.push(line.to_owned())
        })
        .unwrap();
        assert!(status.success());
        assert!(!lines.is_empty());
        assert!(lines[0].starts_with("rustc "));
        assert!(output.contains(&lines[0]));
    }

    #[test]
    #[ignore = "builds scripts for two separate projects"]
    fn project_builds_discover_only_the_selected_project_scripts() {
        let directory = std::env::temp_dir().join(format!(
            "fractal-project-build-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&directory).unwrap();
        let engine = Path::new(env!("CARGO_MANIFEST_DIR"));
        let first = crate::project_manager::create_project(&directory.join("first")).unwrap();
        let second = crate::project_manager::create_project(&directory.join("second")).unwrap();
        let source = |name: &str| {
            format!(
                r#"
            use std::any::Any;
            use serde::{{Deserialize, Serialize}};
            use crate::core::components::script_runtime::{{ScriptComponent, register_script_component}};
            #[derive(Default, Deserialize, Serialize)]
            pub struct TestScript;
            pub const COMPONENT_NAME: &str = "{name}";
            impl ScriptComponent for TestScript {{
                fn as_any(&self) -> &dyn Any {{ self }}
            }}
            register_script_component!(TestScript);
        "#
            )
        };
        fs::write(first.join("res/first.rs"), source("First Project Script")).unwrap();
        fs::write(
            second.join("res/second.rs"),
            source("Second Project Script"),
        )
        .unwrap();
        let engine_fingerprint = fingerprint(&engine_library(engine)).unwrap();
        let mut scene = fractal_engine_runtime::core::scene::Scene::new();
        for (project, expected, other) in [
            (&first, "First Project Script", "Second Project Script"),
            (&second, "Second Project Script", "First Project Script"),
        ] {
            let (_, engine_changed) = build_project(engine, project, engine_fingerprint).unwrap();
            assert!(!engine_changed, "engine library changed while building");
            let library = cached_scripts(project, engine_fingerprint, engine).unwrap();
            script_runtime::load_library(engine, &library).unwrap();
            let names = script_runtime::component_names();
            assert!(names.iter().any(|name| name == expected));
            assert!(!names.iter().any(|name| name == other));
            if expected == "First Project Script" {
                let object = scene.create_object("Scripted object");
                object.add_boxed_component(
                    script_runtime::create_component(expected).unwrap().unwrap(),
                );
                assert!(script_runtime::validate_scene_scripts(&scene).is_ok());
            } else {
                let error = script_runtime::validate_scene_scripts(&scene).unwrap_err();
                assert!(error.contains("Scripted object"));
                assert!(error.contains("no longer available"));
            }
        }
        fs::remove_dir_all(&directory).unwrap();
    }
}
