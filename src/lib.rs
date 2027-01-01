// SPDX-License-Identifier: MPL-2.0
pub mod core;
pub mod game;
pub mod theme;
pub use egui;

#[cfg(all(test, target_os = "linux"))]
mod project_settings_tests;

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow};
use cgmath::Vector3;
use core::{
    components::mesh3d::Mesh3D,
    input::Input,
    physics::{PhysicsWorld2D, PhysicsWorld3D},
    render::Renderer,
    scene::Scene,
    transform::{Transform2D, Transform3D},
};
use winit::dpi::PhysicalSize;
#[cfg(target_arch = "wasm32")]
use winit::event_loop::EventLoopProxy;
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::KeyCode,
    window::{CursorGrabMode, Fullscreen, Window, WindowId},
};

pub use game::{
    EditorCommand, EditorObjectKind, FrameDiagnostics, Game, ProjectSettings, RenderMode,
    SimulationState, StartupScene, WindowCommand, WindowMode, WindowSettings,
};

use crate::theme::{
    BG_EXTREME, BG_FAINT, BG_PANEL, BG_WINDOW, BORDER_WINDOW, DARKACCENT, LIGHTACCENT, TEXT_MUTED,
    TEXT_PRIMARY, WIDGET_HOVERED, WIDGET_INACTIVE,
};

pub struct Engine;

impl Engine {
    pub fn run<G: Game>(game: G) -> Result<()> {
        run(game)
    }
}

pub fn run<G: Game>(game: G) -> Result<()> {
    run_with_project_settings(game, true)
}

/// Runs a host window without loading a project from the current directory.
pub fn run_without_project_settings<G: Game>(game: G) -> Result<()> {
    run_with_project_settings(game, false)
}

fn run_with_project_settings<G: Game>(game: G, load_project: bool) -> Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    let loaded_settings = if load_project {
        ProjectSettings::load_optional(ProjectSettings::FILE_NAME)?
    } else {
        None
    };
    #[cfg(not(target_arch = "wasm32"))]
    let has_project_settings = loaded_settings.is_some();
    #[cfg(not(target_arch = "wasm32"))]
    let settings = loaded_settings.unwrap_or_else(ProjectSettings::for_game::<G>);
    #[cfg(target_arch = "wasm32")]
    let _ = load_project;
    #[cfg(target_arch = "wasm32")]
    let has_project_settings = false;
    #[cfg(target_arch = "wasm32")]
    let settings = ProjectSettings::for_game::<G>();
    settings.validate()?;
    core::transform::set_chunk_sizes(settings.chunk_size_2d, settings.chunk_size_3d);

    #[cfg(not(target_arch = "wasm32"))]
    let _ = env_logger::try_init();

    #[cfg(target_arch = "wasm32")]
    console_log::init_with_level(log::Level::Info)
        .map_err(|error| anyhow!("Unable to initialize browser logging: {error}"))?;

    let event_loop = EventLoop::<EngineEvent<G>>::with_user_event().build()?;

    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut app = App::new(game, settings, has_project_settings);
        event_loop.run_app(&mut app)?;
        if let Some(error) = app.error {
            return Err(error);
        }
    }

    #[cfg(target_arch = "wasm32")]
    {
        let app = App::new(game, settings, has_project_settings, &event_loop);
        event_loop.spawn_app(app);
    }

    Ok(())
}

fn rebase_scene_chunks(scene: &Scene, settings: &ProjectSettings) {
    for object in scene.descendants() {
        if let Some(mut transform) = object.get_component_mut::<Transform2D>() {
            transform.set_chunk_size(settings.chunk_size_2d);
        }
        if let Some(mut transform) = object.get_component_mut::<Transform3D>() {
            transform.set_chunk_size(settings.chunk_size_3d);
        }
    }
}

struct State<G: Game> {
    window: Arc<Window>,
    renderer: Renderer,
    egui_context: egui::Context,
    egui_state: egui_winit::State,
    scene: Scene,
    game: G,
    input: Input,
    cursor_lock_requested: bool,
    cursor_grab: Option<CursorGrabMode>,
    cursor_before_grab: Option<cgmath::Vector2<f64>>,
    window_focused: bool,
    last_frame: Instant,
    fixed_accumulator: Duration,
    physics_2d: PhysicsWorld2D,
    physics_3d: PhysicsWorld3D,
    settings: ProjectSettings,
    has_project_settings: bool,
}

fn should_capture_cursor(requested: bool, state: SimulationState, focused: bool) -> bool {
    requested && state == SimulationState::Running && focused
}

#[cfg(test)]
mod cursor_capture_tests {
    use super::*;

    #[test]
    fn capture_is_suspended_when_paused_stopped_or_unfocused() {
        assert!(should_capture_cursor(true, SimulationState::Running, true));
        assert!(!should_capture_cursor(true, SimulationState::Paused, true));
        assert!(!should_capture_cursor(true, SimulationState::Stopped, true));
        assert!(!should_capture_cursor(
            true,
            SimulationState::Running,
            false
        ));
        assert!(!should_capture_cursor(
            false,
            SimulationState::Running,
            true
        ));
    }
}

use egui::theme::{DefaultStyle, StyleProvider};
use egui::widget_style::{ButtonStyle, StyleArgs};

struct SelectedButtonTheme;

impl StyleProvider<ButtonStyle> for SelectedButtonTheme {
    fn style(&mut self, args: &StyleArgs<'_>) -> ButtonStyle {
        let mut style: ButtonStyle = DefaultStyle.style(args);

        if args.has_class(egui::Button::CLASS_SELECTED.as_str()) {
            style.atom_layout.frame.fill = DARKACCENT;
            style.atom_layout.frame.stroke = egui::Stroke::new(1.0, LIGHTACCENT);
        }

        style
    }
}

impl<G: Game> State<G> {
    async fn new(
        window: Arc<Window>,
        mut game: G,
        settings: ProjectSettings,
        has_project_settings: bool,
    ) -> Result<Self> {
        let size = window.inner_size();
        let mut renderer = Renderer::new(window.clone()).await?;
        let egui_context = egui::Context::default();
        egui_context.set_visuals(egui::Visuals::dark());
        egui_context.replace_widget_theme::<ButtonStyle>(SelectedButtonTheme);

        egui_context.global_style_mut(|style| {
            style.visuals.panel_fill = BG_PANEL;
            style.visuals.window_fill = BG_WINDOW;
            style.visuals.extreme_bg_color = BG_EXTREME;
            style.visuals.faint_bg_color = BG_FAINT;
            style.visuals.window_stroke = egui::Stroke::new(1.0, BORDER_WINDOW);
            style.visuals.override_text_color = Some(TEXT_PRIMARY);

            style.visuals.selection.bg_fill = DARKACCENT;
            style.visuals.selection.stroke = egui::Stroke::new(1.0, LIGHTACCENT);
            style.visuals.hyperlink_color = LIGHTACCENT;

            style.visuals.widgets.noninteractive.bg_fill = BG_WINDOW;
            style.visuals.widgets.noninteractive.weak_bg_fill = BG_WINDOW;
            style.visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER_WINDOW);
            style.visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT_MUTED);

            style.visuals.widgets.inactive.bg_fill = WIDGET_INACTIVE;
            style.visuals.widgets.inactive.weak_bg_fill = WIDGET_INACTIVE;
            style.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, BORDER_WINDOW);
            style.visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);

            style.visuals.widgets.hovered.bg_fill = WIDGET_HOVERED;
            style.visuals.widgets.hovered.weak_bg_fill = WIDGET_HOVERED;
            style.visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, LIGHTACCENT);
            style.visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.5, TEXT_PRIMARY);

            style.visuals.widgets.active.bg_fill = DARKACCENT;
            style.visuals.widgets.active.weak_bg_fill = DARKACCENT;
            style.visuals.widgets.active.bg_stroke = egui::Stroke::new(1.5, LIGHTACCENT);
            style.visuals.widgets.active.fg_stroke = egui::Stroke::new(1.5, egui::Color32::WHITE);

            style.visuals.widgets.open.bg_fill = WIDGET_HOVERED;
            style.visuals.widgets.open.weak_bg_fill = WIDGET_HOVERED;
            style.visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0, LIGHTACCENT);
            style.visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0, TEXT_PRIMARY);
        });

        let egui_state = egui_winit::State::new(
            egui_context.clone(),
            egui::ViewportId::ROOT,
            window.as_ref(),
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
        renderer.resize(size.width, size.height);
        renderer.set_anti_aliasing(settings.anti_aliasing)?;
        renderer.set_chunk_render_distance(settings.chunk_render_distance);

        let mut scene = Scene::new();
        let mut physics_2d = PhysicsWorld2D::new();
        let mut physics_3d = PhysicsWorld3D::new();
        physics_2d.set_gravity(settings.gravity_2d);
        physics_3d.set_gravity(settings.gravity_3d);
        let startup_result = match &settings.startup_scene {
            StartupScene::GameDefault => {
                if let Some(scene_path) = G::DEFAULT_SCENE_PATH {
                    scene.load(scene_path, &renderer).await
                } else {
                    Ok(())
                }
            }
            StartupScene::None => Ok(()),
            StartupScene::File(path) => scene.load_from_path(path, &renderer).await,
        };
        if let Err(error) = startup_result {
            game.startup_scene_load_failed(error)?;
        }
        if has_project_settings {
            rebase_scene_chunks(&scene, &settings);
        }
        game.initialize(&mut scene, size, &physics_2d, &physics_3d)?;
        game.project_settings_changed(&settings);
        scene.prepare_assets(&renderer).await?;
        game.scene_changed(&scene);

        let window_focused = window.has_focus();
        Ok(Self {
            window,
            renderer,
            egui_context,
            egui_state,
            scene,
            game,
            input: Input::default(),
            cursor_lock_requested: false,
            cursor_grab: None,
            cursor_before_grab: None,
            window_focused,
            last_frame: Instant::now(),
            fixed_accumulator: Duration::ZERO,
            physics_2d,
            physics_3d,
            settings,
            has_project_settings,
        })
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.renderer.resize(width, height);
        self.game.resize(&self.scene, width, height);
    }

    fn sync_cursor_lock(&mut self) {
        let active = should_capture_cursor(
            self.cursor_lock_requested,
            self.game.simulation_state(),
            self.window_focused,
        );
        if active && self.cursor_grab.is_none() {
            let mode = match self.window.set_cursor_grab(CursorGrabMode::Locked) {
                Ok(()) => CursorGrabMode::Locked,
                Err(locked_error) => match self.window.set_cursor_grab(CursorGrabMode::Confined) {
                    Ok(()) => CursorGrabMode::Confined,
                    Err(confined_error) => {
                        log::error!("Cannot lock the cursor: {locked_error}; {confined_error}");
                        self.cursor_lock_requested = false;
                        return;
                    }
                },
            };
            self.cursor_before_grab = self.input.cursor_position();
            self.cursor_grab = Some(mode);
            self.window.set_cursor_visible(false);
            self.input.set_cursor_capture(true);
        } else if !active && self.cursor_grab.take().is_some() {
            if let Err(error) = self.window.set_cursor_grab(CursorGrabMode::None) {
                log::error!("Cannot release the cursor: {error}");
            }
            self.window.set_cursor_visible(true);
            self.input.set_cursor_capture(false);
            if self.window_focused
                && let Some(position) = self.cursor_before_grab.take()
                && let Err(error) = self
                    .window
                    .set_cursor_position(winit::dpi::PhysicalPosition::new(position.x, position.y))
            {
                log::error!("Cannot restore the cursor position: {error}");
            }
        }
        if self.cursor_grab.is_some() {
            self.window.set_cursor_visible(false);
        }
        if self.cursor_grab == Some(CursorGrabMode::Confined) {
            let size = self.window.inner_size();
            if let Err(error) = self
                .window
                .set_cursor_position(winit::dpi::PhysicalPosition::new(
                    size.width / 2,
                    size.height / 2,
                ))
            {
                log::error!("Cannot keep the confined cursor centered: {error}");
                self.cursor_lock_requested = false;
                self.sync_cursor_lock();
            }
        }
    }

    fn update_and_render(&mut self) -> Result<()> {
        let delta = self.last_frame.elapsed();
        self.last_frame = Instant::now();

        let diagnostics = FrameDiagnostics {
            fps: self.renderer.fps(),
            fps_stats: self.renderer.take_fps_stats(),
            wireframe_enabled: self.renderer.wireframe_enabled(),
            collider_view_enabled: self.renderer.collider_view_enabled(),
            wireframe_overlay_enabled: self.renderer.wireframe_overlay_enabled(),
            gizmos_enabled: self.renderer.gizmos_enabled(),
        };
        self.game
            .update(&self.scene, &self.input, delta, &diagnostics);
        self.renderer
            .prepare_viewport_ui(&self.scene, &self.egui_context);
        let egui_input = self.egui_state.take_egui_input(&self.window);
        let egui_output = {
            let game = &mut self.game;
            let scene = &self.scene;
            self.egui_context
                .run_ui(egui_input, |ui| game.egui_ui(ui, scene))
        };
        self.egui_state
            .handle_platform_output(&self.window, egui_output.platform_output.clone());
        self.process_editor_commands();
        self.process_window_commands();

        if self.game.simulation_state() == SimulationState::Running {
            core::input::with_current_input(&self.input, || self.scene.update(delta));

            let fixed_delta = Duration::from_secs_f64(1.0 / self.settings.fixed_update_hz as f64);
            self.fixed_accumulator += delta.min(Duration::from_millis(250));
            while self.fixed_accumulator >= fixed_delta {
                self.game.fixed_update(
                    &self.scene,
                    &self.input,
                    &mut self.physics_2d,
                    &mut self.physics_3d,
                    fixed_delta,
                );
                core::input::with_current_input(&self.input, || {
                    self.scene.fixed_update(fixed_delta)
                });
                self.physics_2d.step(&self.scene, fixed_delta);
                self.physics_3d.step(&self.scene, fixed_delta);
                self.fixed_accumulator -= fixed_delta;
            }
        } else {
            self.fixed_accumulator = Duration::ZERO;
            self.physics_3d.reset_render_interpolation();
        }

        if let Some(requested) = core::input::take_cursor_lock_request() {
            self.cursor_lock_requested = requested;
        }
        if self.game.simulation_state() == SimulationState::Stopped {
            self.cursor_lock_requested = false;
        }
        self.sync_cursor_lock();
        self.input.clear_frame_state();
        if self.game.simulation_state() == SimulationState::Running {
            let fixed_delta = Duration::from_secs_f64(1.0 / self.settings.fixed_update_hz as f64);
            self.physics_3d.prepare_render_interpolation(
                self.settings.physics_interpolation_3d,
                (self.fixed_accumulator.as_secs_f64() / fixed_delta.as_secs_f64()) as f32,
            );
        }
        let result = self
            .renderer
            .render_with_egui(&self.scene, &self.egui_context, egui_output);
        self.physics_3d.clear_render_interpolation();
        result
    }

    fn process_window_commands(&mut self) {
        for command in self.game.take_window_commands() {
            match command {
                WindowCommand::SetSettings(settings) => {
                    if !settings.is_valid() {
                        log::error!(
                            "Ignoring invalid window size {}x{}",
                            settings.width,
                            settings.height
                        );
                        continue;
                    }

                    match settings.mode {
                        WindowMode::Windowed => {
                            self.window.set_fullscreen(None);
                            if let Some(size) = self.window.request_inner_size(PhysicalSize::new(
                                settings.width,
                                settings.height,
                            )) {
                                self.resize(size.width, size.height);
                            }
                        }
                        WindowMode::Fullscreen => {
                            self.window
                                .set_fullscreen(Some(Fullscreen::Borderless(None)));
                        }
                    }
                }
            }
        }
    }

    fn process_editor_commands(&mut self) {
        let commands = self.game.take_editor_commands();
        let mut scene_changed = false;
        for command in commands {
            let silent_success = matches!(&command, EditorCommand::PrepareSceneAssets);
            let (message, result, changes_scene) = match command {
                EditorCommand::PrepareSceneAssets => {
                    #[cfg(not(target_arch = "wasm32"))]
                    let result = pollster::block_on(self.scene.prepare_assets(&self.renderer))
                        .map_err(|error| error.to_string());

                    #[cfg(target_arch = "wasm32")]
                    let result: Result<(), String> = Err(
                        "Preparing editor scene assets is unavailable in the browser".to_owned(),
                    );

                    ("Scene assets prepared".to_string(), result, false)
                }
                EditorCommand::SaveScene {
                    path,
                    excluded_objects,
                } => (
                    format!("Saved scene '{}'", path.display()),
                    self.scene
                        .save_excluding_objects(path, &excluded_objects)
                        .map_err(|error| format!("{error:#}")),
                    false,
                ),
                EditorCommand::SaveSceneExcludingRoots {
                    path,
                    excluded_roots,
                } => {
                    let result = self
                        .scene
                        .save_excluding_roots(&path, &excluded_roots)
                        .map_err(|error| format!("{error:#}"));
                    if result.is_ok() {
                        self.game.editor_scene_saved(&self.scene, &path);
                    }
                    (format!("Saved scene '{}'", path.display()), result, false)
                }
                EditorCommand::SaveObjectScene { path, object } => (
                    format!("Saved object scene '{}'", path.display()),
                    self.scene
                        .save_object(&object, &path)
                        .map_err(|error| format!("{error:#}")),
                    false,
                ),
                EditorCommand::LoadScene {
                    path,
                    preserved_roots,
                } => {
                    let message = format!("Loaded scene '{}'", path.display());
                    #[cfg(not(target_arch = "wasm32"))]
                    let result = {
                        let mut loaded = Scene::new();
                        pollster::block_on(loaded.load_from_path(path, &self.renderer))
                            .and_then(|()| {
                                if !loaded.add_roots(preserved_roots) {
                                    anyhow::bail!("Could not restore a preserved editor object");
                                }
                                self.scene = loaded;
                                Ok(())
                            })
                            .map_err(|error: anyhow::Error| format!("{error:#}"))
                    };

                    #[cfg(target_arch = "wasm32")]
                    let result: Result<(), String> = Err(
                        "Loading editor scenes from the local filesystem is unavailable in the browser"
                            .to_string(),
                    );

                    if result.is_ok() {
                        if self.has_project_settings {
                            rebase_scene_chunks(&self.scene, &self.settings);
                        }
                        self.physics_2d = PhysicsWorld2D::new();
                        self.physics_3d = PhysicsWorld3D::new();
                        self.physics_2d.set_gravity(self.settings.gravity_2d);
                        self.physics_3d.set_gravity(self.settings.gravity_3d);
                        self.fixed_accumulator = Duration::ZERO;
                    }
                    (message, result, true)
                }
                command @ (EditorCommand::RestoreScene { .. }
                | EditorCommand::UndoScene { .. }
                | EditorCommand::RedoScene { .. }
                | EditorCommand::RestoreSceneAtSource { .. }) => {
                    let (serialized, preserved_roots, source_path, source_is_local, message) =
                        match command {
                            EditorCommand::RestoreScene {
                                serialized,
                                preserved_roots,
                            } => (
                                serialized,
                                preserved_roots,
                                self.scene.source_path().map(PathBuf::from),
                                self.scene.source_is_local(),
                                "Scene restored",
                            ),
                            EditorCommand::UndoScene {
                                serialized,
                                preserved_roots,
                            } => (
                                serialized,
                                preserved_roots,
                                self.scene.source_path().map(PathBuf::from),
                                self.scene.source_is_local(),
                                "Scene edit undone",
                            ),
                            EditorCommand::RedoScene {
                                serialized,
                                preserved_roots,
                            } => (
                                serialized,
                                preserved_roots,
                                self.scene.source_path().map(PathBuf::from),
                                self.scene.source_is_local(),
                                "Scene edit redone",
                            ),
                            EditorCommand::RestoreSceneAtSource {
                                serialized,
                                preserved_roots,
                                source_path,
                                source_is_local,
                            } => (
                                serialized,
                                preserved_roots,
                                source_path,
                                source_is_local,
                                "Previous scene restored",
                            ),
                            _ => unreachable!(),
                        };
                    #[cfg(not(target_arch = "wasm32"))]
                    let result = pollster::block_on(self.scene.restore_from_ron_at_source(
                        &serialized,
                        &self.renderer,
                        preserved_roots,
                        source_path,
                        source_is_local,
                    ))
                    .map_err(|error| error.to_string());

                    #[cfg(target_arch = "wasm32")]
                    let result: Result<(), String> = Err(
                        "Restoring editor scene snapshots is unavailable in the browser"
                            .to_string(),
                    );

                    if result.is_ok() {
                        if self.has_project_settings {
                            rebase_scene_chunks(&self.scene, &self.settings);
                        }
                        self.physics_2d = PhysicsWorld2D::new();
                        self.physics_3d = PhysicsWorld3D::new();
                        self.physics_2d.set_gravity(self.settings.gravity_2d);
                        self.physics_3d.set_gravity(self.settings.gravity_3d);
                        self.fixed_accumulator = Duration::ZERO;
                    }
                    (message.to_string(), result, true)
                }
                EditorCommand::CreateObject {
                    mut parent,
                    name,
                    kind,
                    position,
                } => {
                    let object = parent.create_object(name);
                    match kind {
                        EditorObjectKind::Empty => {}
                        EditorObjectKind::Cube => {
                            let mut transform = Transform3D::new();
                            transform.override_position(position);
                            object.add_component(transform);
                            object.add_component(Mesh3D::cube(Vector3::new(1.0, 1.0, 1.0)));
                        }
                        EditorObjectKind::Sphere => {
                            let mut transform = Transform3D::new();
                            transform.override_position(position);
                            object.add_component(transform);
                            object.add_component(Mesh3D::sphere(0.5));
                        }
                    }
                    self.game.editor_object_created(&object);
                    ("Object created".to_string(), Ok(()), true)
                }
                EditorCommand::CreateRootObject { name } => {
                    let object = self.scene.create_object(name);
                    self.game.editor_object_created(&object);
                    ("Root object created".to_string(), Ok(()), true)
                }
                EditorCommand::CreateCube { mut parent, name } => {
                    let cube = parent.create_object(name);
                    cube.add_component(Transform3D::new());
                    cube.add_component(Mesh3D::cube(Vector3::new(1.0, 1.0, 1.0)));
                    self.game.editor_object_created(&cube);
                    ("Cube added".to_string(), Ok(()), true)
                }
                EditorCommand::DestroyObject(object) => {
                    self.scene.destroy_object(&object);
                    ("Object removed".to_string(), Ok(()), true)
                }
                EditorCommand::RenameObject { object, name } => {
                    if name.trim().is_empty() {
                        (
                            "Object renamed".to_string(),
                            Err("Object name cannot be empty".to_owned()),
                            true,
                        )
                    } else {
                        object.set_name(name);
                        ("Object renamed".to_string(), Ok(()), true)
                    }
                }
                EditorCommand::AddComponent {
                    object,
                    name,
                    component,
                } => {
                    let status = object.add_boxed_component(component);
                    (format!("{name}: {status}"), Ok(()), true)
                }
                EditorCommand::RemoveComponent {
                    object,
                    component_type,
                } => {
                    let name = component_type.name();
                    let result = if object.remove_component_type(component_type) {
                        Ok(())
                    } else {
                        Err(format!("Object does not have component {name}"))
                    };
                    (format!("Removed component {name}"), result, true)
                }
                EditorCommand::LoadMeshAsset { object, asset_path } => {
                    let result = self.load_mesh_asset(&object, asset_path);
                    ("Mesh loaded".to_string(), result, true)
                }
                EditorCommand::InstantiatePrefab {
                    mut parent,
                    prefab_path,
                } => {
                    #[cfg(not(target_arch = "wasm32"))]
                    let result = pollster::block_on(self.scene.instantiate_prefab(
                        &mut parent,
                        prefab_path,
                        &self.renderer,
                    ))
                    .map(|instance| self.game.editor_object_created(&instance))
                    .map_err(|error| error.to_string());

                    #[cfg(target_arch = "wasm32")]
                    let result: Result<(), String> = Err(
                        "Instantiating local prefab assets is unavailable in the browser"
                            .to_owned(),
                    );

                    ("Prefab instantiated".to_string(), result, true)
                }
                EditorCommand::MakePrefabLocal { instance } => {
                    let result = self
                        .scene
                        .make_prefab_local(&instance)
                        .map(|objects| {
                            if let Some(first) = objects.first() {
                                self.game.editor_object_created(first);
                            }
                        })
                        .map_err(|error| error.to_string());
                    ("Scene made local; references to the former scene wrapper must be reassigned".to_owned(), result, true)
                }
                EditorCommand::ReparentObject { object, new_parent } => {
                    let result = if self.scene.reparent_object(&object, new_parent.as_ref()) {
                        Ok(())
                    } else {
                        Err("The object cannot be moved to that location".to_owned())
                    };
                    ("Object reparented".to_string(), result, true)
                }
                EditorCommand::ToggleRenderMode(mode) => {
                    match mode {
                        RenderMode::Wireframe => self
                            .renderer
                            .set_wireframe_enabled(!self.renderer.wireframe_enabled()),
                        RenderMode::ColliderView => self
                            .renderer
                            .set_collider_view_enabled(!self.renderer.collider_view_enabled()),
                        RenderMode::WireframeOverlay => {
                            self.renderer.set_wireframe_overlay_enabled(
                                !self.renderer.wireframe_overlay_enabled(),
                            )
                        }
                        RenderMode::Gizmos => self
                            .renderer
                            .set_gizmos_enabled(!self.renderer.gizmos_enabled()),
                    }
                    ("Render mode updated".to_string(), Ok(()), false)
                }
                EditorCommand::SetChunkSizes {
                    chunk_size_2d,
                    chunk_size_3d,
                } => {
                    let mut settings = self.settings.clone();
                    settings.chunk_size_2d = chunk_size_2d;
                    settings.chunk_size_3d = chunk_size_3d;
                    if let Err(error) = settings.validate() {
                        (
                            "Game settings updated".to_string(),
                            Err(error.to_string()),
                            false,
                        )
                    } else {
                        core::transform::set_chunk_sizes(chunk_size_2d, chunk_size_3d);
                        rebase_scene_chunks(&self.scene, &settings);
                        self.settings = settings;
                        self.game.project_settings_changed(&self.settings);
                        ("Game settings updated".to_string(), Ok(()), true)
                    }
                }
                EditorCommand::SetProjectSettings(settings) => {
                    let result = self.apply_project_settings(settings, ProjectSettings::FILE_NAME);
                    ("Game settings updated".to_string(), result, true)
                }
            };
            if changes_scene && result.is_ok() {
                scene_changed = true;
            }
            if let Err(error) = &result {
                log::error!("{message}: {error}");
            }
            if !silent_success || result.is_err() {
                self.game.editor_command_result(&message, result);
            }
        }
        if scene_changed {
            self.game.scene_changed(&self.scene);
        }
    }

    fn apply_project_settings(
        &mut self,
        settings: ProjectSettings,
        path: impl AsRef<std::path::Path>,
    ) -> Result<(), String> {
        settings.validate().map_err(|error| error.to_string())?;
        if !self.renderer.supports_anti_aliasing(settings.anti_aliasing) {
            return Err(format!(
                "Unsupported anti-aliasing mode: {:?}",
                settings.anti_aliasing
            ));
        }
        if settings.anti_aliasing == core::render::AntiAliasing::Taa {
            use core::components::{
                ui::viewport_ui_frame,
                viewport::{Viewport, ViewportScene},
            };
            let rects = viewport_ui_frame(&self.egui_context).rects;
            let viewports = self
                .scene
                .descendants()
                .filter(|object| {
                    object
                        .component_status::<Viewport>()
                        .is_some_and(|status| status.is_active())
                        && object
                            .get_component::<Viewport>()
                            .and_then(|viewport| {
                                viewport.target().and_then(|target| target.resolve(object))
                            })
                            .is_some_and(|target| rects.contains_key(&target.identity()))
                })
                .collect::<Vec<_>>();
            let scene_wide = viewports.iter().any(|object| {
                object
                    .component_status::<ViewportScene>()
                    .is_some_and(|status| status.is_active())
            });
            if !scene_wide && viewports.len() > 1 {
                return Err("TAA supports only one active viewport.".to_owned());
            }
        }
        settings.save(path).map_err(|error| format!("{error:#}"))?;
        self.renderer
            .set_anti_aliasing(settings.anti_aliasing)
            .map_err(|error| error.to_string())?;
        self.renderer
            .set_chunk_render_distance(settings.chunk_render_distance);
        self.physics_2d.set_gravity(settings.gravity_2d);
        self.physics_3d.set_gravity(settings.gravity_3d);
        core::transform::set_chunk_sizes(settings.chunk_size_2d, settings.chunk_size_3d);
        rebase_scene_chunks(&self.scene, &settings);
        self.fixed_accumulator = Duration::ZERO;
        self.settings = settings;
        self.has_project_settings = true;
        self.game.project_settings_changed(&self.settings);
        Ok(())
    }

    fn load_mesh_asset(
        &mut self,
        object: &crate::core::scene::Object,
        asset_path: String,
    ) -> Result<(), String> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (object, asset_path);
            return Err(
                "Loading meshes from the local filesystem is unavailable in the browser".to_owned(),
            );
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self
                .scene
                .descendants()
                .any(|candidate| candidate.is_same_object(object))
            {
                return Err("The target object is not in the active scene".to_owned());
            }

            let mesh_template = Mesh3D::from_asset(asset_path.clone());
            if !object.is_component_compatible(&mesh_template) {
                return Err(
                    "The target object has components incompatible with a 3D mesh".to_owned(),
                );
            }
            let needs_transform = object.get_component::<Transform3D>().is_none();
            if needs_transform && !object.is_component_compatible(&Transform3D::new()) {
                return Err("The target object cannot accept a 3D transform".to_owned());
            }

            let model = pollster::block_on(self.renderer.load_model(&asset_path))
                .map_err(|error| format!("Could not load mesh '{asset_path}': {error}"))?;
            let materials = object
                .get_component::<Mesh3D>()
                .map(|mesh| {
                    mesh.material_slots()
                        .iter()
                        .flatten()
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            for material in materials {
                pollster::block_on(self.renderer.load_material_asset(&material))
                    .map_err(|error| format!("Could not load mesh material: {error}"))?;
            }

            if needs_transform {
                object.add_component(Transform3D::new());
            }
            if let Some(mut mesh) = object.get_component_mut::<Mesh3D>() {
                mesh.set_model_path(Some(asset_path));
                mesh.set_model(model);
            } else {
                let mut mesh = Mesh3D::from_asset(asset_path);
                mesh.set_model(model);
                object.add_component(mesh);
            }
            Ok(())
        }
    }
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
enum EngineEvent<G: Game> {
    Ready(State<G>),
    Failed(String),
}

struct App<G: Game> {
    #[cfg(target_arch = "wasm32")]
    proxy: Option<EventLoopProxy<EngineEvent<G>>>,
    game: Option<G>,
    state: Option<State<G>>,
    error: Option<anyhow::Error>,
    settings: ProjectSettings,
    has_project_settings: bool,
}

impl<G: Game> App<G> {
    #[cfg(not(target_arch = "wasm32"))]
    fn new(game: G, settings: ProjectSettings, has_project_settings: bool) -> Self {
        Self {
            game: Some(game),
            state: None,
            error: None,
            settings,
            has_project_settings,
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn new(
        game: G,
        settings: ProjectSettings,
        has_project_settings: bool,
        event_loop: &EventLoop<EngineEvent<G>>,
    ) -> Self {
        Self {
            proxy: Some(event_loop.create_proxy()),
            game: Some(game),
            state: None,
            error: None,
            settings,
            has_project_settings,
        }
    }

    fn create_window(&mut self, event_loop: &ActiveEventLoop) -> Option<Arc<Window>> {
        #[allow(unused_mut)]
        let mut attributes = Window::default_attributes().with_title(G::WINDOW_TITLE);

        let settings = self.settings.window;
        if !settings.is_valid() {
            self.error = Some(anyhow!(
                "Invalid initial window size {}x{}",
                settings.width,
                settings.height
            ));
            event_loop.exit();
            return None;
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
            let fullscreen = match settings.mode {
                WindowMode::Windowed => None,
                WindowMode::Fullscreen => Some(Fullscreen::Borderless(None)),
            };
            attributes = attributes
                .with_inner_size(PhysicalSize::new(settings.width, settings.height))
                .with_fullscreen(fullscreen);
        }

        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::JsCast;
            use winit::platform::web::WindowAttributesExtWebSys;

            const CANVAS_ID: &str = "canvas";
            let Some(browser_window) = wgpu::web_sys::window() else {
                let error = anyhow!("The browser window is unavailable");
                log::error!("{error}");
                self.error = Some(error);
                event_loop.exit();
                return None;
            };
            let Some(document) = browser_window.document() else {
                let error = anyhow!("The browser document is unavailable");
                log::error!("{error}");
                self.error = Some(error);
                event_loop.exit();
                return None;
            };
            let Some(canvas) = document.get_element_by_id(CANVAS_ID) else {
                let error = anyhow!("The browser document has no #{CANVAS_ID} canvas");
                log::error!("{error}");
                self.error = Some(error);
                event_loop.exit();
                return None;
            };
            attributes = attributes.with_canvas(Some(canvas.unchecked_into()));
        }

        match event_loop.create_window(attributes) {
            Ok(window) => Some(Arc::new(window)),
            Err(error) => {
                self.error = Some(error.into());
                event_loop.exit();
                None
            }
        }
    }
}

impl<G: Game> ApplicationHandler<EngineEvent<G>> for App<G> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }

        let Some(window) = self.create_window(event_loop) else {
            return;
        };
        let Some(game) = self.game.take() else {
            self.error = Some(anyhow!("Game initialization was requested more than once"));
            event_loop.exit();
            return;
        };

        #[cfg(not(target_arch = "wasm32"))]
        match pollster::block_on(State::new(
            window,
            game,
            self.settings.clone(),
            self.has_project_settings,
        )) {
            Ok(state) => self.state = Some(state),
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
            }
        }

        #[cfg(target_arch = "wasm32")]
        if let Some(proxy) = self.proxy.take() {
            let settings = self.settings.clone();
            let has_project_settings = self.has_project_settings;
            wasm_bindgen_futures::spawn_local(async move {
                let event = match State::new(window, game, settings, has_project_settings).await {
                    Ok(state) => EngineEvent::Ready(state),
                    Err(error) => EngineEvent::Failed(error.to_string()),
                };
                let _ = proxy.send_event(event);
            });
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: EngineEvent<G>) {
        match event {
            EngineEvent::Ready(state) => {
                let size = state.window.inner_size();
                let mut state = state;
                state.resize(size.width, size.height);
                state.window.request_redraw();
                self.state = Some(state);
            }
            EngineEvent::Failed(message) => {
                log::error!("{message}");
                self.error = Some(anyhow!(message));
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(state) = &mut self.state else {
            return;
        };
        let egui_response = state.egui_state.on_window_event(&state.window, &event);
        let viewport_pointer = state.game.simulation_state() == SimulationState::Running
            && !state.egui_context.egui_is_using_pointer()
            && state.input.cursor_position().is_some_and(|position| {
                let scale = f64::from(state.egui_context.pixels_per_point());
                let position = egui::pos2((position.x / scale) as f32, (position.y / scale) as f32);
                core::components::ui::viewport_ui_frame(&state.egui_context)
                    .rects
                    .values()
                    .any(|rect| rect.contains(position))
            });
        let forward_consumed = match &event {
            WindowEvent::CursorMoved { .. } | WindowEvent::Focused(false) => true,
            WindowEvent::MouseInput {
                state: winit::event::ElementState::Released,
                button,
                ..
            } => state.input.is_mouse_button_pressed(*button),
            WindowEvent::MouseInput {
                button: winit::event::MouseButton::Right,
                ..
            } => viewport_pointer,
            WindowEvent::KeyboardInput { event, .. }
                if event.state == winit::event::ElementState::Released =>
            {
                matches!(event.physical_key, winit::keyboard::PhysicalKey::Code(key) if state.input.is_key_pressed(key))
            }
            WindowEvent::KeyboardInput { event, .. } => {
                matches!(
                    event.physical_key,
                    winit::keyboard::PhysicalKey::Code(KeyCode::F5 | KeyCode::F8)
                )
            }
            _ => false,
        };
        if !egui_response.consumed || forward_consumed {
            state.input.process_window_event(&event);
        }

        match event {
            WindowEvent::CloseRequested => {
                if state.game.request_close() {
                    event_loop.exit();
                } else {
                    state.sync_cursor_lock();
                    state.window.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                state.window_focused = focused;
                state.sync_cursor_lock();
            }
            WindowEvent::Resized(size) => state.resize(size.width, size.height),
            WindowEvent::RedrawRequested => {
                if let Err(error) = state.update_and_render() {
                    self.error = Some(error);
                    event_loop.exit();
                } else if state.game.should_quit() {
                    event_loop.exit();
                }
            }
            _ => {}
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if let (Some(state), DeviceEvent::MouseMotion { delta }) = (&mut self.state, event) {
            state.input.process_raw_mouse_motion(delta);
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = &self.state {
            state.window.request_redraw();
        }
    }
}
