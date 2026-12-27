use egui::{Ui, Window};
use std::{
    cell::RefCell,
    fs,
    path::{Component as PathComponent, Path, PathBuf},
    rc::Rc,
    sync::mpsc::{self, Receiver, TryRecvError},
};

use crate::core::components::script_runtime;

#[cfg(not(target_arch = "wasm32"))]
use std::{process::Command, thread};

#[derive(Debug, Default)]
pub(super) struct ScriptTools {
    create_open: bool,
    new_file_name: String,
    status: String,
    output: String,
    compile_receiver: Option<Receiver<(PathBuf, Result<String, String>)>>,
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

pub(super) fn draw(ui: &mut Ui, tools: &ScriptToolsHandle, directory: &Path) {
    let mut tools = tools.borrow_mut();
    poll_compile(&mut tools);

    ui.horizontal(|ui| {
        if ui.button("New Rust Script").clicked() {
            tools.new_file_name = "NewComponent.rs".to_owned();
            tools.create_open = true;
        }
        if ui
            .add_enabled(
                tools.compile_receiver.is_none(),
                egui::Button::new("Compile Scripts"),
            )
            .clicked()
        {
            start_compile(&mut tools);
        }
    });
    ui.weak("Rust scripts are discovered anywhere under res and loaded as soon as compilation finishes.");
    ui.weak("Save script files in your external editor before compiling.");
    if !tools.status.is_empty() {
        ui.label(&tools.status);
    }

    let mut create_requested = false;
    if tools.create_open {
        let mut create_open = tools.create_open;
        let new_file_name = &mut tools.new_file_name;
        Window::new("Create Rust Script")
            .id(ui.make_persistent_id(("create_rust_script", directory)))
            .open(&mut create_open)
            .show(ui.ctx(), |ui| {
                ui.label("Create in the current res directory:");
                ui.text_edit_singleline(new_file_name);
                if ui.button("Create and Open").clicked() {
                    create_requested = true;
                }
            });
        tools.create_open = create_open;
    }
    if create_requested {
        create_script(&mut tools, directory);
    }

    if !tools.output.is_empty() {
        egui::CollapsingHeader::new("Rust compile output")
            .id_salt(("rust_script_compile_output", directory))
            .default_open(true)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .show(ui, |ui| {
                        ui.monospace(tools.output.as_str());
                    });
            });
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
    if path.exists() {
        tools.status = format!("A script already exists at '{}'.", path.display());
        return;
    }

    let source = script_template(&path);
    match fs::write(&path, source) {
        Ok(()) => {
            tools.status = match open_external_editor(&path) {
                Ok(editor) => format!("Created '{}' and opened it in {editor}.", path.display()),
                Err(error) => {
                    format!(
                        "Created '{}', but could not open it: {error}",
                        path.display()
                    )
                }
            };
        }
        Err(error) => {
            tools.status = format!("Could not create Rust script '{}': {error}", path.display());
        }
    }
}

fn normalize_script_file_name(input: &str) -> Result<String, String> {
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
        "use std::any::Any;\n\
         use serde::{{Deserialize, Serialize}};\n\
         use crate::core::components::script_runtime::{{ScriptComponent, register_script_component}};\n\
         \n\
         #[derive(Default, Deserialize, Serialize)]\n\
         pub struct {type_name};\n\
         \n\
         pub const COMPONENT_NAME: &str = {display_name:?};\n\
         \n\
         impl ScriptComponent for {type_name} {{\n\
             fn as_any(&self) -> &dyn Any {{\n\
                 self\n\
             }}\n\
         }}\n\
         register_script_component!({type_name});\n"
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn open_external_editor(path: &Path) -> Result<String, String> {
    let absolute_path = std::env::current_dir()
        .map_err(|error| format!("Could not resolve the script path: {error}"))?
        .join(path);
    let mut failures = Vec::new();

    for editor in ["code", "code-insiders", "codium"] {
        match Command::new(editor)
            .arg("--reuse-window")
            .arg(&absolute_path)
            .spawn()
        {
            Ok(_) => return Ok(editor.to_owned()),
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

#[cfg(target_arch = "wasm32")]
fn open_external_editor(_path: &Path) -> Result<String, String> {
    Err("Opening local Rust scripts is unavailable in the browser.".to_owned())
}

fn start_compile(tools: &mut ScriptTools) {
    if tools.compile_receiver.is_some() {
        return;
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let root = match find_project_root() {
            Ok(root) => root,
            Err(error) => {
                tools.status = error;
                return;
            }
        };
        let (sender, receiver) = mpsc::channel();
        match thread::Builder::new()
            .name("rust-script-compile".to_owned())
            .spawn(move || {
                let result = Command::new("cargo")
                    .args(["build", "--lib", "--color", "never"])
                    .args(script_runtime::compile_profile_args())
                    .current_dir(&root)
                    .output()
                    .map_err(|error| format!("Could not run cargo build: {error}"))
                    .and_then(|output| {
                        let stdout = String::from_utf8_lossy(&output.stdout);
                        let stderr = String::from_utf8_lossy(&output.stderr);
                        let combined = [stdout.trim(), stderr.trim()]
                            .into_iter()
                            .filter(|text| !text.is_empty())
                            .collect::<Vec<_>>()
                            .join("\n");
                        if output.status.success() {
                            Ok(combined)
                        } else if combined.is_empty() {
                            Err(format!("cargo build exited with {}.", output.status))
                        } else {
                            Err(combined)
                        }
                    });
                let _ = sender.send((root, result));
            }) {
            Ok(_) => {
                tools.compile_receiver = Some(receiver);
                tools.status = "Compiling Rust scripts with cargo build...".to_owned();
                tools.output.clear();
            }
            Err(error) => {
                tools.status = format!("Could not start Rust script compilation: {error}");
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    {
        tools.status = "Rust script compilation is unavailable in the browser.".to_owned();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn find_project_root() -> Result<PathBuf, String> {
    let current_directory = std::env::current_dir()
        .map_err(|error| format!("Could not get the editor working directory: {error}"))?;
    current_directory
        .ancestors()
        .find(|directory| {
            directory.join("Cargo.toml").is_file() && directory.join("src/build.rs").is_file()
        })
        .map(Path::to_path_buf)
        .ok_or_else(|| "Could not locate the Rust project Cargo.toml.".to_owned())
}

fn poll_compile(tools: &mut ScriptTools) {
    let result = tools.compile_receiver.as_ref().map(Receiver::try_recv);
    match result {
        Some(Ok((root, result))) => {
            tools.compile_receiver = None;
            tools.status = match result {
                Ok(mut output) => {
                    tools.output = if output.is_empty() {
                        "cargo build completed successfully.".to_owned()
                    } else {
                        std::mem::take(&mut output)
                    };
                    match script_runtime::load_latest(&root) {
                        Ok(count) => {
                            format!(
                                "Compilation succeeded; loaded {count} Rust script component(s)."
                            )
                        }
                        Err(error) => {
                            tools.output.push_str("\n\nRuntime loading failed: ");
                            tools.output.push_str(&error);
                            format!(
                                "Compilation succeeded, but scripts could not be loaded: {error}"
                            )
                        }
                    }
                }
                Err(output) => {
                    tools.output = output;
                    "Rust script compilation failed.".to_owned()
                }
            };
        }
        Some(Err(TryRecvError::Disconnected)) => {
            tools.compile_receiver = None;
            tools.status = "Rust script compilation stopped unexpectedly.".to_owned();
        }
        Some(Err(TryRecvError::Empty)) | None => {}
    }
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
    }

    #[test]
    fn script_template_registers_runtime_script_components() {
        let source = script_template(Path::new("res/gameplay/movement.rs"));

        assert!(source.contains("pub struct ScriptMovement;"));
        assert!(source.contains("pub const COMPONENT_NAME: &str = \"gameplay / movement\";"));
        assert!(source.contains("impl ScriptComponent for ScriptMovement"));
        assert!(source.contains("register_script_component!(ScriptMovement);"));
    }
}
