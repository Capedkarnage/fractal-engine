// SPDX-License-Identifier: GPL-3.0-only
use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use fractal_engine_runtime::{
    Game, ProjectSettings, SimulationState, StartupScene, WindowSettings, egui,
    theme::{ERROR, LIGHTACCENT},
};

use crate::EngineEditor;

pub fn validate_project(path: &Path) -> Result<PathBuf> {
    let dir = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    let path = dir
        .canonicalize()
        .with_context(|| format!("Cannot open project folder '{}'", dir.display()))?;
    if !path.join(ProjectSettings::FILE_NAME).is_file() {
        bail!("The project folder does not contain project.fproj");
    }
    if !fs::symlink_metadata(path.join("res")).is_ok_and(|metadata| metadata.file_type().is_dir()) {
        bail!("The project folder must contain a non-symlink res directory.");
    }
    ProjectSettings::load_optional(path.join(ProjectSettings::FILE_NAME))?
        .context("The project folder does not contain project.fproj")?;
    Ok(path)
}

pub(crate) fn create_project(path: &Path, name: &str) -> Result<PathBuf> {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() {
        bail!("Project name cannot be empty.");
    }

    if path.exists() {
        if !path.is_dir() {
            bail!("The project location is not a directory.");
        }
        if fs::read_dir(path)?.next().transpose()?.is_some() {
            bail!("Choose an empty directory for the new project.");
        }
    } else {
        fs::create_dir_all(path)
            .with_context(|| format!("Cannot create project folder '{}'", path.display()))?;
    }

    fs::create_dir(path.join("res")).context("Cannot create the project res directory")?;

    let mut settings = ProjectSettings::for_game::<EngineEditor>();
    settings.startup_scene = StartupScene::None;

    settings.name = trimmed_name.to_owned();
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
    fractal_engine_runtime::core::file_io::write_atomic(path, serialized.as_bytes())
        .context("Cannot save the recent projects list")
}

fn project_title(path: &Path) -> String {
    if let Ok(Some(settings)) =
        ProjectSettings::load_optional(path.join(ProjectSettings::FILE_NAME))
    {
        let name = settings.name.trim();
        if !name.is_empty() {
            return name.to_owned();
        }
    }

    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

pub struct ProjectManager {
    create_modal: Option<CreateModal>,
    delete_modal: Option<DeleteModal>,
    recent: Vec<PathBuf>,
    recent_path: Option<PathBuf>,
    error: Option<String>,
    quit: bool,
}

struct CreateModal {
    name: String,
    location: String,
    error: Option<String>,
}

struct DeleteModal {
    path: PathBuf,
    expected_name: String,
    confirm_input: String,
    error: Option<String>,
}

enum Action {
    Dialog,
    OpenCreateModal,
    OpenDeleteModal(PathBuf),
    Recent(PathBuf),
}

fn is_existing_project(path: &Path) -> bool {
    validate_project(path).is_ok()
}

fn to_kebab_case(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;

    for ch in input.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }

    out.trim_end_matches('-').to_owned()
}

impl ProjectManager {
    pub fn new() -> Self {
        let configured_path = recent_file();
        let (recent, recent_path, error) = match configured_path.as_deref().map(load_recent) {
            Some(Ok(mut recent)) => {
                let original_len = recent.len();
                recent.retain(|path| is_existing_project(path));
                let mut err = None;
                if recent.len() != original_len
                    && let Some(path) = configured_path.as_deref()
                    && let Err(e) = save_recent(path, &recent)
                {
                    err = Some(format!("{e:#}"));
                }
                (recent, configured_path, err)
            }
            Some(Err(error)) => (Vec::new(), None, Some(format!("{error:#}"))),
            None => (
                Vec::new(),
                None,
                Some("Cannot locate the project manager settings directory.".to_owned()),
            ),
        };
        Self {
            delete_modal: None,
            create_modal: None,
            recent,
            recent_path,
            error,
            quit: false,
        }
    }

    fn open_delete_modal(&mut self, path: PathBuf) {
        self.error = None;
        let expected_name = project_title(&path);
        self.delete_modal = Some(DeleteModal {
            path,
            expected_name,
            confirm_input: String::new(),
            error: None,
        });
    }

    fn delete_project(&mut self) -> Result<()> {
        let Some(modal) = &self.delete_modal else {
            return Ok(());
        };

        if modal.confirm_input.trim() != modal.expected_name {
            bail!("Type \"{}\" to confirm deletion.", modal.expected_name);
        }

        let target = validate_project(&modal.path).unwrap_or_else(|_| modal.path.clone());

        if target.exists() {
            fs::remove_dir_all(&target)
                .with_context(|| format!("Cannot delete project folder '{}'", target.display()))?;
        }

        self.recent
            .retain(|entry| entry != &modal.path && entry != &target);
        if let Some(recent_path) = &self.recent_path {
            save_recent(recent_path, &self.recent)?;
        }

        self.delete_modal = None;
        Ok(())
    }

    fn open_create_modal(&mut self) {
        self.error = None;
        self.create_modal = Some(CreateModal {
            name: String::new(),
            location: String::new(),
            error: None,
        });
    }

    fn pick_create_location(&mut self) -> Result<()> {
        let chosen = native_dialog::DialogBuilder::file()
            .set_title("Choose Project Folder")
            .open_single_dir()
            .show()
            .context("Cannot open the system file dialog")?;

        if let (Some(picked), Some(modal)) = (chosen, &mut self.create_modal) {
            modal.location = picked.to_string_lossy().into_owned();
            modal.error = None;
        }
        Ok(())
    }

    fn submit_create_modal(&mut self) -> Result<()> {
        let Some(modal) = &self.create_modal else {
            return Ok(());
        };
        let name = modal.name.trim().to_owned();
        if name.is_empty() {
            bail!("Project name cannot be empty.");
        }

        let loc = modal.location.trim();
        if loc.is_empty() {
            bail!("Choose a project location.");
        }

        let slug = to_kebab_case(&name);
        if slug.is_empty() {
            bail!("Project name must contain at least one letter or number.");
        }

        let target = PathBuf::from(loc).join(slug);
        let path = create_project(&target, &name)?;
        self.create_modal = None;
        self.launch_project(path)
    }

    fn launch_project(&mut self, path: PathBuf) -> Result<()> {
        let path = match validate_project(&path) {
            Ok(valid) => valid,
            Err(err) => {
                self.recent.retain(|entry| entry != &path);
                if let Some(recent_path) = &self.recent_path {
                    let _ = save_recent(recent_path, &self.recent);
                }
                return Err(err);
            }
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

    fn open(&mut self) -> Result<()> {
        let chosen = native_dialog::DialogBuilder::file()
            .set_title("Choose Project File")
            .open_single_file()
            .show()
            .context("Cannot open the system file dialog")?;

        let Some(picked) = chosen else {
            return Ok(());
        };

        let path = validate_project(&picked)?;
        self.launch_project(path)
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

    fn egui_ui(&mut self, ui: &mut egui::Ui, _scene: &fractal_engine_runtime::core::scene::Scene) {
        let ctx = ui.ctx().clone();
        let mut action: Option<Action> = None;

        egui::CentralPanel::default().show(ui, |ui| {
            let header_height = ui.spacing().interact_size.y * 1.8;
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), header_height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        egui::RichText::new("Fractal Project Manager")
                            .size(ui.text_style_height(&egui::TextStyle::Heading) * 1.35)
                            .strong(),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_size = egui::vec2(0.0, ui.available_height());
                        if ui
                            .add_sized(btn_size, egui::Button::new("Create Project"))
                            .clicked()
                        {
                            action = Some(Action::OpenCreateModal);
                        }
                        if ui
                            .add_sized(btn_size, egui::Button::new("Open Project"))
                            .clicked()
                        {
                            action = Some(Action::Dialog);
                        }
                    });
                },
            );

            if let Some(error) = &self.error {
                ui.colored_label(ERROR, error);
            }

            ui.separator();
            ui.heading("Recent Projects");
            egui::ScrollArea::vertical().show(ui, |ui| {
                let row_height = ui.spacing().interact_size.y * 3.0;
                let delete_btn_height = (ui.spacing().interact_size.y * 0.9).max(20.0);
                let gap = ui.spacing().item_spacing.x;

                ui.columns(2, |cols| {
                    let col_widths = [
                        (cols[0].available_width() - gap * 0.5).max(1.0),
                        (cols[1].available_width() - gap * 0.5).max(1.0),
                    ];

                    for (idx, path) in self.recent.iter().enumerate() {
                        let col_idx = idx % 2;
                        let col_ui = &mut cols[col_idx];
                        let col_width = col_widths[col_idx];

                        let title = project_title(path);
                        let subtitle = path.display().to_string();

                        let (rect, response) = col_ui.allocate_exact_size(
                            egui::vec2(col_width, row_height),
                            egui::Sense::click(),
                        );

                        let visuals = col_ui.style().interact_selectable(&response, false);

                        if col_ui.is_rect_visible(rect) {
                            col_ui.painter().rect(
                                rect,
                                visuals.corner_radius,
                                visuals.bg_fill,
                                visuals.bg_stroke,
                                egui::StrokeKind::Inside,
                            );

                            let inner = rect.shrink2(col_ui.spacing().button_padding);
                            let text_rect = egui::Rect::from_min_max(
                                egui::pos2((inner.left() + gap).min(inner.right()), inner.top()),
                                inner.max,
                            );
                            let max_text_width = text_rect.width().max(1.0);

                            let title_color = LIGHTACCENT;
                            let title_size =
                                col_ui.text_style_height(&egui::TextStyle::Heading) * 1.15;
                            let title_galley = egui::WidgetText::from(
                                egui::RichText::new(&title)
                                    .color(title_color)
                                    .size(title_size)
                                    .strong(),
                            )
                            .into_galley(
                                col_ui,
                                Some(egui::TextWrapMode::Truncate),
                                max_text_width,
                                egui::TextStyle::Body,
                            );

                            let sub_color = visuals.text_color().gamma_multiply(0.72);
                            let sub_size = col_ui.text_style_height(&egui::TextStyle::Body) * 0.85;
                            let sub_galley = egui::WidgetText::from(
                                egui::RichText::new(&subtitle)
                                    .size(sub_size)
                                    .color(sub_color),
                            )
                            .into_galley(
                                col_ui,
                                Some(egui::TextWrapMode::Truncate),
                                max_text_width,
                                egui::TextStyle::Body,
                            );

                            let line_gap = col_ui.spacing().item_spacing.y * 0.5;
                            let total_text_h =
                                title_galley.size().y + line_gap + sub_galley.size().y;
                            let start_y =
                                (text_rect.center().y - total_text_h * 0.5).max(text_rect.top());

                            let title_pos = egui::pos2(text_rect.left(), start_y);
                            let sub_pos = egui::pos2(
                                text_rect.left(),
                                start_y + title_galley.size().y + line_gap,
                            );

                            let text_painter = col_ui
                                .painter()
                                .with_clip_rect(text_rect.intersect(col_ui.clip_rect()));
                            text_painter.galley(title_pos, title_galley, title_color);
                            text_painter.galley(sub_pos, sub_galley, sub_color);
                        }

                        let mut delete_clicked = false;
                        if col_ui.is_rect_visible(rect) {
                            let btn_size = egui::vec2(64.0, delete_btn_height);
                            let btn_rect = egui::Rect::from_min_size(
                                egui::pos2(rect.right() - btn_size.x - 8.0, rect.top() + 8.0),
                                btn_size,
                            );
                            let btn_resp = col_ui.put(
                                btn_rect,
                                egui::Button::new(egui::RichText::new("Delete").color(ERROR)),
                            );
                            if btn_resp.clicked() {
                                delete_clicked = true;
                                action = Some(Action::OpenDeleteModal(path.clone()));
                            }
                        }

                        if !delete_clicked && response.double_clicked() {
                            action = Some(Action::Recent(path.clone()));
                        }
                    }
                });
            });
        });

        if let Some(act) = action {
            let result = match act {
                Action::Dialog => self.open(),
                Action::OpenCreateModal => {
                    self.open_create_modal();
                    Ok(())
                }
                Action::OpenDeleteModal(path) => {
                    self.open_delete_modal(path);
                    Ok(())
                }
                Action::Recent(path) => self.launch_project(path),
            };
            self.error = result.err().map(|error| format!("{error:#}"));
        }

        let mut pick_folder = false;
        let mut submit_create = false;
        let mut cancel_create = false;

        if let Some(modal) = &mut self.create_modal {
            egui::Window::new("Create Project")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label("Project Name");
                    ui.text_edit_singleline(&mut modal.name);

                    ui.add_space(6.0);
                    ui.label("Location");
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut modal.location);
                        if ui.button("Browse...").clicked() {
                            pick_folder = true;
                        }
                    });

                    if let Some(err) = &modal.error {
                        ui.add_space(6.0);
                        ui.colored_label(ERROR, err);
                    }

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            cancel_create = true;
                        }
                        if ui.button("Create").clicked() {
                            submit_create = true;
                        }
                    });
                });
        }

        if pick_folder
            && let Err(err) = self.pick_create_location()
            && let Some(modal) = &mut self.create_modal
        {
            modal.error = Some(format!("{err:#}"));
        }

        if cancel_create {
            self.create_modal = None;
        }

        if submit_create && let Err(err) = self.submit_create_modal() {
            if let Some(modal) = &mut self.create_modal {
                modal.error = Some(format!("{err:#}"));
            } else {
                self.error = Some(format!("{err:#}"));
            }
        }

        let mut confirm_delete = false;
        let mut cancel_delete = false;

        if let Some(modal) = &mut self.delete_modal {
            let matches = modal.confirm_input.trim() == modal.expected_name;

            egui::Window::new("Delete Project")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(&ctx, |ui| {
                    ui.label("This permanently deletes the project folder and all its files.");
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(modal.path.display().to_string())
                            .size(ui.text_style_height(&egui::TextStyle::Small) * 1.15)
                            .monospace()
                            .color(LIGHTACCENT),
                    );
                    ui.add_space(8.0);
                    ui.label(format!("Type \"{}\" to confirm:", modal.expected_name));
                    ui.text_edit_singleline(&mut modal.confirm_input);

                    if let Some(err) = &modal.error {
                        ui.add_space(6.0);
                        ui.colored_label(ERROR, err);
                    }

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            cancel_delete = true;
                        }
                        if ui
                            .add_enabled(matches, egui::Button::new("Confirm Delete").fill(ERROR))
                            .clicked()
                        {
                            confirm_delete = true;
                        }
                    });
                });
        }

        if cancel_delete {
            self.delete_modal = None;
        }

        if confirm_delete
            && let Err(err) = self.delete_project()
            && let Some(modal) = &mut self.delete_modal
        {
            modal.error = Some(format!("{err:#}"));
        }
    }
}
