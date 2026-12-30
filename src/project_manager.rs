use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use engine::{Game, ProjectSettings, SimulationState, StartupScene, WindowSettings, egui};

use crate::EngineEditor;

pub fn validate_project(path: &Path) -> Result<PathBuf> {
    let path = path
        .canonicalize()
        .with_context(|| format!("Cannot open project folder '{}'", path.display()))?;
    if !fs::symlink_metadata(path.join("res")).is_ok_and(|metadata| metadata.file_type().is_dir()) {
        bail!("The project folder must contain a non-symlink res directory.");
    }
    ProjectSettings::load_optional(path.join(ProjectSettings::FILE_NAME))?
        .context("The project folder does not contain project.fproj")?;
    Ok(path)
}

pub(crate) fn create_project(path: &Path) -> Result<PathBuf> {
    if path.exists() {
        if !path.is_dir() {
            bail!("The project location is not a directory.");
        }
        if fs::read_dir(path)?.next().transpose()?.is_some() {
            bail!("Choose an empty directory for the new project.");
        }
    } else {
        fs::create_dir(path)
            .with_context(|| format!("Cannot create project folder '{}'", path.display()))?;
    }
    fs::create_dir(path.join("res")).context("Cannot create the project res directory")?;
    let mut settings = ProjectSettings::for_game::<EngineEditor>();
    settings.startup_scene = StartupScene::None;
    settings.save(path.join(ProjectSettings::FILE_NAME))?;
    validate_project(path)
}

fn recent_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    base.map(|path| path.join("fractal-engine").join("recent-projects.fdat"))
}

fn load_recent(path: &Path) -> Result<Vec<PathBuf>> {
    match fs::read_to_string(path) {
        Ok(text) => ron::from_str(&text).context("Cannot read the recent projects list"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error).context("Cannot read the recent projects list"),
    }
}

fn save_recent(path: &Path, projects: &[PathBuf]) -> Result<()> {
    let parent = path
        .parent()
        .context("Recent projects path has no parent")?;
    fs::create_dir_all(parent).context("Cannot create the project manager settings directory")?;
    let serialized = ron::ser::to_string_pretty(projects, ron::ser::PrettyConfig::default())?;
    engine::core::file_io::write_atomic(path, serialized.as_bytes())
        .context("Cannot save the recent projects list")
}

pub struct ProjectManager {
    path: String,
    recent: Vec<PathBuf>,
    recent_path: Option<PathBuf>,
    error: Option<String>,
    quit: bool,
}

fn browse_start_directory(input: &str) -> Result<PathBuf> {
    let input = input.trim();
    let candidate = Path::new(input);
    let directory = if input.is_empty() {
        std::env::current_dir()?
    } else if candidate.is_dir() {
        candidate.to_path_buf()
    } else {
        let parent = candidate
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        if !parent.is_dir() {
            bail!("The project folder's parent does not exist.");
        }
        parent.to_path_buf()
    };
    Ok(directory.canonicalize()?)
}

impl ProjectManager {
    pub fn new() -> Self {
        let configured_path = recent_file();
        let (recent, recent_path, error) = match configured_path.as_deref().map(load_recent) {
            Some(Ok(recent)) => (recent, configured_path, None),
            Some(Err(error)) => (Vec::new(), None, Some(format!("{error:#}"))),
            None => (
                Vec::new(),
                None,
                Some("Cannot locate the project manager settings directory.".to_owned()),
            ),
        };
        Self {
            path: String::new(),
            recent,
            recent_path,
            error,
            quit: false,
        }
    }

    fn browse_with(&mut self, choose: impl FnOnce(&Path) -> Result<Option<PathBuf>>) -> Result<()> {
        let directory = browse_start_directory(&self.path)?;
        if let Some(directory) = choose(&directory)? {
            self.path = directory.to_string_lossy().into_owned();
        }
        Ok(())
    }

    fn open(&mut self, create: bool) -> Result<()> {
        let input = self.path.trim();
        if input.is_empty() {
            bail!("Enter a project folder.");
        }
        let path = if create {
            create_project(Path::new(input))?
        } else {
            validate_project(Path::new(input))?
        };
        let mut recent = self.recent.clone();
        recent.retain(|entry| entry != &path);
        recent.insert(0, path.clone());
        recent.truncate(20);
        if let Some(recent_path) = &self.recent_path {
            save_recent(recent_path, &recent)?;
        }
        std::process::Command::new(std::env::current_exe()?)
            .arg("--project")
            .arg(&path)
            .spawn()
            .context("Cannot launch the editor")?;
        self.recent = recent;
        self.quit = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_project_and_refuses_to_overwrite_a_nonempty_folder() {
        let path = std::env::temp_dir().join(format!(
            "fractal-project-manager-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let project = create_project(&path).unwrap();
        assert!(project.join("res").is_dir());
        let settings = ProjectSettings::load_optional(project.join(ProjectSettings::FILE_NAME))
            .unwrap()
            .unwrap();
        assert_eq!(settings.startup_scene, StartupScene::None);
        assert!(create_project(&project).is_err());
        assert_eq!(validate_project(&project).unwrap(), project);
        fs::remove_file(project.join(ProjectSettings::FILE_NAME)).unwrap();
        fs::remove_dir(project.join("res")).unwrap();
        fs::remove_dir(project).unwrap();
    }

    #[test]
    fn rejects_invalid_project_folders() {
        assert!(
            validate_project(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("Cargo.toml")
                    .as_path()
            )
            .is_err()
        );
    }

    #[test]
    fn recent_projects_persist_and_folder_browser_uses_the_selected_parent() {
        let path = std::env::temp_dir().join(format!(
            "fractal-recent-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        let recent_file = path.join("settings").join("recent.fdat");
        let recent = vec![path.join("first"), path.join("second")];
        save_recent(&recent_file, &recent).unwrap();
        assert_eq!(load_recent(&recent_file).unwrap(), recent);

        assert_eq!(
            browse_start_directory(&path.join("new-project").to_string_lossy()).unwrap(),
            path.canonicalize().unwrap()
        );
        assert_eq!(
            browse_start_directory(&path.to_string_lossy()).unwrap(),
            path.canonicalize().unwrap()
        );
        assert!(
            browse_start_directory(&path.join("missing/new-project").to_string_lossy()).is_err()
        );
        fs::remove_file(recent_file).unwrap();
        fs::remove_dir(path.join("settings")).unwrap();
        fs::remove_dir(path).unwrap();
    }

    #[test]
    fn browsing_updates_the_project_path_only_when_a_folder_is_selected() {
        let current = std::env::current_dir().unwrap().canonicalize().unwrap();
        let mut manager = ProjectManager {
            path: current.join("Cargo.toml").to_string_lossy().into_owned(),
            recent: Vec::new(),
            recent_path: None,
            error: None,
            quit: false,
        };
        let original = manager.path.clone();
        manager
            .browse_with(|directory| {
                assert_eq!(directory, current);
                Ok(None)
            })
            .unwrap();
        assert_eq!(manager.path, original);
        assert!(
            manager
                .browse_with(|_| Err(anyhow::anyhow!("dialog failed")))
                .is_err()
        );
        assert_eq!(manager.path, original);
        manager.browse_with(|_| Ok(Some(current.clone()))).unwrap();
        assert_eq!(Path::new(&manager.path), current);
    }
}

impl Game for ProjectManager {
    const WINDOW_TITLE: &'static str = "Fractal Project Manager";
    const DEFAULT_WINDOW_SETTINGS: WindowSettings = WindowSettings::windowed(900, 600);

    fn simulation_state(&self) -> SimulationState {
        SimulationState::Stopped
    }

    fn should_quit(&self) -> bool {
        self.quit
    }

    fn egui_ui(&mut self, ui: &mut egui::Ui, _scene: &engine::core::scene::Scene) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("Fractal Project Manager");
            ui.label("Project folder");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.path)
                        .desired_width((ui.available_width() - 85.0).max(0.0)),
                );
                if ui.button("Browse...").clicked() {
                    self.error = self
                        .browse_with(|directory| {
                            native_dialog::DialogBuilder::file()
                                .set_title("Choose Project Folder")
                                .set_location(directory)
                                .open_single_dir()
                                .show()
                                .context("Cannot open the system folder dialog")
                        })
                        .err()
                        .map(|error| format!("{error:#}"));
                }
            });
            let mut action = None;
            ui.horizontal(|ui| {
                if ui.button("Open Project").clicked() {
                    action = Some(false);
                }
                if ui.button("Create Project").clicked() {
                    action = Some(true);
                }
            });
            ui.separator();
            ui.heading("Recent Projects");
            egui::ScrollArea::vertical().show(ui, |ui| {
                for path in &self.recent {
                    if ui
                        .selectable_label(false, path.display().to_string())
                        .double_clicked()
                    {
                        self.path = path.to_string_lossy().into_owned();
                        action = Some(false);
                    }
                }
            });
            if let Some(create) = action {
                self.error = self.open(create).err().map(|error| format!("{error:#}"));
            }
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        });
    }
}
