// SPDX-License-Identifier: GPL-3.0-only
use egui::{Ui, Window};
use std::{
    cell::RefCell,
    fs,
    io::Write,
    path::{Component as PathComponent, Path, PathBuf},
    rc::Rc,
};

#[cfg(not(target_arch = "wasm32"))]
use std::process::Command;

use crate::core::scene::Scene;

#[derive(Debug, Default)]
pub(super) struct ScriptTools {
    create: Option<Creation>,
    create_directory: PathBuf,
    new_file_name: String,
    status: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Creation {
    Script,
    Folder,
    Scene,
}

pub(super) type ScriptToolsHandle = Rc<RefCell<ScriptTools>>;

pub(super) fn open_script(tools: &ScriptToolsHandle, path: &Path) {
    match open_external_editor(path) {
        Ok(editor) => {
            tools.borrow_mut().status = format!("Opened '{}' in {editor}.", path.display());
        }
        Err(error) => {
            tools.borrow_mut().status = error;
        }
    }
}

pub(super) fn creation_menu(ui: &mut Ui, tools: &ScriptToolsHandle, directory: &Path) {
    for (label, kind, default_name) in [
        ("New Rust Script", Creation::Script, "NewComponent.rs"),
        ("New Folder", Creation::Folder, "New Folder"),
        ("New Scene", Creation::Scene, "New Scene"),
    ] {
        if ui.button(label).clicked() {
            let mut tools = tools.borrow_mut();
            tools.new_file_name = default_name.to_owned();
            tools.create_directory = directory.to_owned();
            tools.create = Some(kind);
            ui.close();
        }
    }
}

pub(super) fn draw(ui: &mut Ui, tools: &ScriptToolsHandle) {
    let mut tools = tools.borrow_mut();
    if !tools.status.is_empty() {
        ui.label(&tools.status);
    }

    let mut create_requested = false;
    if let Some(kind) = tools.create {
        let mut create_open = true;
        let directory = tools.create_directory.clone();
        let new_file_name = &mut tools.new_file_name;
        Window::new(match kind {
            Creation::Script => "Create Rust Script",
            Creation::Folder => "Create Folder",
            Creation::Scene => "Create Scene",
        })
        .id(ui.make_persistent_id(("create_asset", &directory)))
        .open(&mut create_open)
        .show(ui.ctx(), |ui| {
            ui.label(format!(
                "Create in '{}':",
                Path::new("res").join(&directory).display()
            ));
            ui.text_edit_singleline(new_file_name);
            if ui
                .button(if kind == Creation::Script {
                    "Create and Open"
                } else {
                    "Create"
                })
                .clicked()
            {
                create_requested = true;
            }
        });
        if !create_open {
            tools.create = None;
        }
    }
    if create_requested {
        let directory = tools.create_directory.clone();
        match tools.create {
            Some(Creation::Script) => create_script(&mut tools, &directory),
            Some(Creation::Folder) => create_folder(&mut tools, &directory),
            Some(Creation::Scene) => create_scene(&mut tools, &directory),
            None => {}
        }
    }
}

fn create_script(tools: &mut ScriptTools, directory: &Path) {
    let file_name = match normalize_script_file_name(&tools.new_file_name) {
        Ok(file_name) => file_name,
        Err(error) => {
            tools.status = error;
            return;
        }
    };
    let path = Path::new("res").join(directory).join(file_name);
    let source = script_template(&path);
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut file) => match file.write_all(source.as_bytes()) {
            Ok(()) => {
                tools.create = None;
                tools.status = match open_external_editor(&path) {
                    Ok(editor) => {
                        format!("Created '{}' and opened it in {editor}.", path.display())
                    }
                    Err(error) => {
                        format!(
                            "Created '{}', but could not open it: {error}",
                            path.display()
                        )
                    }
                };
            }
            Err(error) => {
                tools.status = format!("Could not write Rust script '{}': {error}", path.display());
            }
        },
        Err(error) => {
            tools.status = format!("Could not create Rust script '{}': {error}", path.display());
        }
    }
}

fn create_folder(tools: &mut ScriptTools, directory: &Path) {
    let name = match normalize_asset_name(&tools.new_file_name) {
        Ok(name) => name,
        Err(error) => {
            tools.status = error;
            return;
        }
    };
    let path = Path::new("res").join(directory).join(name);
    match fs::create_dir(&path) {
        Ok(()) => {
            tools.create = None;
            tools.status = format!("Created folder '{}'.", path.display());
        }
        Err(error) => {
            tools.status = format!("Could not create folder '{}': {error}", path.display());
        }
    }
}

fn create_scene(tools: &mut ScriptTools, directory: &Path) {
    let raw_name = match normalize_asset_name(&tools.new_file_name) {
        Ok(name) => name,
        Err(error) => {
            tools.status = error;
            return;
        }
    };
    let stem = raw_name.strip_suffix(".fscn").unwrap_or(&raw_name);
    let path = Path::new("res")
        .join(directory)
        .join(format!("{stem}.fscn"));

    let scene = Scene::new();
    let contents = match ron::ser::to_string_pretty(&scene, ron::ser::PrettyConfig::default()) {
        Ok(contents) => contents,
        Err(error) => {
            tools.status = format!("Could not serialize scene '{}': {error}", path.display());
            return;
        }
    };

    match fs::write(&path, contents) {
        Ok(()) => {
            tools.create = None;
            tools.status = format!("Created scene '{}'.", path.display());
        }
        Err(error) => {
            tools.status = format!("Could not create scene '{}': {error}", path.display());
        }
    }
}

fn normalize_asset_name(input: &str) -> Result<&str, String> {
    let input = input.trim();
    if input.is_empty() || input.contains(['/', '\\']) {
        return Err("Enter a file name without a directory.".to_owned());
    }
    let path = Path::new(input);
    if path.components().count() != 1
        || !matches!(path.components().next(), Some(PathComponent::Normal(_)))
    {
        return Err("Enter a simple file name.".to_owned());
    }

    Ok(input)
}

fn normalize_script_file_name(input: &str) -> Result<String, String> {
    let input = normalize_asset_name(input)?;
    let path = Path::new(input);
    if path.extension().is_some() {
        if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
        {
            Ok(input.to_owned())
        } else {
            Err("Rust script files must use the .rs extension.".to_owned())
        }
    } else {
        Ok(format!("{input}.rs"))
    }
}

fn script_template(path: &Path) -> String {
    let component_name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("NewComponent");
    let type_name = format!(
        "Script{}",
        component_name
            .split(|character: char| !character.is_ascii_alphanumeric())
            .filter(|part| !part.is_empty())
            .map(|part| {
                let mut characters = part.chars();
                characters
                    .next()
                    .map(|first| first.to_ascii_uppercase().to_string() + characters.as_str())
                    .unwrap_or_default()
            })
            .collect::<String>()
    );
    let display_name = path
        .strip_prefix("res")
        .unwrap_or(path)
        .with_extension("")
        .components()
        .filter_map(|component| match component {
            PathComponent::Normal(part) => Some(part.to_string_lossy().replace(['_', '-'], " ")),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" / ");
    format!(
        r#"use std::{{any::Any, time::Duration}};
use serde::{{Deserialize, Serialize}};
use crate::core::components::script_runtime::{{ScriptComponent, register_script_component}};
use crate::core::scene::Object;

#[derive(Default, Deserialize, Serialize)]
pub struct {type_name};

pub const COMPONENT_NAME: &str = {display_name:?};

impl ScriptComponent for {type_name} {{
    fn as_any(&self) -> &dyn Any {{
        self
    }}

    fn update(&mut self, _object: &Object, _delta: Duration) {{}}
}}
register_script_component!({type_name});
"#
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn open_external_editor(path: &Path) -> Result<String, String> {
    let project_root = std::env::current_dir()
        .map_err(|error| format!("Could not resolve the project path: {error}"))?
        .canonicalize()
        .map_err(|error| format!("Could not resolve the project path: {error}"))?;
    let absolute_path = project_root.join(path);
    let workspace = create_script_workspace(&project_root, &engine_source_root()?)?;
    let mut failures = Vec::new();

    for editor in ["code", "code-insiders", "codium"] {
        match Command::new(editor)
            .arg("--reuse-window")
            .arg(&workspace)
            .arg(&absolute_path)
            .spawn()
        {
            Ok(_) => return Ok(format!("{editor} (project-aware Rust Analyzer workspace)")),
            Err(error) => failures.push(format!("{editor}: {error}")),
        }
    }

    #[cfg(target_os = "linux")]
    let fallback = ("xdg-open", vec![absolute_path.as_os_str().to_owned()]);
    #[cfg(target_os = "macos")]
    let fallback = ("open", vec![absolute_path.as_os_str().to_owned()]);
    #[cfg(target_os = "windows")]
    let fallback = ("explorer", vec![absolute_path.as_os_str().to_owned()]);

    match Command::new(fallback.0).args(fallback.1).spawn() {
        Ok(_) => Ok(fallback.0.to_owned()),
        Err(error) => {
            failures.push(format!("{}: {error}", fallback.0));
            Err(format!(
                "Could not open a Rust editor. Install VS Code or another supported editor. {}",
                failures.join("; ")
            ))
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn engine_source_root() -> Result<PathBuf, String> {
    let is_engine_root = |path: &Path| {
        path.join("Cargo.toml").is_file()
            && path.join("src/build.rs").is_file()
            && path.join("script-library/Cargo.toml").is_file()
    };

    if let Some(path) = std::env::var_os("FRACTAL_ENGINE_DIR") {
        let path = PathBuf::from(path)
            .canonicalize()
            .map_err(|error| format!("Could not open FRACTAL_ENGINE_DIR: {error}"))?;
        if is_engine_root(&path) {
            return Ok(path);
        }
        return Err("FRACTAL_ENGINE_DIR does not point to the engine source directory.".to_owned());
    }

    if let Ok(executable) = std::env::current_exe()
        && let Some(path) = executable.ancestors().find(|path| is_engine_root(path))
    {
        return path
            .canonicalize()
            .map_err(|error| format!("Could not resolve the engine source directory: {error}"));
    }

    let built_from = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if is_engine_root(&built_from) {
        return Ok(built_from);
    }

    Err(
        "Cannot locate the engine source directory; set FRACTAL_ENGINE_DIR to its location."
            .to_owned(),
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn create_script_workspace(project_root: &Path, engine_root: &Path) -> Result<PathBuf, String> {
    let project_root = project_root
        .canonicalize()
        .map_err(|error| format!("Could not resolve the project path: {error}"))?;
    let engine_root = engine_root
        .canonicalize()
        .map_err(|error| format!("Could not resolve the engine source directory: {error}"))?;
    let script_manifest = engine_root.join("script-library/Cargo.toml");
    if !script_manifest.is_file() {
        return Err(format!(
            "Cannot find the script library manifest at '{}'.",
            script_manifest.display()
        ));
    }

    let workspace_directory = project_root.join(".fractal");
    std::fs::create_dir_all(&workspace_directory).map_err(|error| {
        format!(
            "Could not create script editor settings directory '{}': {error}",
            workspace_directory.display()
        )
    })?;
    let target_directory = workspace_directory.join("rust-analyzer-target");
    let workspace_path = workspace_directory.join("rust-scripts.code-workspace");
    let mut cargo_env = serde_json::Map::new();
    cargo_env.insert(
        "FRACTAL_PROJECT_DIR".to_owned(),
        project_root.to_string_lossy().into_owned().into(),
    );
    cargo_env.insert(
        "CARGO_TARGET_DIR".to_owned(),
        target_directory.to_string_lossy().into_owned().into(),
    );
    if std::env::var_os("FRACTAL_STANDALONE_ROOT").is_some() {
        for name in [
            "PATH",
            "LD_LIBRARY_PATH",
            "CARGO_HOME",
            "RUSTC",
            "RUSTDOC",
            "ZIG_GLOBAL_CACHE_DIR",
            "ZIG_LOCAL_CACHE_DIR",
            "CC",
            "AR",
            "CC_x86_64_unknown_linux_gnu",
            "CC_x86_64_pc_windows_gnu",
            "AR_x86_64_unknown_linux_gnu",
            "AR_x86_64_pc_windows_gnu",
            "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER",
            "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER",
            "FRACTAL_STANDALONE_ROOT",
        ] {
            if let Some(value) = std::env::var_os(name) {
                cargo_env.insert(name.to_owned(), value.to_string_lossy().into_owned().into());
            }
        }
    }
    let workspace = serde_json::json!({
        "folders": [{ "path": ".." }],
        "extensions": {
            "recommendations": ["rust-lang.rust-analyzer"]
        },
        "settings": {
            "rust-analyzer.linkedProjects": [
                script_manifest.to_string_lossy().into_owned()
            ],
            "rust-analyzer.cargo.features": [
                "fractal-engine-runtime/editor",
                "fractal-user-scripts/editor"
            ],
            "rust-analyzer.cargo.buildScripts.enable": true,
            "rust-analyzer.cargo.extraEnv": cargo_env,
            "rust-analyzer.procMacro.enable": true,
            "rust-analyzer.completion.autoimport.enable": true,
            "rust-analyzer.check.workspace": false
        }
    });
    let contents = serde_json::to_vec_pretty(&workspace)
        .map_err(|error| format!("Could not serialize Rust script editor settings: {error}"))?;
    std::fs::write(&workspace_path, contents).map_err(|error| {
        format!(
            "Could not write Rust script editor settings '{}': {error}",
            workspace_path.display()
        )
    })?;
    Ok(workspace_path)
}

#[cfg(target_arch = "wasm32")]
fn open_external_editor(_path: &Path) -> Result<String, String> {
    Err("Opening local Rust scripts is unavailable in the browser.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_filename_validation_stays_in_current_directory() {
        assert_eq!(
            normalize_script_file_name(" Movement ").unwrap(),
            "Movement.rs"
        );
        assert!(normalize_script_file_name("../Movement.rs").is_err());
        assert!(normalize_script_file_name("Movement.txt").is_err());
        assert!(normalize_asset_name("../folder").is_err());
        assert!(normalize_asset_name(".").is_err());
        assert_eq!(normalize_asset_name(" New Folder ").unwrap(), "New Folder");
    }

    #[test]
    fn folder_creation_reports_collisions_without_overwriting() {
        let parent = std::env::temp_dir().join(format!(
            "fractal-folder-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&parent).unwrap();
        let mut tools = ScriptTools {
            create: Some(Creation::Folder),
            new_file_name: "Levels".to_owned(),
            ..ScriptTools::default()
        };
        create_folder(&mut tools, &parent);
        assert!(parent.join("Levels").is_dir());
        assert!(tools.create.is_none());
        tools.create = Some(Creation::Folder);
        create_folder(&mut tools, &parent);
        assert!(tools.status.contains("Could not create folder"));
        assert_eq!(tools.create, Some(Creation::Folder));
        fs::remove_dir(parent.join("Levels")).unwrap();
        fs::remove_dir(parent).unwrap();
    }

    #[test]
    fn script_template_registers_runtime_script_components() {
        let source = script_template(Path::new("res/gameplay/movement.rs"));

        assert!(source.contains("pub struct ScriptMovement;"));
        assert!(source.contains("    fn as_any(&self) -> &dyn Any {\n        self\n    }"));
        assert!(source.contains("pub const COMPONENT_NAME: &str = \"gameplay / movement\";"));
        assert!(source.contains("impl ScriptComponent for ScriptMovement"));
        assert!(source.contains("fn update(&mut self, _object: &Object, _delta: Duration)"));
        assert!(source.contains("register_script_component!(ScriptMovement);"));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn script_workspace_enables_project_api_completion_and_auto_imports() {
        let project_root = std::env::temp_dir().join(format!(
            "fractal-script-workspace-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&project_root).unwrap();
        let engine_root = Path::new(env!("CARGO_MANIFEST_DIR"));

        let workspace_path = create_script_workspace(&project_root, engine_root).unwrap();
        let workspace: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&workspace_path).unwrap()).unwrap();
        let settings = &workspace["settings"];

        assert_eq!(workspace["folders"][0]["path"], "..");
        assert_eq!(
            workspace["extensions"]["recommendations"][0],
            "rust-lang.rust-analyzer"
        );
        assert_eq!(
            settings["rust-analyzer.linkedProjects"][0],
            engine_root
                .canonicalize()
                .unwrap()
                .join("script-library/Cargo.toml")
                .to_string_lossy()
                .as_ref()
        );
        assert_eq!(
            settings["rust-analyzer.cargo.features"],
            serde_json::json!([
                "fractal-engine-runtime/editor",
                "fractal-user-scripts/editor"
            ])
        );
        assert_eq!(
            settings["rust-analyzer.cargo.extraEnv"]["FRACTAL_PROJECT_DIR"],
            project_root
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .as_ref()
        );
        assert_eq!(settings["rust-analyzer.completion.autoimport.enable"], true);
        assert_eq!(settings["rust-analyzer.check.workspace"], false);

        std::fs::remove_dir_all(project_root).unwrap();
    }
}
