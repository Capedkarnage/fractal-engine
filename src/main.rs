// SPDX-License-Identifier: GPL-3.0-only
use anyhow::Result;
use cgmath::{InnerSpace, Quaternion, Rad, Rotation, Rotation3, Vector2, Vector3};
use fractal_engine_runtime::{
    EditorCommand, EditorObjectKind, Game, ProjectSettings, RenderMode, SimulationState,
    StartupScene, WindowMode, WindowSettings,
    core::{
        components::{
            camera::Camera,
            light::Light,
            mesh3d::Mesh3D,
            script_runtime,
            sprite2d::Sprite2D,
            ui::{
                AssetFilter, ConsolePerformance, DockPanelKind, EditorPanelLayout, EguiWidget,
                EguiWidgetKind, editor_panel_layout, set_editor_panel_layout,
            },
            viewport::{EditorGizmoViewport, Viewport, ViewportScene},
            world_environment::WorldEnvironment,
        },
        input::Input,
        physics::{
            Collider2D, Collider3D, PhysicsWorld2D, PhysicsWorld3D, RigidBody2D, RigidBody3D,
            StaticBody2D, StaticBody3D,
        },
        render::AntiAliasing,
        scene::{Component, ComponentType, Object, ObjectReference, Scene},
        transform::{Transform2D, Transform3D},
    },
    egui,
};
use serde::{Deserialize, Serialize};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::PathBuf,
    rc::Rc,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Duration,
};

#[cfg(not(target_arch = "wasm32"))]
mod project_build;
#[cfg(not(target_arch = "wasm32"))]
mod project_export;
#[cfg(not(target_arch = "wasm32"))]
mod project_manager;

const EDITOR_UI_ROOT_NAME: &str = "Editor UI";
const EDITOR_VIEWPORT_ROOT_NAME: &str = "Editor Viewport";

mod editor_gizmos;

#[derive(Clone, Copy)]
enum PlaybackAction {
    Play,
    PlayMainScene,
    Pause,
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SceneFileAction {
    Save,
    Load,
    SaveObject,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProjectAction {
    Close,
    Quit,
}

struct ComponentDefinition {
    name: &'static str,
    create: fn() -> Box<dyn Component>,
}

fn component_definitions() -> Vec<ComponentDefinition> {
    let definitions = vec![
        ComponentDefinition {
            name: "Camera (2D)",
            create: || Box::new(Camera::new_2d(16.0 / 9.0)),
        },
        ComponentDefinition {
            name: "Camera (3D)",
            create: || Box::new(Camera::new_3d(16.0 / 9.0)),
        },
        ComponentDefinition {
            name: "Collider2D",
            create: || Box::new(Collider2D::cuboid([0.5, 0.5])),
        },
        ComponentDefinition {
            name: "Collider3D",
            create: || Box::new(Collider3D::cuboid([0.5, 0.5, 0.5])),
        },
        ComponentDefinition {
            name: "Egui Widget (Button)",
            create: || Box::new(EguiWidget::button("Button")),
        },
        ComponentDefinition {
            name: "Egui Widget (Component Picker)",
            create: create_component_picker,
        },
        ComponentDefinition {
            name: "Egui Widget (Console)",
            create: || Box::new(EguiWidget::console()),
        },
        ComponentDefinition {
            name: "Egui Widget (Dock Panel: Bottom)",
            create: || Box::new(EguiWidget::dock_panel(DockPanelKind::Bottom)),
        },
        ComponentDefinition {
            name: "Egui Widget (Dock Panel: Central)",
            create: || Box::new(EguiWidget::dock_panel(DockPanelKind::Central)),
        },
        ComponentDefinition {
            name: "Egui Widget (Dock Panel: Left)",
            create: || Box::new(EguiWidget::dock_panel(DockPanelKind::Left)),
        },
        ComponentDefinition {
            name: "Egui Widget (Dock Panel: Right)",
            create: || Box::new(EguiWidget::dock_panel(DockPanelKind::Right)),
        },
        ComponentDefinition {
            name: "Egui Widget (Dock Panel: Top)",
            create: || Box::new(EguiWidget::dock_panel(DockPanelKind::Top)),
        },
        ComponentDefinition {
            name: "Egui Widget (File Explorer)",
            create: || Box::new(EguiWidget::file_explorer()),
        },
        ComponentDefinition {
            name: "Egui Widget (Editor Root)",
            create: || Box::new(EguiWidget::editor_root()),
        },
        ComponentDefinition {
            name: "Egui Widget (Grid)",
            create: || Box::new(EguiWidget::grid(2)),
        },
        ComponentDefinition {
            name: "Egui Widget (Horizontal)",
            create: || Box::new(EguiWidget::horizontal()),
        },
        ComponentDefinition {
            name: "Egui Widget (Inspector)",
            create: || Box::new(EguiWidget::inspector()),
        },
        ComponentDefinition {
            name: "Egui Widget (Label)",
            create: || Box::new(EguiWidget::label("Label")),
        },
        ComponentDefinition {
            name: "Egui Widget (Menu Button)",
            create: || Box::new(EguiWidget::menu_button("Menu")),
        },
        ComponentDefinition {
            name: "Egui Widget (Panel)",
            create: || Box::new(EguiWidget::panel("Panel")),
        },
        ComponentDefinition {
            name: "Egui Widget (Scene Tree)",
            create: || Box::new(EguiWidget::scene_tree()),
        },
        ComponentDefinition {
            name: "Egui Widget (Scroll Area)",
            create: || Box::new(EguiWidget::scroll_area()),
        },
        ComponentDefinition {
            name: "Egui Widget (Separator)",
            create: || Box::new(EguiWidget::separator()),
        },
        ComponentDefinition {
            name: "Egui Widget (Text Input)",
            create: || Box::new(EguiWidget::text_input("Enter text")),
        },
        ComponentDefinition {
            name: "Egui Widget (Toggle Button)",
            create: || Box::new(EguiWidget::toggle_button("Toggle", false)),
        },
        ComponentDefinition {
            name: "Egui Widget (Toolbar)",
            create: || Box::new(EguiWidget::toolbar()),
        },
        ComponentDefinition {
            name: "Egui Widget (Vertical)",
            create: || Box::new(EguiWidget::vertical()),
        },
        ComponentDefinition {
            name: "Egui Widget (Viewport)",
            create: || Box::new(EguiWidget::viewport()),
        },
        ComponentDefinition {
            name: "Light (Ambient)",
            create: || Box::new(Light::ambient(Vector3::new(1.0, 1.0, 1.0), 0.2)),
        },
        ComponentDefinition {
            name: "Light (Directional)",
            create: || Box::new(Light::directional(Vector3::new(1.0, 1.0, 1.0), 1.0)),
        },
        ComponentDefinition {
            name: "Light (Point)",
            create: || Box::new(Light::point(Vector3::new(1.0, 1.0, 1.0), 1.0, 10.0)),
        },
        ComponentDefinition {
            name: "Light (Spot)",
            create: || {
                Box::new(Light::spot(
                    Vector3::new(1.0, 1.0, 1.0),
                    1.0,
                    10.0,
                    20.0,
                    35.0,
                ))
            },
        },
        ComponentDefinition {
            name: "Mesh3D",
            create: || Box::new(Mesh3D::cube(Vector3::new(1.0, 1.0, 1.0))),
        },
        ComponentDefinition {
            name: "RigidBody2D",
            create: || Box::new(RigidBody2D::new()),
        },
        ComponentDefinition {
            name: "RigidBody3D",
            create: || Box::new(RigidBody3D::new()),
        },
        ComponentDefinition {
            name: "Sprite2D",
            create: || Box::new(Sprite2D::new(Vector2::new(32.0, 32.0))),
        },
        ComponentDefinition {
            name: "StaticBody2D",
            create: || Box::new(StaticBody2D),
        },
        ComponentDefinition {
            name: "StaticBody3D",
            create: || Box::new(StaticBody3D),
        },
        ComponentDefinition {
            name: "Transform2D",
            create: || Box::new(Transform2D::new()),
        },
        ComponentDefinition {
            name: "Transform3D",
            create: || Box::new(Transform3D::new()),
        },
        ComponentDefinition {
            name: "Viewport",
            create: || Box::new(Viewport::new()),
        },
        ComponentDefinition {
            name: "Viewport Scene Scope",
            create: || Box::new(ViewportScene),
        },
        ComponentDefinition {
            name: "WorldEnvironment",
            create: || Box::new(WorldEnvironment::new()),
        },
    ];
    definitions
}

fn create_component_picker() -> Box<dyn Component> {
    let options = component_option_names();
    Box::new(EguiWidget::component_picker(options))
}

fn component_option_names() -> Vec<String> {
    let mut names = component_definitions()
        .into_iter()
        .map(|definition| definition.name.to_owned())
        .collect::<Vec<_>>();
    for name in script_runtime::component_names() {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

fn plan_component_requirements(
    object: &Object,
    component: &dyn Component,
    definitions: &[ComponentDefinition],
    planned: &mut Vec<(String, Box<dyn Component>)>,
    ancestors: &[(ComponentType, Vec<ComponentType>)],
    existing_types: &[ComponentType],
) {
    if !object.is_component_compatible(component) {
        return;
    }

    let component_type = component.component_type();
    let mut context = ancestors.to_vec();
    if !context.iter().any(|(kind, _)| *kind == component_type) {
        context.push((component_type, component.incompatible_components()));
    }

    for required in component.required_components() {
        if existing_types.contains(&required)
            || planned
                .iter()
                .any(|(_, item)| item.component_type() == required)
            || context.iter().any(|(kind, _)| *kind == required)
        {
            continue;
        }

        let Some(definition) = definitions
            .iter()
            .find(|definition| (definition.create)().component_type() == required)
        else {
            continue;
        };
        let candidate = (definition.create)();
        let candidate_type = candidate.component_type();
        let candidate_incompatible = candidate.incompatible_components();
        let conflicts_with_context = context.iter().any(|(kind, incompatible)| {
            *kind == candidate_type
                || candidate_incompatible.contains(kind)
                || incompatible.contains(&candidate_type)
        });
        let conflicts_with_plan = planned.iter().any(|(_, planned_component)| {
            let planned_type = planned_component.component_type();
            candidate_incompatible.contains(&planned_type)
                || planned_component
                    .incompatible_components()
                    .contains(&candidate_type)
        });
        if conflicts_with_context
            || conflicts_with_plan
            || !object.is_component_compatible(&*candidate)
        {
            continue;
        }

        let mut next_context = context.clone();
        next_context.push((candidate_type, candidate_incompatible.clone()));
        plan_component_requirements(
            object,
            &*candidate,
            definitions,
            planned,
            &next_context,
            existing_types,
        );

        let conflicts_with_plan = planned.iter().any(|(_, planned_component)| {
            let planned_type = planned_component.component_type();
            candidate_incompatible.contains(&planned_type)
                || planned_component
                    .incompatible_components()
                    .contains(&candidate_type)
        });
        if !conflicts_with_plan && object.is_component_compatible(&*candidate) {
            planned.push((definition.name.to_owned(), candidate));
        }
    }
}

#[derive(Default)]
struct FramePerformanceAccumulator {
    elapsed: Duration,
    frame_count: usize,
    total_frame_time_ms: f64,
    current_frame_time_ms: f32,
    current_fps: f32,
    min_frame_time_ms: Option<f32>,
    max_frame_time_ms: Option<f32>,
}

impl FramePerformanceAccumulator {
    fn record(&mut self, delta: Duration, reported_fps: f32) -> Option<ConsolePerformance> {
        if delta.is_zero() {
            return None;
        }

        let frame_time_ms = delta.as_secs_f64() * 1000.0;
        if !frame_time_ms.is_finite() || frame_time_ms <= 0.0 {
            return None;
        }
        let frame_time_ms = frame_time_ms as f32;
        let measured_fps = 1000.0 / frame_time_ms;
        self.elapsed += delta;
        self.frame_count += 1;
        self.total_frame_time_ms += f64::from(frame_time_ms);
        self.current_frame_time_ms = frame_time_ms;
        self.current_fps = if reported_fps.is_finite() && reported_fps > 0.0 {
            reported_fps
        } else {
            measured_fps
        };
        self.min_frame_time_ms = Some(
            self.min_frame_time_ms
                .map_or(frame_time_ms, |min| min.min(frame_time_ms)),
        );
        self.max_frame_time_ms = Some(
            self.max_frame_time_ms
                .map_or(frame_time_ms, |max| max.max(frame_time_ms)),
        );

        if self.elapsed < Duration::from_secs(1) {
            return None;
        }

        let elapsed_seconds = self.elapsed.as_secs_f32();
        let performance = ConsolePerformance {
            fps: self.current_fps,
            min_fps: 1000.0 / self.max_frame_time_ms.unwrap_or(frame_time_ms),
            max_fps: 1000.0 / self.min_frame_time_ms.unwrap_or(frame_time_ms),
            average_fps: self.frame_count as f32 / elapsed_seconds,
            frame_time_ms: self.current_frame_time_ms,
            min_frame_time_ms: self.min_frame_time_ms.unwrap_or(frame_time_ms),
            max_frame_time_ms: self.max_frame_time_ms.unwrap_or(frame_time_ms),
            average_frame_time_ms: (self.total_frame_time_ms / self.frame_count as f64) as f32,
        };
        *self = Self::default();
        Some(performance)
    }
}

#[derive(Clone)]
struct SceneHistoryEntry {
    serialized: String,
    source_path: Option<PathBuf>,
    source_is_local: bool,
}

enum SceneOpenTarget {
    File { path: PathBuf, back: bool },
    Previous(SceneHistoryEntry),
}

enum LeaveAction {
    Open(SceneOpenTarget),
    OpenAndPlay(SceneOpenTarget),
    Project(ProjectAction),
}

enum LeaveSaveState {
    ChoosingPath,
    SavingScene {
        expected_message: String,
        path: PathBuf,
    },
    SavingSettings,
}

struct SceneChangeInFlight {
    expected_message: String,
    previous: Option<SceneHistoryEntry>,
    pop_history: bool,
    source_path: Option<PathBuf>,
}

#[derive(Clone)]
struct UndoSnapshot {
    serialized: String,
    selection: Option<ObjectReference>,
}

#[derive(Clone, Copy)]
enum HistoryDirection {
    Undo,
    Redo,
}

struct HistoryRestore {
    direction: HistoryDirection,
    target: UndoSnapshot,
    previous: UndoSnapshot,
}

struct UndoHistory {
    limit: usize,
    entries: VecDeque<UndoSnapshot>,
    redo_entries: VecDeque<UndoSnapshot>,
    current: Option<UndoSnapshot>,
    grouping: bool,
}

impl Default for UndoHistory {
    fn default() -> Self {
        Self {
            limit: 64,
            entries: VecDeque::new(),
            redo_entries: VecDeque::new(),
            current: None,
            grouping: false,
        }
    }
}

impl UndoHistory {
    fn set_limit(&mut self, limit: usize) {
        self.limit = limit.max(1);
        while self.entries.len() > self.limit {
            self.entries.pop_front();
        }
        while self.redo_entries.len() > self.limit {
            self.redo_entries.pop_front();
        }
    }

    fn reset(&mut self, snapshot: UndoSnapshot) {
        self.entries.clear();
        self.redo_entries.clear();
        self.current = Some(snapshot);
        self.grouping = false;
    }

    fn observe(&mut self, snapshot: UndoSnapshot, interacting: bool) {
        if let Some(current) = &mut self.current {
            if current.serialized != snapshot.serialized {
                self.redo_entries.clear();
                if !self.grouping {
                    self.entries.push_back(current.clone());
                    while self.entries.len() > self.limit {
                        self.entries.pop_front();
                    }
                }
                self.grouping = interacting;
            } else if !interacting {
                self.grouping = false;
            }
        }
        self.current = Some(snapshot);
        if !interacting {
            self.grouping = false;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct EditorRenderOptions {
    wireframe: bool,
    colliders: bool,
    overlay: bool,
    gizmos: bool,
}

impl Default for EditorRenderOptions {
    fn default() -> Self {
        Self {
            wireframe: false,
            colliders: false,
            overlay: false,
            gizmos: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct EditorOptions {
    render: EditorRenderOptions,
    gizmo: editor_gizmos::GizmoSettings,
    camera_speed: f32,
    asset_filter: AssetFilter,
    console_collapsed: bool,
    undo_limit: usize,
    #[cfg(not(target_arch = "wasm32"))]
    export_target: project_export::ExportTarget,
}

impl Default for EditorOptions {
    fn default() -> Self {
        Self {
            render: EditorRenderOptions::default(),
            gizmo: editor_gizmos::GizmoSettings::default(),
            camera_speed: 6.0,
            asset_filter: AssetFilter::default(),
            console_collapsed: false,
            undo_limit: 64,
            #[cfg(not(target_arch = "wasm32"))]
            export_target: project_export::ExportTarget::default(),
        }
    }
}

impl EditorOptions {
    fn is_valid(&self) -> bool {
        self.gizmo.is_valid()
            && self.camera_speed.is_finite()
            && (0.5..=1000.0).contains(&self.camera_speed)
            && !(self.render.wireframe && self.render.overlay)
            && self.undo_limit > 0
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct EditorConfig {
    options: EditorOptions,
    layout: EditorPanelLayout,
}

#[cfg(not(target_arch = "wasm32"))]
fn config_dir() -> PathBuf {
    let var = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let base = if cfg!(windows) {
        var("APPDATA")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|home| home.join(".config")))
    };
    base.map(|base| base.join("fractal-engine"))
        .unwrap_or_default()
}

#[cfg(not(target_arch = "wasm32"))]
fn read_config(directory: &std::path::Path) -> Result<EditorConfig> {
    match std::fs::read_to_string(directory.join("editor.fdat")) {
        Ok(text) => Ok(ron::from_str(&text)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn update_config(
    directory: &std::path::Path,
    change: impl FnOnce(&mut EditorConfig),
) -> Result<()> {
    let mut config = read_config(directory)?;
    change(&mut config);
    std::fs::create_dir_all(directory)?;
    let text = ron::ser::to_string_pretty(&config, ron::ser::PrettyConfig::default())?;
    fractal_engine_runtime::core::file_io::write_atomic(
        &directory.join("editor.fdat"),
        text.as_bytes(),
    )?;
    Ok(())
}

#[derive(Default)]
struct EngineEditor {
    project_root: PathBuf,
    engine_root: PathBuf,
    selected_object: Rc<RefCell<Option<Object>>>,
    scene_tree_root: Option<Object>,
    scene_tree_widget: Option<Object>,
    file_explorer_widget: Option<Object>,
    inspector_widget: Option<Object>,
    pending_commands: Rc<RefCell<Vec<EditorCommand>>>,
    status: Rc<RefCell<String>>,
    status_widget: Option<Object>,
    console_widget: Option<Object>,
    editor_ui_root: Option<Object>,
    editor_viewport: Option<Object>,
    editor_camera: Option<Object>,
    editor_camera_yaw: f32,
    editor_camera_pitch: f32,
    editor_camera_speed: f32,
    editor_camera_looking: bool,
    frame_delta: Duration,
    frame_performance: FramePerformanceAccumulator,
    game_settings_open: Rc<Cell<bool>>,
    game_settings: Option<ProjectSettings>,
    draft_game_settings: Option<ProjectSettings>,
    scene_file_action: Rc<Cell<Option<SceneFileAction>>>,
    requested_save: Rc<Cell<bool>>,
    scene_save_object: Option<Object>,
    scene_file_path: String,
    confirm_scene_overwrite: bool,
    saved_scene_path: Option<PathBuf>,
    scene_save_in_flight: Option<PathBuf>,
    saved_scene_snapshot: Option<String>,
    refresh_scene_baseline: bool,
    scene_snapshot_error: Option<String>,
    scene_history: Vec<SceneHistoryEntry>,
    dialog_scene_open: Option<PathBuf>,
    pending_scene_open: Option<SceneOpenTarget>,
    scene_change_in_flight: Option<SceneChangeInFlight>,
    leave_action: Option<LeaveAction>,
    leave_save_state: Option<LeaveSaveState>,
    leave_saved_path: Option<PathBuf>,
    leave_ready: bool,
    pending_previous_scene: Option<SceneHistoryEntry>,
    game_viewport_scene_scope: Option<Object>,
    editor_roots: Vec<Object>,
    render_mode_buttons: Vec<(Object, RenderMode)>,
    simulation_state: Cell<SimulationState>,
    requested_playback_action: Rc<Cell<Option<PlaybackAction>>>,
    requested_build: Rc<Cell<bool>>,
    build_receiver: Option<Receiver<Result<(String, bool), String>>>,
    build_progress: Option<Receiver<String>>,
    play_after_build: bool,
    play_after_scene_open: bool,
    engine_library_fingerprint: Option<(u64, std::time::SystemTime)>,
    #[cfg(not(target_arch = "wasm32"))]
    export_open: Rc<Cell<bool>>,
    #[cfg(not(target_arch = "wasm32"))]
    confirm_export_replace: bool,
    #[cfg(not(target_arch = "wasm32"))]
    export_target: project_export::ExportTarget,
    #[cfg(not(target_arch = "wasm32"))]
    export_receiver: Option<Receiver<Result<String, String>>>,
    #[cfg(not(target_arch = "wasm32"))]
    export_progress: Option<Receiver<String>>,
    play_snapshot: Option<String>,
    restore_clean_baseline_after_play: bool,
    viewport_rect: Option<egui::Rect>,
    transform_gizmos: editor_gizmos::TransformGizmos,
    requested_project_action: Rc<Cell<Option<ProjectAction>>>,
    quit: bool,
    panel_layout_initialized: bool,
    panel_layout_saved: Option<EditorPanelLayout>,
    editor_options_saved: Option<EditorOptions>,
    editor_options_attempted: Option<EditorOptions>,
    render_options: EditorRenderOptions,
    restore_render_options: bool,
    startup_scene_error: Option<String>,
    undo_history: UndoHistory,
    undo_in_flight: Option<HistoryRestore>,
    history_restored: bool,
    undo_interacting: bool,
    undo_reset_after_load: bool,
    undo_resume_after_play: bool,
    undo_refresh_after_settings: bool,
    undo_tracking_error: Option<String>,
    editor_settings_open: Rc<Cell<bool>>,
    requested_undo: Rc<Cell<bool>>,
    requested_redo: Rc<Cell<bool>>,
    config_dir: PathBuf,
}

impl EngineEditor {
    fn capture_undo_snapshot(&mut self, scene: &Scene) -> Option<UndoSnapshot> {
        match scene.serialize_excluding_roots(&self.editor_roots) {
            Ok(serialized) => {
                self.undo_tracking_error = None;
                let selection = self
                    .selected_object
                    .borrow()
                    .as_ref()
                    .filter(|selected| {
                        scene
                            .descendants()
                            .any(|object| object.is_same_object(selected))
                    })
                    .map(ObjectReference::from_object);
                Some(UndoSnapshot {
                    serialized,
                    selection,
                })
            }
            Err(error) => {
                let message = format!("Cannot track undo history: {error:#}");
                if self.undo_tracking_error.as_deref() != Some(&message) {
                    self.set_status(message.clone());
                    self.undo_tracking_error = Some(message);
                }
                self.undo_history.entries.clear();
                self.undo_history.redo_entries.clear();
                self.undo_history.current = None;
                self.undo_history.grouping = false;
                None
            }
        }
    }

    fn observe_undo(&mut self, scene: &Scene, interacting: bool) {
        if self.simulation_state.get() != SimulationState::Stopped
            || self.play_snapshot.is_some()
            || self.undo_in_flight.is_some()
        {
            return;
        }
        if let Some(snapshot) = self.capture_undo_snapshot(scene) {
            self.undo_history.observe(snapshot, interacting);
        }
    }

    fn request_undo(&mut self, scene: &Scene) {
        self.request_history_restore(scene, HistoryDirection::Undo);
    }

    fn request_redo(&mut self, scene: &Scene) {
        self.request_history_restore(scene, HistoryDirection::Redo);
    }

    fn request_history_restore(&mut self, scene: &Scene, direction: HistoryDirection) {
        if self.simulation_state.get() != SimulationState::Stopped
            || self.play_snapshot.is_some()
            || self.undo_in_flight.is_some()
            || self.pending_scene_open.is_some()
            || self.scene_change_in_flight.is_some()
            || self.build_receiver.is_some()
            || self
                .pending_commands
                .borrow()
                .iter()
                .any(|command| !matches!(command, EditorCommand::ToggleRenderMode(_)))
        {
            self.set_status("Wait for the current operation to finish before changing history.");
            return;
        }
        self.observe_undo(scene, false);
        if self.undo_tracking_error.is_some() {
            return;
        }
        let (target, action_name) = match direction {
            HistoryDirection::Undo => (self.undo_history.entries.back(), "undo"),
            HistoryDirection::Redo => (self.undo_history.redo_entries.back(), "redo"),
        };
        let Some(target) = target.cloned() else {
            self.set_status(format!("Nothing to {action_name}."));
            return;
        };
        let Some(previous) = self.undo_history.current.clone() else {
            self.set_status("Scene history is unavailable.");
            return;
        };
        self.pending_commands.borrow_mut().push(match direction {
            HistoryDirection::Undo => EditorCommand::UndoScene {
                serialized: target.serialized.clone(),
                preserved_roots: self.editor_roots.clone(),
            },
            HistoryDirection::Redo => EditorCommand::RedoScene {
                serialized: target.serialized.clone(),
                preserved_roots: self.editor_roots.clone(),
            },
        });
        self.undo_in_flight = Some(HistoryRestore {
            direction,
            target,
            previous,
        });
    }

    fn draw_editor_settings(&mut self, ui: &mut egui::Ui) {
        let mut open = self.editor_settings_open.get();
        if !open {
            return;
        }
        egui::Window::new("Editor Settings")
            .open(&mut open)
            .collapsible(false)
            .show(ui.ctx(), |ui| {
                let mut limit = self.undo_history.limit;
                ui.horizontal(|ui| {
                    ui.label("Undo history size");
                    ui.add(egui::DragValue::new(&mut limit).range(1..=usize::MAX));
                });
                ui.weak("Larger histories use more memory.");
                self.undo_history.set_limit(limit);
            });
        self.editor_settings_open.set(open);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn initialize_editor_options(&mut self) {
        if self.config_dir.as_os_str().is_empty() {
            return;
        }
        let options = match read_config(&self.config_dir) {
            Ok(config) if config.options.is_valid() => config.options,
            Ok(_) => {
                self.set_status("Cannot load editor options: invalid values.");
                return;
            }
            Err(error) => {
                self.set_status(format!("Cannot load editor options: {error}"));
                return;
            }
        };
        self.transform_gizmos.apply_settings(&options.gizmo);
        self.editor_camera_speed = options.camera_speed;
        self.undo_history.set_limit(options.undo_limit);
        self.render_options = options.render.clone();
        self.restore_render_options = true;
        self.export_target = options.export_target;
        if let Some(browser) = &self.file_explorer_widget
            && let Some(mut widget) = browser.get_component_mut::<EguiWidget>()
        {
            widget.set_asset_filter(options.asset_filter);
        }
        if let Some(console) = &self.console_widget
            && let Some(mut widget) = console.get_component_mut::<EguiWidget>()
        {
            widget.set_console_collapsed(options.console_collapsed);
        }
        self.editor_options_saved = Some(options);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save_editor_options(&mut self, context: &egui::Context) {
        if self.editor_options_saved.is_none() || context.input(|input| input.pointer.any_down()) {
            return;
        }
        let options = EditorOptions {
            render: self.render_options.clone(),
            gizmo: self.transform_gizmos.settings(),
            camera_speed: self.editor_camera_speed,
            asset_filter: self
                .file_explorer_widget
                .as_ref()
                .and_then(|object| object.get_component::<EguiWidget>())
                .map_or(AssetFilter::default(), |widget| widget.asset_filter()),
            console_collapsed: self
                .console_widget
                .as_ref()
                .and_then(|object| object.get_component::<EguiWidget>())
                .is_some_and(|widget| widget.console_collapsed()),
            export_target: self.export_target,
            undo_limit: self.undo_history.limit,
        };
        if self.editor_options_saved.as_ref() == Some(&options)
            || self.editor_options_attempted.as_ref() == Some(&options)
        {
            return;
        }
        let result = update_config(&self.config_dir, |config| config.options = options.clone());
        match result {
            Ok(()) => {
                self.editor_options_saved = Some(options);
                self.editor_options_attempted = None;
            }
            Err(error) => {
                self.editor_options_attempted = Some(options);
                self.set_status(format!("Cannot save editor options: {error:#}"));
            }
        }
    }

    fn update_playback_shortcut(&mut self, play_pause: bool, stop: bool) {
        if stop {
            self.requested_playback_action
                .set(Some(PlaybackAction::Stop));
        } else if play_pause {
            self.requested_playback_action
                .set(Some(match self.simulation_state.get() {
                    SimulationState::Running => PlaybackAction::Pause,
                    SimulationState::Paused | SimulationState::Stopped => PlaybackAction::Play,
                }));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn initialize_panel_layout(&mut self, context: &egui::Context) {
        if self.panel_layout_initialized || self.config_dir.as_os_str().is_empty() {
            return;
        }
        self.panel_layout_initialized = true;
        let layout = match read_config(&self.config_dir) {
            Ok(config) if config.layout.is_valid() => config.layout,
            Ok(_) => {
                self.set_status("Cannot load editor panel sizes: invalid sizes.");
                return;
            }
            Err(error) => {
                self.set_status(format!("Cannot load editor panel sizes: {error}"));
                return;
            }
        };
        set_editor_panel_layout(context, layout.clone());
        self.panel_layout_saved = Some(layout);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save_panel_layout(&mut self, context: &egui::Context) {
        if context.input(|input| input.pointer.any_down()) {
            return;
        }
        let (Some(previous), Some(layout)) =
            (&self.panel_layout_saved, editor_panel_layout(context))
        else {
            return;
        };
        if *previous == layout {
            return;
        }
        let result = update_config(&self.config_dir, |config| config.layout = layout.clone());
        self.panel_layout_saved = Some(layout);
        if let Err(error) = result {
            self.set_status(format!("Cannot save editor panel sizes: {error:#}"));
        }
    }

    fn add_widget(parent: &mut Object, name: &str, widget: EguiWidget) -> Object {
        let object = parent.create_object(name);
        object.add_component(widget);
        object
    }

    fn set_status(&self, message: impl Into<String>) {
        let message = message.into();
        self.push_console_line(&message);
        *self.status.borrow_mut() = message;
    }

    fn push_console_line(&self, line: &str) {
        if let Some(console_widget) = &self.console_widget
            && let Some(mut widget) = console_widget.get_component_mut::<EguiWidget>()
        {
            widget.push_console_line(line);
        }
    }

    fn connect_playback_button(&self, button: &Object, action: PlaybackAction) {
        let requested_action = Rc::clone(&self.requested_playback_action);
        button
            .activated()
            .connect(move |_| requested_action.set(Some(action)));
    }

    fn create_editor_ui(&mut self, scene: &mut Scene) {
        if self.scene_file_path.is_empty() {
            self.scene_file_path = "res/scene.fscn".to_owned();
        }
        let mut editor_root = scene.create_object(EDITOR_UI_ROOT_NAME);
        editor_root.add_component(EguiWidget::editor_root());
        self.editor_ui_root = Some(editor_root.clone_handle());
        self.scene_tree_root = None;
        self.editor_roots.push(editor_root.clone_handle());

        let mut toolbar = Self::add_widget(
            &mut editor_root,
            "Toolbar",
            EguiWidget::dock_panel(DockPanelKind::Top),
        );
        let mut toolbar_layout =
            Self::add_widget(&mut toolbar, "Toolbar Layout", EguiWidget::toolbar());
        let mut file_group = Self::add_widget(
            &mut toolbar_layout,
            "File Menu Group",
            EguiWidget::horizontal(),
        );
        let mut file_menu = Self::add_widget(
            &mut file_group,
            "File Menu",
            EguiWidget::menu_button("File"),
        );

        let mut edit_menu = Self::add_widget(
            &mut file_group,
            "Edit Menu",
            EguiWidget::menu_button("Edit"),
        );
        let undo_button = Self::add_widget(&mut edit_menu, "Undo", EguiWidget::button("Undo"));
        let requested_undo = Rc::clone(&self.requested_undo);
        undo_button
            .activated()
            .connect(move |_| requested_undo.set(true));
        let redo_button = Self::add_widget(&mut edit_menu, "Redo", EguiWidget::button("Redo"));
        let requested_redo = Rc::clone(&self.requested_redo);
        redo_button
            .activated()
            .connect(move |_| requested_redo.set(true));

        let mut window_menu = Self::add_widget(
            &mut file_group,
            "Window Menu",
            EguiWidget::menu_button("Window"),
        );
        let extension_button = Self::add_widget(
            &mut window_menu,
            "Extensions",
            EguiWidget::button("Extensions"),
        );

        let save_button =
            Self::add_widget(&mut file_menu, "Save Scene", EguiWidget::button("Save"));
        let requested_save = Rc::clone(&self.requested_save);
        save_button.activated().connect(move |_| {
            requested_save.set(true);
        });

        let load_button =
            Self::add_widget(&mut file_menu, "Load Scene", EguiWidget::button("Load"));
        let scene_file_action = Rc::clone(&self.scene_file_action);
        load_button.activated().connect(move |_| {
            scene_file_action.set(Some(SceneFileAction::Load));
        });

        let settings_button = Self::add_widget(
            &mut edit_menu,
            "Game Settings",
            EguiWidget::button("Game Settings"),
        );
        let game_settings_open = Rc::clone(&self.game_settings_open);
        settings_button
            .activated()
            .connect(move |_| game_settings_open.set(true));

        let editor_settings = Self::add_widget(
            &mut edit_menu,
            "Editor Settings",
            EguiWidget::button("Editor Settings"),
        );
        let editor_settings_open = Rc::clone(&self.editor_settings_open);
        editor_settings
            .activated()
            .connect(move |_| editor_settings_open.set(true));

        #[cfg(not(target_arch = "wasm32"))]
        {
            for (title, action) in [
                ("Close Project", ProjectAction::Close),
                ("Quit", ProjectAction::Quit),
            ] {
                let button = Self::add_widget(&mut file_menu, title, EguiWidget::button(title));
                let requested = Rc::clone(&self.requested_project_action);
                button
                    .activated()
                    .connect(move |_| requested.set(Some(action)));
            }
            let export = Self::add_widget(&mut file_group, "Export", EguiWidget::button("Export"));
            let export_open = Rc::clone(&self.export_open);
            export.activated().connect(move |_| export_open.set(true));
        }

        let mut playback_group = Self::add_widget(
            &mut toolbar_layout,
            "Playback Controls",
            EguiWidget::horizontal(),
        );
        let build = Self::add_widget(&mut playback_group, "Build", EguiWidget::button("Build"));
        let requested_build = Rc::clone(&self.requested_build);
        build
            .activated()
            .connect(move |_| requested_build.set(true));

        for (label, action) in [
            ("Play", PlaybackAction::Play),
            ("Play Main Scene", PlaybackAction::PlayMainScene),
            ("Pause", PlaybackAction::Pause),
            ("Stop", PlaybackAction::Stop),
        ] {
            let button = Self::add_widget(&mut playback_group, label, EguiWidget::button(label));
            self.connect_playback_button(&button, action);
        }

        let mut render_group = Self::add_widget(
            &mut toolbar_layout,
            "Render Mode Controls",
            EguiWidget::horizontal(),
        );
        for (label, mode) in [
            ("Wireframe", RenderMode::Wireframe),
            ("Colliders", RenderMode::ColliderView),
            ("Overlay", RenderMode::WireframeOverlay),
            ("Gizmos", RenderMode::Gizmos),
        ] {
            let button = Self::add_widget(
                &mut render_group,
                label,
                EguiWidget::toggle_button(label, false),
            );
            let pending_commands = Rc::clone(&self.pending_commands);
            button.activated().connect(move |_| {
                pending_commands
                    .borrow_mut()
                    .push(EditorCommand::ToggleRenderMode(mode));
            });
            self.render_mode_buttons.push((button.clone_handle(), mode));
        }

        let mut inspector = Self::add_widget(
            &mut editor_root,
            "Inspector Panel",
            EguiWidget::dock_panel(DockPanelKind::Left),
        );
        let options = component_option_names();
        let mut inspector_widget = EguiWidget::inspector();
        inspector_widget.set_component_options(options);
        self.inspector_widget = Some(Self::add_widget(
            &mut inspector,
            "Inspector",
            inspector_widget,
        ));

        let mut hierarchy = Self::add_widget(
            &mut editor_root,
            "Hierarchy",
            EguiWidget::dock_panel(DockPanelKind::Right),
        );
        self.scene_tree_widget = Some(Self::add_widget(
            &mut hierarchy,
            "Scene Tree",
            EguiWidget::scene_tree_excluding_roots(vec![
                EDITOR_UI_ROOT_NAME.to_owned(),
                EDITOR_VIEWPORT_ROOT_NAME.to_owned(),
            ]),
        ));
        self.file_explorer_widget = Some(Self::add_widget(
            &mut hierarchy,
            "File Explorer",
            EguiWidget::file_explorer(),
        ));

        let mut status_panel = Self::add_widget(
            &mut editor_root,
            "Status Panel",
            EguiWidget::dock_panel(DockPanelKind::Bottom),
        );
        self.console_widget = Some(Self::add_widget(
            &mut status_panel,
            "Console",
            EguiWidget::console(),
        ));
        self.status_widget = Some(Self::add_widget(
            &mut status_panel,
            "Editor Status",
            EguiWidget::label("Ready"),
        ));

        let _central = Self::add_widget(
            &mut editor_root,
            "Viewport Panel",
            EguiWidget::dock_panel(DockPanelKind::Central),
        );
    }

    fn main_scene_path(&self) -> Option<PathBuf> {
        match &self.game_settings.as_ref()?.startup_scene {
            StartupScene::File(path) => Some(PathBuf::from(path)),
            _ => None,
        }
    }

    fn is_main_scene(&self, scene: &Scene) -> bool {
        let current = self
            .saved_scene_path
            .as_deref()
            .or_else(|| scene.source_path());
        let (Some(current), Some(main)) = (current, self.main_scene_path()) else {
            return false;
        };
        match (current.canonicalize(), main.canonicalize()) {
            (Ok(current), Ok(main)) => current == main,
            _ => current == main,
        }
    }

    fn scene_back_target(&self, scene: &Scene) -> Option<SceneOpenTarget> {
        if self.is_main_scene(scene) {
            return None;
        }
        self.scene_history
            .last()
            .cloned()
            .map(SceneOpenTarget::Previous)
            .or_else(|| {
                self.main_scene_path()
                    .map(|path| SceneOpenTarget::File { path, back: true })
            })
    }

    fn begin_leave(&mut self, action: LeaveAction) {
        if self.leave_action.is_some() {
            return;
        }
        if self.pending_scene_open.is_some() || self.scene_change_in_flight.is_some() {
            self.set_status("Wait for the current scene to finish opening.");
            return;
        }
        self.leave_saved_path = None;
        self.leave_action = Some(action);
    }

    fn capture_scene_baseline(&mut self, scene: &Scene, saved: bool) {
        if !saved {
            self.saved_scene_snapshot = None;
            return;
        }
        match scene.serialize_excluding_roots(&self.editor_roots) {
            Ok(snapshot) => {
                self.saved_scene_snapshot = Some(snapshot);
                self.scene_snapshot_error = None;
            }
            Err(error) => {
                self.saved_scene_snapshot = None;
                let message = format!("Cannot track unsaved scene changes: {error:#}");
                self.scene_snapshot_error = Some(message.clone());
                self.set_status(message);
            }
        }
    }

    fn scene_has_unsaved_changes(&mut self, scene: &Scene) -> bool {
        let pending_rename = self
            .inspector_widget
            .as_ref()
            .and_then(|inspector| inspector.get_component::<EguiWidget>())
            .is_some_and(|widget| widget.has_pending_rename(scene));
        let pending_edits = self.pending_commands.borrow().iter().any(|command| {
            matches!(
                command,
                EditorCommand::CreateObject { .. }
                    | EditorCommand::CreateRootObject { .. }
                    | EditorCommand::CreateCube { .. }
                    | EditorCommand::DestroyObject(_)
                    | EditorCommand::RenameObject { .. }
                    | EditorCommand::AddComponent { .. }
                    | EditorCommand::RemoveComponent { .. }
                    | EditorCommand::LoadMeshAsset { .. }
                    | EditorCommand::InstantiatePrefab { .. }
                    | EditorCommand::MakePrefabLocal { .. }
                    | EditorCommand::ReparentObject { .. }
                    | EditorCommand::SetChunkSizes { .. }
            )
        });
        if pending_rename || pending_edits {
            return true;
        }
        let Some(saved) = self.saved_scene_snapshot.as_ref() else {
            return true;
        };
        let local_path = self.saved_scene_path.as_deref().or_else(|| {
            scene
                .source_is_local()
                .then(|| scene.source_path())
                .flatten()
        });
        if local_path.is_some_and(|path| !path.is_file()) {
            return true;
        }
        if let Some(snapshot) = &self.play_snapshot {
            return snapshot != saved;
        }
        match scene.serialize_excluding_roots(&self.editor_roots) {
            Ok(snapshot) => {
                self.scene_snapshot_error = None;
                snapshot != *saved
            }
            Err(error) => {
                let message = format!("Cannot track unsaved scene changes: {error:#}");
                if self.scene_snapshot_error.as_deref() != Some(&message) {
                    self.set_status(message.clone());
                    self.scene_snapshot_error = Some(message);
                }
                true
            }
        }
    }

    fn queue_leave_scene_save(&mut self, path: PathBuf) {
        self.scene_save_in_flight = Some(path.clone());
        self.leave_save_state = Some(LeaveSaveState::SavingScene {
            expected_message: format!("Saved scene '{}'", path.display()),
            path: path.clone(),
        });
        self.pending_commands
            .borrow_mut()
            .push(EditorCommand::SaveSceneExcludingRoots {
                path,
                excluded_roots: self.editor_roots.clone(),
            });
    }

    fn save_current_scene(&mut self, scene: &Scene) {
        if self.simulation_state.get() != SimulationState::Stopped {
            self.set_status("Stop the simulation before saving a scene.");
            return;
        }
        if self.scene_save_in_flight.is_some()
            || self.pending_scene_open.is_some()
            || self.scene_change_in_flight.is_some()
            || self.leave_action.is_some()
        {
            self.set_status("Wait for the current scene operation to finish before saving.");
            return;
        }
        let path = self.saved_scene_path.clone().or_else(|| {
            scene
                .source_is_local()
                .then(|| scene.source_path().map(PathBuf::from))
                .flatten()
        });
        if let Some(path) = path {
            self.scene_save_in_flight = Some(path.clone());
            self.pending_commands
                .borrow_mut()
                .push(EditorCommand::SaveSceneExcludingRoots {
                    path,
                    excluded_roots: self.editor_roots.clone(),
                });
        } else {
            self.scene_file_path = scene
                .source_path()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_else(|| "res/scene.fscn".to_owned());
            self.confirm_scene_overwrite = false;
            self.scene_file_action.set(Some(SceneFileAction::Save));
        }
    }

    fn finish_leave(&mut self, scene: &Scene) {
        if !self.leave_ready {
            return;
        }
        self.leave_ready = false;
        let is_forward_open = matches!(
            self.leave_action,
            Some(
                LeaveAction::Open(SceneOpenTarget::File { back: false, .. })
                    | LeaveAction::OpenAndPlay(SceneOpenTarget::File { back: false, .. })
            )
        );
        if is_forward_open {
            let path = self
                .leave_saved_path
                .clone()
                .or_else(|| self.saved_scene_path.clone())
                .or_else(|| scene.source_path().map(PathBuf::from));
            let entry = if let Some(path) = path {
                #[cfg(not(target_arch = "wasm32"))]
                let text = fractal_engine_runtime::core::resource_pack::read_project_text(&path)
                    .map_err(|error| error.to_string());
                #[cfg(target_arch = "wasm32")]
                let text = std::fs::read_to_string(&path).map_err(|error| error.to_string());
                match text {
                    Ok(serialized) => SceneHistoryEntry {
                        serialized,
                        source_path: Some(path),
                        source_is_local: self.leave_saved_path.is_some()
                            || self.saved_scene_path.is_some()
                            || scene.source_is_local(),
                    },
                    Err(error) => {
                        self.set_status(format!("Cannot preserve the previous scene: {error}"));
                        return;
                    }
                }
            } else {
                match ron::ser::to_string(&Scene::new()) {
                    Ok(serialized) => SceneHistoryEntry {
                        serialized,
                        source_path: None,
                        source_is_local: false,
                    },
                    Err(error) => {
                        self.set_status(format!("Cannot preserve the previous scene: {error}"));
                        return;
                    }
                }
            };
            self.pending_previous_scene = Some(entry);
        }
        match self.leave_action.take() {
            Some(LeaveAction::Open(target)) => {
                self.request_scene_open(target);
                if self.pending_scene_open.is_none() {
                    self.pending_previous_scene = None;
                }
            }
            Some(LeaveAction::OpenAndPlay(target)) => {
                self.play_after_scene_open = true;
                self.request_scene_open(target);
                if self.pending_scene_open.is_none() {
                    self.play_after_scene_open = false;
                    self.pending_previous_scene = None;
                }
            }
            Some(LeaveAction::Project(action)) => {
                if action == ProjectAction::Close {
                    let result = std::env::current_exe()
                        .and_then(|exe| std::process::Command::new(exe).spawn());
                    if let Err(error) = result {
                        self.set_status(format!("Could not open the project manager: {error}"));
                        return;
                    }
                }
                self.quit = true;
            }
            None => {}
        }
        self.leave_saved_path = None;
    }

    fn request_scene_open(&mut self, target: SceneOpenTarget) {
        if self.simulation_state.get() != SimulationState::Stopped {
            self.set_status("Stop the simulation before opening a scene.");
            return;
        }
        if self.pending_scene_open.is_some() || self.scene_change_in_flight.is_some() {
            self.set_status("Wait for the current scene to finish opening.");
            return;
        }
        if self.play_after_build {
            self.set_status("Wait for the current build and play request to finish.");
            return;
        }
        self.start_build(false);
        if self.build_receiver.is_some() {
            self.pending_scene_open = Some(target);
        }
    }

    fn queue_scene_open(&mut self, target: SceneOpenTarget) {
        let forward = matches!(&target, SceneOpenTarget::File { back: false, .. });
        let previous = if forward {
            let Some(previous) = self.pending_previous_scene.take() else {
                self.set_status("Cannot open the scene: the previous scene was not preserved.");
                return;
            };
            Some(previous)
        } else {
            None
        };
        let (command, expected_message, pop_history, source_path) = match target {
            SceneOpenTarget::File { path, .. } => {
                let message = format!("Loaded scene '{}'", path.display());
                let source_path = Some(path.clone());
                (
                    EditorCommand::LoadScene {
                        path,
                        preserved_roots: self.editor_roots.clone(),
                    },
                    message,
                    false,
                    source_path,
                )
            }
            SceneOpenTarget::Previous(entry) => {
                let source_path = entry.source_path.clone();
                (
                    EditorCommand::RestoreSceneAtSource {
                        serialized: entry.serialized,
                        source_path: entry.source_path,
                        source_is_local: entry.source_is_local,
                        preserved_roots: self.editor_roots.clone(),
                    },
                    "Previous scene restored".to_owned(),
                    true,
                    source_path,
                )
            }
        };
        self.scene_change_in_flight = Some(SceneChangeInFlight {
            expected_message,
            previous,
            pop_history,
            source_path,
        });
        self.pending_commands.borrow_mut().push(command);
    }

    fn process_scene_tree_requests(&mut self, scene: &Scene) {
        let requests = self
            .scene_tree_widget
            .as_ref()
            .and_then(|tree_widget| tree_widget.get_component_mut::<EguiWidget>())
            .map(|mut widget| {
                (
                    widget.take_create_root_request(),
                    widget.take_create_child_request(),
                    widget.take_delete_object_request(),
                    widget.take_reparent_request(),
                    widget.take_scene_drop_request(),
                    widget.take_make_local_request(),
                    widget.take_open_linked_request(),
                    widget.take_scene_back_request(),
                )
            });
        if let Some((true, _, _, _, _, _, _, _)) = requests {
            self.pending_commands
                .borrow_mut()
                .push(EditorCommand::CreateRootObject {
                    name: "New Object".to_owned(),
                });
        }
        if let Some((_, Some(identity), _, _, _, _, _, _)) = requests
            && let Some(parent) = scene.find_object_by_identity(identity)
        {
            self.pending_commands
                .borrow_mut()
                .push(EditorCommand::CreateObject {
                    parent,
                    name: "New Object".to_owned(),
                    kind: EditorObjectKind::Empty,
                    position: Vector3::new(0.0, 0.0, 0.0),
                });
        }
        if let Some((_, _, Some(identity), _, _, _, _, _)) = requests
            && let Some(object) = scene.find_object_by_identity(identity)
        {
            self.pending_commands
                .borrow_mut()
                .push(EditorCommand::DestroyObject(object));
        }
        if let Some((_, _, _, Some((identity, parent_identity)), _, _, _, _)) = &requests
            && let Some(object) = scene.find_object_by_identity(*identity)
        {
            let new_parent =
                parent_identity.and_then(|parent| scene.find_object_by_identity(parent));
            if parent_identity.is_none() || new_parent.is_some() {
                self.pending_commands
                    .borrow_mut()
                    .push(EditorCommand::ReparentObject { object, new_parent });
            }
        }
        if let Some((_, _, _, _, Some((path, identity)), _, _, _)) = &requests
            && let Some(object) = scene.find_object_by_identity(*identity)
        {
            self.pending_commands
                .borrow_mut()
                .push(EditorCommand::InstantiatePrefab {
                    parent: object,
                    prefab_path: path.clone(),
                });
        }
        if let Some((_, _, _, _, _, Some(identity), _, _)) = &requests
            && let Some(instance) = scene.find_object_by_identity(*identity)
        {
            self.pending_commands
                .borrow_mut()
                .push(EditorCommand::MakePrefabLocal { instance });
        }
        if let Some((_, _, _, _, _, _, Some(path), _)) = &requests {
            self.begin_leave(LeaveAction::Open(SceneOpenTarget::File {
                path: PathBuf::from(path),
                back: false,
            }));
        } else if let Some((_, _, _, _, _, _, _, true)) = requests
            && let Some(target) = self.scene_back_target(scene)
        {
            self.begin_leave(LeaveAction::Open(target));
        }
    }

    fn process_inspector_requests(&mut self, scene: &Scene) {
        let requests = self
            .inspector_widget
            .as_ref()
            .and_then(|inspector| inspector.get_component_mut::<EguiWidget>())
            .map(|mut widget| {
                (
                    widget.take_rename_object_request(),
                    widget.take_remove_component_request(),
                    widget.take_asset_refresh_request(),
                )
            });
        let Some((rename, remove_component, refresh_assets)) = requests else {
            return;
        };
        if let Some((identity, name)) = rename
            && let Some(object) = scene.find_object_by_identity(identity)
            && object.name() != name
        {
            self.pending_commands
                .borrow_mut()
                .push(EditorCommand::RenameObject { object, name });
        }
        let Some(object) = self.selected_object.borrow().clone() else {
            return;
        };
        if let Some(component_name) = remove_component
            && let Some((component_type, _)) = object
                .component_statuses()
                .into_iter()
                .find(|(component_type, _)| component_type.name() == component_name)
        {
            self.pending_commands
                .borrow_mut()
                .push(EditorCommand::RemoveComponent {
                    object,
                    component_type,
                });
        }
        if refresh_assets {
            self.pending_commands
                .borrow_mut()
                .push(EditorCommand::PrepareSceneAssets);
        }
    }

    fn process_file_explorer_request(&mut self, scene: &Scene) {
        let requests = self
            .file_explorer_widget
            .as_ref()
            .and_then(|explorer| explorer.get_component_mut::<EguiWidget>())
            .map(|mut widget| {
                (
                    widget.take_mesh_asset_request(),
                    widget.take_prefab_asset_request(),
                    widget.take_main_scene_request(),
                    widget.take_open_scene_request(),
                    widget.take_save_object_request(),
                )
            });
        let Some((mesh_asset, prefab_asset, main_scene, open_scene, save_object)) = requests else {
            return;
        };
        if let Some((identity, directory)) = save_object {
            if self.simulation_state.get() != SimulationState::Stopped {
                self.set_status("Stop the simulation before saving an object as a scene.");
            } else if let Some(object) = scene.find_object_by_identity(identity) {
                let name = object.name().replace(['/', '\\'], "_");
                self.scene_file_path = PathBuf::from(directory)
                    .join(format!("{name}.fscn"))
                    .to_string_lossy()
                    .into_owned();
                self.scene_save_object = Some(object);
                self.confirm_scene_overwrite = false;
                self.scene_file_action
                    .set(Some(SceneFileAction::SaveObject));
            } else {
                self.set_status("Cannot find the dragged object.");
            }
        }
        if let Some(path) = main_scene {
            self.set_main_scene(path);
        }
        if let Some(path) = open_scene {
            self.begin_leave(LeaveAction::Open(SceneOpenTarget::File {
                path: PathBuf::from(path),
                back: false,
            }));
        }
        if mesh_asset.is_none() && prefab_asset.is_none() {
            return;
        }
        let Some(object) = self.selected_object.borrow().clone() else {
            self.set_status("Select a parent object before loading an asset.");
            return;
        };
        let mut commands = self.pending_commands.borrow_mut();
        if let Some(asset_path) = mesh_asset {
            commands.push(EditorCommand::LoadMeshAsset {
                object: object.clone_handle(),
                asset_path,
            });
        }
        if let Some(prefab_path) = prefab_asset {
            commands.push(EditorCommand::InstantiatePrefab {
                parent: object,
                prefab_path,
            });
        }
    }

    fn set_main_scene(&mut self, path: String) {
        if self.game_settings != self.draft_game_settings {
            self.set_status("Apply or revert unsaved Game Settings before setting the main scene.");
        } else if let Some(mut settings) = self.game_settings.clone() {
            settings.startup_scene = StartupScene::File(path);
            self.pending_commands
                .borrow_mut()
                .push(EditorCommand::SetProjectSettings(settings));
        } else {
            self.set_status("Game Settings are not available yet.");
        }
    }

    fn process_component_request(&mut self) {
        let component_name = self
            .inspector_widget
            .as_ref()
            .and_then(|inspector| inspector.get_component_mut::<EguiWidget>())
            .and_then(|mut widget| widget.take_selected_component());
        let Some(component_name) = component_name else {
            return;
        };
        let Some(object) = self.selected_object.borrow().clone() else {
            self.set_status("Select an object before adding a component.");
            return;
        };
        let component = match script_runtime::create_component(&component_name) {
            Ok(Some(component)) => component,
            Ok(None) => {
                let Some(definition) = component_definitions()
                    .into_iter()
                    .find(|definition| definition.name == component_name)
                else {
                    self.set_status(format!("Unknown component: {component_name}"));
                    return;
                };
                (definition.create)()
            }
            Err(error) => {
                self.set_status(format!(
                    "Could not create script component '{component_name}': {error}"
                ));
                return;
            }
        };
        let mut required_components = Vec::new();
        let definitions = component_definitions();
        let existing_types = object
            .component_statuses()
            .into_iter()
            .map(|(component_type, _)| component_type)
            .collect::<Vec<_>>();
        plan_component_requirements(
            &object,
            &*component,
            &definitions,
            &mut required_components,
            &[],
            &existing_types,
        );
        let mut commands = self.pending_commands.borrow_mut();
        for (name, required) in required_components {
            commands.push(EditorCommand::AddComponent {
                object: object.clone_handle(),
                name,
                component: required,
            });
        }
        commands.push(EditorCommand::AddComponent {
            object,
            name: component_name,
            component,
        });
    }

    fn process_playback_action(&mut self, scene: &Scene) {
        let Some(action) = self.requested_playback_action.take() else {
            return;
        };
        match action {
            PlaybackAction::Play => match self.simulation_state.get() {
                SimulationState::Running => {}
                SimulationState::Paused => self.simulation_state.set(SimulationState::Running),
                SimulationState::Stopped => {
                    if self.pending_scene_open.is_some()
                        || self.scene_change_in_flight.is_some()
                        || self.undo_in_flight.is_some()
                    {
                        self.set_status("Wait for the scene to finish opening before playing.");
                        return;
                    }
                    if !self.can_start_simulation(scene) {
                        self.set_status("TAA supports only one active game viewport.");
                        return;
                    }
                    self.start_build(true);
                }
            },
            PlaybackAction::PlayMainScene => match self.simulation_state.get() {
                SimulationState::Running if self.is_main_scene(scene) => {}
                SimulationState::Running => {
                    self.set_status("Stop the simulation before playing the main scene.");
                }
                SimulationState::Paused if self.is_main_scene(scene) => {
                    self.simulation_state.set(SimulationState::Running);
                }
                SimulationState::Paused => {
                    self.set_status("Stop the simulation before playing the main scene.");
                }
                SimulationState::Stopped => {
                    if self.pending_scene_open.is_some()
                        || self.scene_change_in_flight.is_some()
                        || self.undo_in_flight.is_some()
                    {
                        self.set_status("Wait for the scene to finish opening before playing.");
                        return;
                    }
                    let Some(path) = self.main_scene_path() else {
                        self.set_status("No main scene is configured in Game Settings.");
                        return;
                    };
                    if self.is_main_scene(scene) {
                        if !self.can_start_simulation(scene) {
                            self.set_status("TAA supports only one active game viewport.");
                            return;
                        }
                        self.start_build(true);
                    } else {
                        self.begin_leave(LeaveAction::OpenAndPlay(SceneOpenTarget::File {
                            path,
                            back: false,
                        }));
                    }
                }
            },
            PlaybackAction::Pause => {
                if self.simulation_state.get() == SimulationState::Running {
                    self.simulation_state.set(SimulationState::Paused);
                }
            }
            PlaybackAction::Stop => {
                self.play_after_build = false;
                self.play_after_scene_open = false;
                self.simulation_state.set(SimulationState::Stopped);
                self.disable_game_viewport_scene_scope();
                self.enable_editor_viewport();
                if let Some(snapshot) = &self.play_snapshot {
                    self.pending_commands
                        .borrow_mut()
                        .push(EditorCommand::RestoreScene {
                            serialized: snapshot.clone(),
                            preserved_roots: self.editor_roots.clone(),
                        });
                }
            }
        }
    }

    fn start_play_after_scene_open(&mut self, scene: &Scene) {
        if !self.play_after_scene_open
            || self.pending_scene_open.is_some()
            || self.scene_change_in_flight.is_some()
            || self.build_receiver.is_some()
        {
            return;
        }
        self.play_after_scene_open = false;
        match script_runtime::validate_scene_scripts(scene) {
            Ok(()) => self.start_simulation(scene),
            Err(error) => self.set_status(format!(
                "The main scene could not be played because {error}"
            )),
        }
    }

    fn can_start_simulation(&self, scene: &Scene) -> bool {
        let viewports = self.game_viewports(scene);
        !self.game_settings.as_ref().is_some_and(|settings| {
            settings.anti_aliasing == AntiAliasing::Taa
                && viewports.len() > 1
                && !viewports.iter().any(|object| {
                    object
                        .component_status::<ViewportScene>()
                        .is_some_and(|status| status.is_active())
                })
        })
    }

    fn start_simulation(&mut self, scene: &Scene) {
        if !self.can_start_simulation(scene) {
            self.set_status("TAA supports only one active game viewport.");
            return;
        }
        let was_clean = !self.scene_has_unsaved_changes(scene);
        match scene.serialize_excluding_roots(&self.editor_roots) {
            Ok(snapshot) => {
                self.play_snapshot = Some(snapshot);
                self.restore_clean_baseline_after_play = was_clean;
                self.enable_game_viewport_scene_scope(scene);
                self.disable_editor_viewport();
                self.simulation_state.set(SimulationState::Running);
            }
            Err(error) => self.set_status(format!("Could not start simulation: {error}")),
        }
    }

    fn start_build(&mut self, play_after_build: bool) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.export_receiver.is_some() {
            self.set_status("Wait for the export to finish before building.");
            return;
        }
        if self.simulation_state.get() != SimulationState::Stopped {
            self.set_status("Stop the simulation before building.");
            return;
        }
        if self.build_receiver.is_some() {
            self.play_after_build |= play_after_build;
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(original_engine) = self.engine_library_fingerprint else {
                self.set_status(
                    "Cannot build because the running engine library could not be inspected.",
                );
                return;
            };
            let (sender, receiver) = mpsc::channel();
            let (progress_sender, progress_receiver) = mpsc::channel();
            let project = self.project_root.clone();
            let engine = self.engine_root.clone();
            match std::thread::Builder::new()
                .name("project-build".to_owned())
                .spawn(move || {
                    let result = project_build::build_project_with_progress(
                        &engine,
                        &project,
                        original_engine,
                        &mut |line| {
                            let _ = progress_sender.send(line.to_owned());
                        },
                    )
                    .map_err(|error| format!("{error:#}"));
                    let _ = sender.send(result);
                }) {
                Ok(_) => {
                    self.build_receiver = Some(receiver);
                    self.build_progress = Some(progress_receiver);
                    self.play_after_build = play_after_build;
                    self.set_status("Building project...");
                }
                Err(error) => self.set_status(format!("Could not start project build: {error}")),
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn draw_export_dialog(&mut self, ui: &mut egui::Ui) {
        if !self.export_open.get() {
            return;
        }
        let mut open = true;
        let mut submit = false;
        egui::Window::new("Export Game")
            .open(&mut open)
            .collapsible(false)
            .show(ui.ctx(), |ui| {
                let previous_target = self.export_target;
                egui::ComboBox::from_label("Platform")
                    .selected_text(format!("{:?} (x86-64)", self.export_target))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.export_target, project_export::ExportTarget::Linux, "Linux (x86-64)");
                        ui.selectable_value(&mut self.export_target, project_export::ExportTarget::Windows, "Windows (x86-64)");
                    });
                if self.export_target != previous_target {
                    self.confirm_export_replace = false;
                }
                let destination = self.project_root.join("export").join(self.export_target.folder());
                ui.label(format!("Export folder: {}", destination.display()));
                if destination.exists() {
                    ui.checkbox(&mut self.confirm_export_replace, "Replace the existing export folder and all of its contents");
                }
                ui.weak("Export uses the saved project settings, main scene, and assets. Save changes first.");
                if self.simulation_state.get() != SimulationState::Stopped {
                    ui.weak("Stop the simulation before exporting.");
                }
                if self.build_receiver.is_some() || self.export_receiver.is_some() {
                    ui.weak("Wait for the current build or export to finish.");
                }
                submit = ui.add_enabled(
                    (!destination.exists() || self.confirm_export_replace)
                        && self.simulation_state.get() == SimulationState::Stopped
                        && self.build_receiver.is_none()
                        && self.export_receiver.is_none(),
                    egui::Button::new("Export"),
                ).clicked();
            });
        self.export_open.set(open);
        if !open {
            self.confirm_export_replace = false;
        }
        if submit {
            let project = self.project_root.clone();
            let engine = self.engine_root.clone();
            let target = self.export_target;
            let replace = self.confirm_export_replace;
            self.confirm_export_replace = false;
            let (sender, receiver) = mpsc::channel();
            let (progress_sender, progress_receiver) = mpsc::channel();
            match std::thread::Builder::new()
                .name("project-export".to_owned())
                .spawn(move || {
                    let result = project_export::ExportTarget::destination(&project, target)
                        .and_then(|destination| {
                            project_export::export_with_progress(
                                &engine,
                                &project,
                                &destination,
                                target,
                                replace,
                                &mut |line| {
                                    let _ = progress_sender.send(line.to_owned());
                                },
                            )
                        })
                        .map_err(|error| format!("{error:#}"));
                    let _ = sender.send(result);
                }) {
                Ok(_) => {
                    self.export_receiver = Some(receiver);
                    self.export_progress = Some(progress_receiver);
                    self.export_open.set(false);
                    self.set_status("Exporting project...");
                }
                Err(error) => self.set_status(format!("Could not start export: {error}")),
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn poll_export(&mut self) {
        if let Some(progress) = &self.export_progress {
            for line in progress.try_iter() {
                self.push_console_line(&line);
            }
        }
        match self.export_receiver.as_ref().map(Receiver::try_recv) {
            Some(Ok(result)) => {
                self.export_receiver = None;
                let streamed = self.export_progress.take().is_some();
                match result {
                    Ok(output) => {
                        let (summary, details) = output.split_once('\n').unwrap_or((&output, ""));
                        if !streamed && !details.trim().is_empty() {
                            self.push_console_line(details);
                        }
                        self.set_status(summary);
                    }
                    Err(error) => {
                        if !streamed {
                            self.push_console_line(&error);
                        }
                        self.set_status(format!(
                            "Export failed: {}",
                            error.lines().next().unwrap_or("Unknown error")
                        ));
                    }
                }
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.export_receiver = None;
                self.export_progress = None;
                self.set_status("Export stopped unexpectedly.");
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    fn poll_build(&mut self, scene: &Scene) {
        if let Some(progress) = &self.build_progress {
            for line in progress.try_iter() {
                self.push_console_line(&line);
            }
        }
        let result = self.build_receiver.as_ref().map(Receiver::try_recv);
        match result {
            Some(Ok(result)) => {
                self.build_receiver = None;
                let streamed = self.build_progress.take().is_some();
                let play = std::mem::take(&mut self.play_after_build);
                let pending_scene = self.pending_scene_open.take();
                match result {
                    Ok((output, engine_changed)) => {
                        if !streamed && !output.trim().is_empty() {
                            self.push_console_line(&output);
                        }
                        if engine_changed {
                            self.pending_previous_scene = None;
                            self.play_after_scene_open = false;
                            self.set_status("Build succeeded, but the engine library changed. Restart the editor before running the new build.");
                            return;
                        }
                        match self.load_project_scripts() {
                            Ok(count) => {
                                self.finish_loaded_build(scene, pending_scene, play, count)
                            }
                            Err(error) => {
                                self.pending_previous_scene = None;
                                self.play_after_scene_open = false;
                                self.set_status(format!(
                                    "Build succeeded, but scripts could not be loaded: {error}"
                                ));
                            }
                        }
                    }
                    Err(error) => {
                        self.pending_previous_scene = None;
                        self.play_after_scene_open = false;
                        if !streamed {
                            self.push_console_line(&error);
                        }
                        self.set_status(error.lines().next().unwrap_or("Build failed."));
                    }
                }
            }
            Some(Err(TryRecvError::Disconnected)) => {
                self.build_receiver = None;
                self.build_progress = None;
                self.play_after_build = false;
                self.play_after_scene_open = false;
                self.pending_scene_open = None;
                self.pending_previous_scene = None;
                self.set_status("Project build stopped unexpectedly.");
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
    }

    fn finish_loaded_build(
        &mut self,
        scene: &Scene,
        pending_scene: Option<SceneOpenTarget>,
        play: bool,
        count: usize,
    ) {
        if let Some(target) = pending_scene {
            self.set_status(format!(
                "Build succeeded; loaded {count} script component(s). Opening scene..."
            ));
            self.queue_scene_open(target);
            if self.scene_change_in_flight.is_none() {
                self.play_after_scene_open = false;
            }
        } else {
            match script_runtime::validate_scene_scripts(scene) {
                Ok(()) => {
                    self.set_status(format!(
                        "Build succeeded; loaded {count} script component(s)."
                    ));
                    if play {
                        self.start_simulation(scene);
                    }
                }
                Err(error) => self.set_status(format!("Build succeeded, but {error}")),
            }
        }
    }

    fn disable_editor_viewport(&self) {
        if let Some(viewport) = &self.editor_viewport {
            viewport.remove_component::<Viewport>();
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn load_project_scripts(&self) -> Result<usize, String> {
        let engine_root = &self.engine_root;
        let _lock =
            project_build::try_lock_builds(engine_root).map_err(|error| format!("{error:#}"))?;
        let fingerprint = self
            .engine_library_fingerprint
            .ok_or_else(|| "The running engine library could not be inspected.".to_owned())?;
        if project_build::fingerprint(&project_build::engine_library(engine_root))
            .map_err(|error| format!("{error:#}"))?
            != fingerprint
        {
            return Err("The engine library changed; restart the editor.".to_owned());
        }
        let path = project_build::cached_scripts(&self.project_root, fingerprint, engine_root)
            .map_err(|error| format!("{error:#}"))?;
        script_runtime::load_library(engine_root, &path)
    }

    #[cfg(target_arch = "wasm32")]
    fn load_project_scripts(&self) -> Result<usize, String> {
        Err("Runtime Rust script loading is unavailable in the browser.".to_owned())
    }

    fn enable_editor_viewport(&self) {
        if let Some(viewport) = &self.editor_viewport
            && viewport.component_status::<Viewport>().is_none()
        {
            viewport.add_component(Viewport::for_target(viewport));
        }
    }

    fn game_viewports(&self, scene: &Scene) -> Vec<Object> {
        let Some(editor_viewport) = &self.editor_viewport else {
            return Vec::new();
        };
        scene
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
                        .is_some_and(|target| {
                            target.get_component::<EguiWidget>().is_some_and(|widget| {
                                matches!(widget.kind(), EguiWidgetKind::Viewport { .. })
                            })
                        })
                    && !object.is_same_object(editor_viewport)
            })
            .collect()
    }

    fn enable_game_viewport_scene_scope(&mut self, scene: &Scene) {
        let viewports = self.game_viewports(scene);
        if viewports.iter().any(|object| {
            object
                .component_status::<ViewportScene>()
                .is_some_and(|status| status.is_active())
        }) {
            return;
        }
        if let [viewport] = viewports.as_slice() {
            viewport.add_component(ViewportScene);
            self.game_viewport_scene_scope = Some(viewport.clone_handle());
        }
    }

    fn disable_game_viewport_scene_scope(&mut self) {
        if let Some(viewport) = self.game_viewport_scene_scope.take() {
            viewport.remove_component::<ViewportScene>();
        }
    }

    fn update_editor_camera(
        &mut self,
        cursor_delta: Vector2<f32>,
        scroll_delta: f32,
        movement_keys: [bool; 6],
        shift: bool,
    ) {
        if self.simulation_state.get() != SimulationState::Stopped {
            return;
        }
        let Some(camera) = self.editor_camera.clone() else {
            return;
        };

        self.editor_camera_yaw -= cursor_delta.x * 0.003;
        self.editor_camera_pitch =
            (self.editor_camera_pitch - cursor_delta.y * 0.003).clamp(-1.5533, 1.5533);

        self.adjust_editor_camera_speed(scroll_delta);

        let rotation = Quaternion::from_angle_y(Rad(self.editor_camera_yaw))
            * Quaternion::from_angle_x(Rad(self.editor_camera_pitch));
        let mut movement = Vector3::new(0.0, 0.0, 0.0);
        let forward = rotation.rotate_vector(-Vector3::unit_z());
        let right = rotation.rotate_vector(Vector3::unit_x());
        if movement_keys[0] {
            movement += forward;
        }
        if movement_keys[1] {
            movement -= forward;
        }
        if movement_keys[2] {
            movement += right;
        }
        if movement_keys[3] {
            movement -= right;
        }
        if movement_keys[4] {
            movement.y += 1.0;
        }
        if movement_keys[5] {
            movement.y -= 1.0;
        }

        let speed_multiplier = if shift { 3.0 } else { 1.0 };
        let movement = if movement.magnitude2() > 0.0 {
            movement.normalize()
                * self.editor_camera_speed
                * speed_multiplier
                * self.frame_delta.as_secs_f32().min(0.1)
        } else {
            Vector3::new(0.0, 0.0, 0.0)
        };
        if let Some(mut transform) = camera.get_component_mut::<Transform3D>() {
            transform.override_rotation(rotation);
            transform.translate_position(movement);
        }
    }

    fn adjust_editor_camera_speed(&mut self, scroll_delta: f32) {
        if self.simulation_state.get() == SimulationState::Stopped
            && self.editor_camera.is_some()
            && scroll_delta.is_finite()
        {
            let scroll = scroll_delta.clamp(-500.0, 500.0);
            self.editor_camera_speed =
                (self.editor_camera_speed * (scroll * 0.01).exp()).clamp(0.5, 1000.0);
        }
    }

    fn draw_game_settings(&mut self, ui: &mut egui::Ui) {
        let mut open = self.game_settings_open.get();
        if !open {
            return;
        }
        let Some(draft) = &mut self.draft_game_settings else {
            return;
        };
        let mut apply = false;
        let mut revert = false;
        egui::Window::new("Game Settings")
            .open(&mut open)
            .default_width(420.0)
            .show(ui, |ui| {
                let max_height = (ui.ctx().content_rect().height() - 150.0).max(80.0);
                egui::ScrollArea::vertical()
                    .max_height(max_height)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Project name");
                            ui.text_edit_singleline(&mut draft.name);
                        });
                        ui.separator();
                        ui.heading("Startup");
                        let mut scene_kind = match &draft.startup_scene {
                            StartupScene::GameDefault | StartupScene::None => 0,
                            StartupScene::File(_) => 1,
                        };
                        let previous_scene_kind = scene_kind;
                        egui::ComboBox::from_id_salt("startup scene kind")
                            .selected_text(["No scene", "Scene file"][scene_kind])
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut scene_kind, 0, "No scene");
                                ui.selectable_value(&mut scene_kind, 1, "Scene file");
                            });
                        if scene_kind != previous_scene_kind {
                            draft.startup_scene = match scene_kind {
                                0 => StartupScene::None,
                                _ => StartupScene::File(self.scene_file_path.clone()),
                            };
                        }
                        if let StartupScene::File(path) = &mut draft.startup_scene {
                            ui.horizontal(|ui| {
                                ui.label("Scene path");
                                ui.text_edit_singleline(path);
                            });
                        }
                        ui.weak("Startup scene and window settings apply on the next launch.");
                        ui.horizontal(|ui| {
                            ui.label("Window size");
                            ui.add(
                                egui::DragValue::new(&mut draft.window.width)
                                    .range(1..=u32::MAX)
                                    .prefix("W "),
                            );
                            ui.add(
                                egui::DragValue::new(&mut draft.window.height)
                                    .range(1..=u32::MAX)
                                    .prefix("H "),
                            );
                        });
                        egui::ComboBox::from_id_salt("game window mode")
                            .selected_text(format!("{:?}", draft.window.mode))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut draft.window.mode,
                                    WindowMode::Windowed,
                                    "Windowed",
                                );
                                ui.selectable_value(
                                    &mut draft.window.mode,
                                    WindowMode::Fullscreen,
                                    "Fullscreen",
                                );
                            });
                        ui.separator();
                        ui.heading("Rendering");
                        egui::ComboBox::from_id_salt("game anti-aliasing")
                            .selected_text(format!("{:?}", draft.anti_aliasing))
                            .show_ui(ui, |ui| {
                                for mode in [
                                    AntiAliasing::None,
                                    AntiAliasing::Msaa2x,
                                    AntiAliasing::Msaa4x,
                                    AntiAliasing::Msaa8x,
                                    AntiAliasing::Msaa16x,
                                    AntiAliasing::Fxaa,
                                    AntiAliasing::Taa,
                                ] {
                                    ui.selectable_value(
                                        &mut draft.anti_aliasing,
                                        mode,
                                        format!("{mode:?}"),
                                    );
                                }
                            });
                        ui.weak("TAA supports one active viewport.");
                        ui.horizontal(|ui| {
                            ui.label("Chunk render distance");
                            ui.add(egui::DragValue::new(&mut draft.chunk_render_distance));
                        });
                        ui.separator();
                        ui.heading("World and physics");
                        ui.label("Chunk size in world units; set to 0 to disable chunking.");
                        ui.horizontal(|ui| {
                            ui.label("2D");
                            ui.add(
                                egui::DragValue::new(&mut draft.chunk_size_2d)
                                    .speed(0.1)
                                    .range(0.0..=f32::MAX),
                            );
                            ui.label("3D");
                            ui.add(
                                egui::DragValue::new(&mut draft.chunk_size_3d)
                                    .speed(0.1)
                                    .range(0.0..=f32::MAX),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label("Fixed update Hz");
                            ui.add(
                                egui::DragValue::new(&mut draft.fixed_update_hz)
                                    .range(1..=u32::MAX),
                            );
                        });
                        ui.checkbox(
                            &mut draft.physics_interpolation_3d,
                            "3D physics interpolation",
                        );
                        ui.weak("Smooths fixed-update 3D transforms between physics steps.");
                        for (label, gravity) in [
                            ("2D gravity", draft.gravity_2d.as_mut_slice()),
                            ("3D gravity", draft.gravity_3d.as_mut_slice()),
                        ] {
                            ui.horizontal(|ui| {
                                ui.label(label);
                                for (axis, value) in ["X ", "Y ", "Z "].iter().zip(gravity) {
                                    ui.add(egui::DragValue::new(value).speed(0.1).prefix(*axis));
                                }
                            });
                        }
                        if let Err(error) = draft.validate() {
                            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    apply = ui.button("Apply and Save").clicked();
                    revert = ui.button("Revert").clicked();
                });
            });
        self.game_settings_open.set(open);

        if revert {
            self.draft_game_settings = self.game_settings.clone();
        }
        if apply {
            let settings = self.draft_game_settings.as_ref().unwrap();
            if let Err(error) = settings.validate() {
                self.set_status(format!("Cannot apply game settings: {error}"));
            } else {
                self.pending_commands
                    .borrow_mut()
                    .push(EditorCommand::SetProjectSettings(settings.clone()));
            }
        }
    }

    fn draw_scene_file_dialog(&mut self, ui: &mut egui::Ui) {
        let Some(action) = self.scene_file_action.get() else {
            self.confirm_scene_overwrite = false;
            return;
        };
        let mut open = true;
        let mut submit = false;
        let title = match action {
            SceneFileAction::Save => "Save Scene",
            SceneFileAction::Load => "Load Scene",
            SceneFileAction::SaveObject => "Save Object as Scene",
        };
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .show(ui, |ui| {
                ui.label("Scene file path (relative to the working directory or absolute):");
                if ui.text_edit_singleline(&mut self.scene_file_path).changed() {
                    self.confirm_scene_overwrite = false;
                }
                let path = self.scene_file_path.trim();
                let valid_object_path = action != SceneFileAction::SaveObject
                    || std::path::Path::new(path)
                        .extension()
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("fscn"));
                if path.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, "Enter a scene file path.");
                } else if !valid_object_path {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        "Object scenes must use the .fscn extension.",
                    );
                } else if action != SceneFileAction::Load && std::path::Path::new(path).exists() {
                    ui.checkbox(&mut self.confirm_scene_overwrite, "Overwrite existing file");
                }
                let can_submit = !path.is_empty()
                    && valid_object_path
                    && self.simulation_state.get() == SimulationState::Stopped
                    && (action == SceneFileAction::Load
                        || !std::path::Path::new(path).exists()
                        || self.confirm_scene_overwrite);
                if self.simulation_state.get() != SimulationState::Stopped {
                    ui.weak("Stop the simulation before saving or loading a scene.");
                }
                submit = ui
                    .add_enabled(can_submit, egui::Button::new(title))
                    .clicked();
            });
        if submit {
            let path = PathBuf::from(self.scene_file_path.trim());
            let command = match action {
                SceneFileAction::Save => {
                    if matches!(self.leave_save_state, Some(LeaveSaveState::ChoosingPath)) {
                        self.queue_leave_scene_save(path);
                        None
                    } else {
                        self.scene_save_in_flight = Some(path.clone());
                        Some(EditorCommand::SaveSceneExcludingRoots {
                            path,
                            excluded_roots: self.editor_roots.clone(),
                        })
                    }
                }
                SceneFileAction::Load => {
                    self.dialog_scene_open = Some(path);
                    None
                }
                SceneFileAction::SaveObject => {
                    let Some(object) = self.scene_save_object.take() else {
                        self.set_status("The object to save is no longer available.");
                        return;
                    };
                    Some(EditorCommand::SaveObjectScene { path, object })
                }
            };
            if let Some(command) = command {
                self.pending_commands.borrow_mut().push(command);
            }
            open = false;
        }
        if !open {
            self.scene_file_action.set(None);
            self.scene_save_object = None;
            self.confirm_scene_overwrite = false;
            if matches!(self.leave_save_state, Some(LeaveSaveState::ChoosingPath)) {
                self.leave_save_state = None;
            }
        }
    }

    fn draw_leave_dialog(&mut self, ui: &mut egui::Ui, scene: &Scene) {
        if let Some(action) = self.requested_project_action.take() {
            self.begin_leave(LeaveAction::Project(action));
        }
        if self.leave_action.is_none() {
            return;
        }
        if self.leave_save_state.is_some() {
            return;
        }
        let scene_dirty = self.scene_has_unsaved_changes(scene);
        let settings_dirty = matches!(self.leave_action, Some(LeaveAction::Project(_)))
            && self.draft_game_settings != self.game_settings;
        let mut busy = self.build_receiver.is_some();
        #[cfg(not(target_arch = "wasm32"))]
        {
            busy |= self.export_receiver.is_some();
        }
        if !scene_dirty && !settings_dirty {
            if busy {
                self.set_status("Wait for the current build or export to finish.");
                self.leave_action = None;
            } else if self.simulation_state.get() != SimulationState::Stopped
                && matches!(
                    self.leave_action,
                    Some(LeaveAction::Open(_) | LeaveAction::OpenAndPlay(_))
                )
            {
                self.set_status("Stop the simulation before opening a scene.");
                self.leave_action = None;
            } else {
                self.leave_ready = true;
            }
            return;
        }
        let action = self.leave_action.as_ref().unwrap();
        let mut open = true;
        let mut save = false;
        let mut discard = false;
        let mut cancel = false;
        egui::Window::new(match action {
            LeaveAction::Project(ProjectAction::Close) => "Close Project",
            LeaveAction::Project(ProjectAction::Quit) => "Quit",
            LeaveAction::Open(_) | LeaveAction::OpenAndPlay(_) => "Change Scene",
        })
        .open(&mut open)
        .collapsible(false)
        .show(ui.ctx(), |ui| {
            ui.label("Save changes before continuing?");
            if matches!(action, LeaveAction::Project(_)) {
                ui.weak("Save also applies pending Game Settings changes.");
            }
            if busy {
                ui.weak("Wait for the current build or export to finish.");
            }
            if self.simulation_state.get() != SimulationState::Stopped {
                ui.weak("Stop the simulation (F8) before saving or quitting.");
                busy = true;
            }
            ui.horizontal(|ui| {
                save = ui
                    .add_enabled(!busy, egui::Button::new("Save and continue"))
                    .clicked();
                discard = ui
                    .add_enabled(!busy, egui::Button::new("Discard and continue"))
                    .clicked();
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
        if !open || cancel {
            self.leave_action = None;
            self.leave_saved_path = None;
        } else if discard {
            self.leave_ready = true;
        } else if save {
            if !scene_dirty && settings_dirty {
                if let Some(settings) = self.draft_game_settings.clone() {
                    self.leave_save_state = Some(LeaveSaveState::SavingSettings);
                    self.pending_commands
                        .borrow_mut()
                        .push(EditorCommand::SetProjectSettings(settings));
                }
                return;
            }
            let saved_path = self.saved_scene_path.as_deref().or_else(|| {
                scene
                    .source_is_local()
                    .then(|| scene.source_path())
                    .flatten()
            });
            if let Some(path) = saved_path {
                self.queue_leave_scene_save(path.to_owned());
            } else {
                self.scene_file_path = scene
                    .source_path()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "res/scene.fscn".to_owned());
                self.confirm_scene_overwrite = false;
                self.leave_save_state = Some(LeaveSaveState::ChoosingPath);
                self.scene_file_action.set(Some(SceneFileAction::Save));
            }
        }
    }
}

impl Game for EngineEditor {
    const WINDOW_TITLE: &'static str = "Fractal Editor";
    const DEFAULT_WINDOW_SETTINGS: WindowSettings = WindowSettings::windowed(1920, 1080);
    const ANTI_ALIASING: fractal_engine_runtime::core::render::AntiAliasing =
        fractal_engine_runtime::core::render::AntiAliasing::Fxaa;

    fn should_quit(&self) -> bool {
        self.quit
    }

    fn request_close(&mut self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.simulation_state.get() == SimulationState::Running {
                self.simulation_state.set(SimulationState::Paused);
            }
            self.begin_leave(LeaveAction::Project(ProjectAction::Quit));
            false
        }
        #[cfg(target_arch = "wasm32")]
        {
            true
        }
    }

    fn startup_scene_load_failed(&mut self, error: anyhow::Error) -> Result<()> {
        let message = format!("Could not load the startup scene: {error:#}");
        self.set_status(message.clone());
        self.startup_scene_error = Some(message);
        Ok(())
    }

    fn simulation_state(&self) -> SimulationState {
        self.simulation_state.get()
    }

    fn initialize(
        &mut self,
        scene: &mut Scene,
        _window_size: winit::dpi::PhysicalSize<u32>,
        _physics_2d: &PhysicsWorld2D,
        _physics_3d: &PhysicsWorld3D,
    ) -> Result<()> {
        let initial_selection = scene.objects().find(|root| {
            root.name() != EDITOR_UI_ROOT_NAME && root.name() != EDITOR_VIEWPORT_ROOT_NAME
        });
        let mut viewport = scene.create_object(EDITOR_VIEWPORT_ROOT_NAME);
        viewport.add_component(Viewport::for_target(&viewport));
        viewport.add_component(ViewportScene);
        viewport.add_component(EditorGizmoViewport);
        viewport.add_component(EguiWidget::viewport());
        viewport.add_component(WorldEnvironment::new());
        let editor_camera = viewport.create_object("Editor Camera");
        let mut camera_transform = Transform3D::new();
        camera_transform.override_position(Vector3::new(0.0, 0.0, 3.0));
        editor_camera.add_component(camera_transform);
        editor_camera.add_component(Camera::new_3d(16.0 / 9.0));

        self.editor_viewport = Some(viewport.clone_handle());
        self.editor_camera = Some(editor_camera.clone_handle());
        self.editor_camera_speed = 6.0;
        self.editor_roots.push(viewport.clone_handle());
        self.create_editor_ui(scene);
        #[cfg(not(target_arch = "wasm32"))]
        self.initialize_editor_options();
        *self.selected_object.borrow_mut() = initial_selection;
        self.capture_scene_baseline(scene, scene.source_path().is_some());
        self.observe_undo(scene, false);
        Ok(())
    }

    fn scene_changed(&mut self, scene: &Scene) {
        let refresh_undo = std::mem::take(&mut self.undo_resume_after_play)
            | std::mem::take(&mut self.undo_refresh_after_settings);
        if self.history_restored {
            self.history_restored = false;
            if let Some(restore) = self.undo_in_flight.take() {
                match restore.direction {
                    HistoryDirection::Undo => {
                        self.undo_history.entries.pop_back();
                        self.undo_history.redo_entries.push_back(restore.previous);
                    }
                    HistoryDirection::Redo => {
                        self.undo_history.redo_entries.pop_back();
                        self.undo_history.entries.push_back(restore.previous);
                    }
                }
                self.undo_history.set_limit(self.undo_history.limit);
                *self.selected_object.borrow_mut() =
                    restore.target.selection.as_ref().and_then(|reference| {
                        self.editor_roots
                            .first()
                            .and_then(|root| reference.resolve(root))
                    });
            }
            if let Some(snapshot) = self.capture_undo_snapshot(scene) {
                self.undo_history.current = Some(snapshot);
                self.undo_history.grouping = false;
            }
        } else if std::mem::take(&mut self.undo_reset_after_load) {
            if let Some(snapshot) = self.capture_undo_snapshot(scene) {
                self.undo_history.reset(snapshot);
            }
        } else if refresh_undo {
            if let Some(snapshot) = self.capture_undo_snapshot(scene) {
                self.undo_history.current = Some(snapshot);
                self.undo_history.grouping = false;
            }
        } else {
            self.observe_undo(scene, self.undo_interacting);
        }
        if std::mem::take(&mut self.refresh_scene_baseline) {
            self.capture_scene_baseline(
                scene,
                self.saved_scene_path.is_some() || scene.source_path().is_some(),
            );
        }
    }

    fn editor_scene_saved(&mut self, scene: &Scene, _path: &std::path::Path) {
        self.capture_scene_baseline(scene, true);
    }

    fn take_editor_commands(&mut self) -> Vec<EditorCommand> {
        std::mem::take(&mut *self.pending_commands.borrow_mut())
    }

    fn project_settings_changed(&mut self, settings: &ProjectSettings) {
        self.game_settings = Some(settings.clone());
        self.draft_game_settings = Some(settings.clone());
        if let Some(error) = self.startup_scene_error.take() {
            self.set_status(error);
            if let StartupScene::File(path) = &settings.startup_scene {
                self.request_scene_open(SceneOpenTarget::File {
                    path: path.into(),
                    back: true,
                });
            }
        }
    }

    fn editor_object_created(&mut self, object: &Object) {
        *self.selected_object.borrow_mut() = Some(object.clone_handle());
    }

    fn editor_command_result(&mut self, message: &str, result: Result<(), String>) {
        if self
            .scene_save_in_flight
            .as_ref()
            .is_some_and(|path| message == format!("Saved scene '{}'", path.display()))
        {
            let path = self.scene_save_in_flight.take().unwrap();
            if result.is_ok() {
                self.saved_scene_path = Some(path);
            }
        }
        let is_leave_save_result = match &self.leave_save_state {
            Some(LeaveSaveState::SavingScene {
                expected_message, ..
            }) => expected_message == message,
            Some(LeaveSaveState::SavingSettings) => message == "Game settings updated",
            _ => false,
        };
        if is_leave_save_result {
            let step = self.leave_save_state.take().unwrap();
            if result.is_ok() {
                match step {
                    LeaveSaveState::SavingScene { path, .. } => {
                        self.leave_saved_path = Some(path);
                        if matches!(self.leave_action, Some(LeaveAction::Project(_)))
                            && self.draft_game_settings != self.game_settings
                            && let Some(settings) = self.draft_game_settings.clone()
                        {
                            self.leave_save_state = Some(LeaveSaveState::SavingSettings);
                            self.pending_commands
                                .borrow_mut()
                                .push(EditorCommand::SetProjectSettings(settings));
                        } else {
                            self.leave_ready = true;
                        }
                    }
                    LeaveSaveState::SavingSettings => self.leave_ready = true,
                    LeaveSaveState::ChoosingPath => unreachable!(),
                }
            }
        }
        if self
            .scene_change_in_flight
            .as_ref()
            .is_some_and(|change| change.expected_message == message)
        {
            let change = self.scene_change_in_flight.take().unwrap();
            if result.is_ok() {
                self.undo_reset_after_load = true;
                self.refresh_scene_baseline = true;
                self.saved_scene_path = None;
                self.scene_file_path = change
                    .source_path
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "res/scene.fscn".to_owned());
                if change.pop_history {
                    self.scene_history.pop();
                }
                if let Some(previous) = change.previous {
                    self.scene_history.push(previous);
                }
                *self.selected_object.borrow_mut() = None;
            } else {
                self.play_after_scene_open = false;
            }
        }
        if message == "Scene restored" && result.is_ok() {
            self.undo_resume_after_play = true;
            self.play_snapshot = None;
            if std::mem::take(&mut self.restore_clean_baseline_after_play) {
                self.refresh_scene_baseline = true;
            }
            *self.selected_object.borrow_mut() = self.scene_tree_root.clone();
        }
        if matches!(message, "Scene edit undone" | "Scene edit redone") {
            if result.is_ok() {
                self.history_restored = true;
            } else {
                self.undo_in_flight = None;
            }
        }
        if message == "Game settings updated" && result.is_ok() {
            self.undo_refresh_after_settings = true;
        }
        let status = match result {
            Ok(()) => message.to_owned(),
            Err(error) => format!("{message}: {error}"),
        };
        self.push_console_line(&status);
        *self.status.borrow_mut() = status;
    }

    fn update(
        &mut self,
        _scene: &Scene,
        input: &Input,
        delta: Duration,
        diagnostics: &fractal_engine_runtime::FrameDiagnostics,
    ) {
        let current_render = EditorRenderOptions {
            wireframe: diagnostics.wireframe_enabled,
            colliders: diagnostics.collider_view_enabled,
            overlay: diagnostics.wireframe_overlay_enabled,
            gizmos: diagnostics.gizmos_enabled,
        };
        if std::mem::take(&mut self.restore_render_options) {
            for enabled in [false, true] {
                for (mode, current, desired) in [
                    (
                        RenderMode::Wireframe,
                        current_render.wireframe,
                        self.render_options.wireframe,
                    ),
                    (
                        RenderMode::ColliderView,
                        current_render.colliders,
                        self.render_options.colliders,
                    ),
                    (
                        RenderMode::WireframeOverlay,
                        current_render.overlay,
                        self.render_options.overlay,
                    ),
                    (
                        RenderMode::Gizmos,
                        current_render.gizmos,
                        self.render_options.gizmos,
                    ),
                ] {
                    if current != desired && desired == enabled {
                        self.pending_commands
                            .borrow_mut()
                            .push(EditorCommand::ToggleRenderMode(mode));
                    }
                }
            }
        } else {
            self.render_options = current_render;
        }
        self.update_playback_shortcut(
            input.was_key_just_pressed(winit::keyboard::KeyCode::F5),
            input.was_key_just_pressed(winit::keyboard::KeyCode::F8),
        );
        self.frame_delta = delta;
        if let Some(performance) = self.frame_performance.record(delta, diagnostics.fps)
            && let Some(console_widget) = &self.console_widget
            && let Some(mut widget) = console_widget.get_component_mut::<EguiWidget>()
        {
            widget.set_console_performance(performance);
        }
        for (button, mode) in &self.render_mode_buttons {
            let selected = match mode {
                RenderMode::Wireframe => diagnostics.wireframe_enabled,
                RenderMode::ColliderView => diagnostics.collider_view_enabled,
                RenderMode::WireframeOverlay => diagnostics.wireframe_overlay_enabled,
                RenderMode::Gizmos => diagnostics.gizmos_enabled,
            };
            if let Some(mut widget) = button.get_component_mut::<EguiWidget>() {
                widget.set_toggle_button_selected(selected);
            }
        }
    }

    fn egui_ui(&mut self, ui: &mut egui::Ui, scene: &Scene) {
        #[cfg(not(target_arch = "wasm32"))]
        self.initialize_panel_layout(ui.ctx());
        let asset_dialog_open = self
            .file_explorer_widget
            .as_ref()
            .and_then(|browser| browser.get_component::<EguiWidget>())
            .is_some_and(|widget| widget.asset_delete_dialog_open());
        let shortcuts_enabled = self.leave_action.is_none()
            && self.scene_file_action.get().is_none()
            && !self.game_settings_open.get()
            && !self.editor_settings_open.get()
            && self.pending_scene_open.is_none()
            && self.scene_change_in_flight.is_none()
            && self.undo_in_flight.is_none()
            && !asset_dialog_open;
        let (save_shortcut, rename_shortcut, delete_shortcut, undo_shortcut, redo_shortcut) = ui
            .input(|input| {
                (
                    input.modifiers.ctrl
                        && !input.modifiers.alt
                        && !input.modifiers.shift
                        && input.key_pressed(egui::Key::S),
                    !input.modifiers.any() && input.key_pressed(egui::Key::F2),
                    !input.modifiers.ctrl
                        && !input.modifiers.alt
                        && !input.modifiers.command
                        && input.key_pressed(egui::Key::Delete),
                    (input.modifiers.command || input.modifiers.ctrl)
                        && !input.modifiers.alt
                        && !input.modifiers.shift
                        && input.key_pressed(egui::Key::Z),
                    (input.modifiers.command || input.modifiers.ctrl)
                        && !input.modifiers.alt
                        && input.modifiers.shift
                        && input.key_pressed(egui::Key::Z),
                )
            });
        if shortcuts_enabled && save_shortcut {
            self.requested_save.set(true);
        }
        let editing_shortcuts = shortcuts_enabled
            && self.simulation_state.get() == SimulationState::Stopped
            && !ui.ctx().text_edit_focused();
        if editing_shortcuts && undo_shortcut {
            self.requested_undo.set(true);
        }
        if editing_shortcuts && redo_shortcut {
            self.requested_redo.set(true);
        }
        let asset_browser_focused = self
            .file_explorer_widget
            .as_ref()
            .and_then(|browser| browser.get_component::<EguiWidget>())
            .is_some_and(|widget| widget.asset_browser_has_focus());
        if editing_shortcuts
            && rename_shortcut
            && !asset_browser_focused
            && self.selected_object.borrow().is_some()
            && let Some(inspector) = &self.inspector_widget
            && let Some(mut widget) = inspector.get_component_mut::<EguiWidget>()
        {
            widget.request_rename_focus();
        }
        self.viewport_rect = None;
        if let Some(inspector) = &self.inspector_widget
            && let Some(mut widget) = inspector.get_component_mut::<EguiWidget>()
        {
            widget.set_component_options(component_option_names());
        }
        let mut scene_title = self
            .saved_scene_path
            .as_deref()
            .or_else(|| scene.source_path())
            .and_then(|path| path.file_stem())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled Scene".to_owned());
        if self.scene_has_unsaved_changes(scene) {
            scene_title.push_str(" *");
        }
        let can_go_back = self.scene_back_target(scene).is_some();
        if let Some(tree) = &self.scene_tree_widget
            && let Some(mut widget) = tree.get_component_mut::<EguiWidget>()
        {
            widget.set_scene_tree_header(scene_title, can_go_back);
        }
        if self
            .selected_object
            .borrow()
            .as_ref()
            .is_some_and(|selected| {
                !scene
                    .descendants()
                    .any(|object| object.is_same_object(selected))
            })
        {
            self.selected_object.borrow_mut().take();
        }

        if let Some(status_widget) = &self.status_widget
            && let Some(mut widget) = status_widget.get_component_mut::<EguiWidget>()
        {
            let status = self.status.borrow();
            widget.set_label_text(if status.is_empty() {
                "Ready"
            } else {
                status.as_str()
            });
        }

        let mut selected = self.selected_object.borrow().clone();
        if let Some(editor_ui) = &self.editor_ui_root {
            self.viewport_rect = ui
                .add_enabled_ui(
                    self.leave_save_state.is_none()
                        && self.pending_scene_open.is_none()
                        && self.scene_change_in_flight.is_none()
                        && self.undo_in_flight.is_none(),
                    |ui| {
                        scene.egui_ui_in_editor(
                            ui,
                            &mut selected,
                            self.scene_tree_root.as_ref(),
                            editor_ui,
                            self.editor_viewport.as_ref(),
                        )
                    },
                )
                .inner;
        }
        if self.simulation_state.get() == SimulationState::Stopped
            && shortcuts_enabled
            && let (Some(rect), Some(camera)) = (self.viewport_rect, self.editor_camera.as_ref())
        {
            self.transform_gizmos
                .show(ui.ctx(), rect, selected.as_ref(), camera);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.save_panel_layout(ui.ctx());
        #[cfg(not(target_arch = "wasm32"))]
        self.save_editor_options(ui.ctx());
        self.draw_game_settings(ui);
        self.draw_editor_settings(ui);
        self.draw_scene_file_dialog(ui);
        if let Some(path) = self.dialog_scene_open.take() {
            self.begin_leave(LeaveAction::Open(SceneOpenTarget::File {
                path,
                back: false,
            }));
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.draw_export_dialog(ui);
        if (self.leave_action.is_some() || self.requested_project_action.get().is_some())
            && let Some(inspector) = &self.inspector_widget
            && let Some(mut widget) = inspector.get_component_mut::<EguiWidget>()
        {
            widget.commit_pending_rename();
        }
        if self.leave_action.is_some() || self.requested_project_action.get().is_some() {
            self.process_inspector_requests(scene);
        }
        self.draw_leave_dialog(ui, scene);
        self.finish_leave(scene);
        *self.selected_object.borrow_mut() = selected;
        if editing_shortcuts && delete_shortcut {
            let mut asset_focused = false;
            if let Some(browser) = &self.file_explorer_widget
                && let Some(mut widget) = browser.get_component_mut::<EguiWidget>()
                && widget.asset_browser_has_focus()
            {
                asset_focused = true;
                widget.request_asset_delete(ui.input(|input| input.modifiers.shift));
            }
            if !asset_focused
                && !ui.input(|input| input.modifiers.shift)
                && let Some(object) = self.selected_object.borrow().as_ref()
                && scene
                    .descendants()
                    .any(|candidate| candidate.is_same_object(object))
                && !self
                    .editor_roots
                    .iter()
                    .any(|root| root.is_same_object(object))
            {
                self.pending_commands
                    .borrow_mut()
                    .push(EditorCommand::DestroyObject(object.clone_handle()));
            }
        }
        self.process_scene_tree_requests(scene);
        self.process_file_explorer_request(scene);
        self.process_component_request();
        let save_requested = self.requested_save.take();
        if save_requested
            && let Some(inspector) = &self.inspector_widget
            && let Some(mut widget) = inspector.get_component_mut::<EguiWidget>()
        {
            widget.commit_pending_rename();
        }
        self.process_inspector_requests(scene);
        self.undo_interacting =
            ui.input(|input| input.pointer.primary_down()) || ui.ctx().text_edit_focused();
        self.observe_undo(scene, self.undo_interacting);
        if save_requested {
            self.save_current_scene(scene);
        }
        if self.requested_undo.take() {
            if shortcuts_enabled && !ui.ctx().text_edit_focused() {
                self.request_undo(scene);
            } else {
                self.set_status("Finish the current operation before undoing.");
            }
        }
        if self.requested_redo.take() {
            if shortcuts_enabled && !ui.ctx().text_edit_focused() {
                self.request_redo(scene);
            } else {
                self.set_status("Finish the current operation before redoing.");
            }
        }
        if self.requested_build.take() {
            self.start_build(false);
        }
        self.process_playback_action(scene);
        self.poll_build(scene);
        self.start_play_after_scene_open(scene);
        #[cfg(not(target_arch = "wasm32"))]
        self.poll_export();

        let viewport_rect = self.viewport_rect;
        let (
            secondary_down,
            secondary_pressed,
            hover_position,
            pointer_delta,
            scroll_delta,
            movement_keys,
            shift,
        ) = ui.input(|input| {
            (
                input.pointer.button_down(egui::PointerButton::Secondary),
                input.pointer.button_pressed(egui::PointerButton::Secondary),
                input.pointer.hover_pos(),
                input.pointer.delta(),
                if input.smooth_scroll_delta.y == 0.0 {
                    0.0
                } else {
                    input
                        .raw
                        .events
                        .iter()
                        .filter_map(|event| match event {
                            egui::Event::MouseWheel {
                                unit,
                                delta,
                                modifiers,
                                ..
                            } if !modifiers.ctrl && !modifiers.command => Some(
                                delta.y
                                    * match unit {
                                        egui::MouseWheelUnit::Point => 1.0,
                                        egui::MouseWheelUnit::Line => 40.0,
                                        egui::MouseWheelUnit::Page => {
                                            viewport_rect.map_or(0.0, |rect| rect.height())
                                        }
                                    },
                            ),
                            _ => None,
                        })
                        .sum()
                },
                [
                    input.key_down(egui::Key::W),
                    input.key_down(egui::Key::S),
                    input.key_down(egui::Key::D),
                    input.key_down(egui::Key::A),
                    input.key_down(egui::Key::E),
                    input.key_down(egui::Key::Q),
                ],
                input.modifiers.shift,
            )
        });
        let hovering_viewport =
            viewport_rect.is_some_and(|rect| hover_position.is_some_and(|pos| rect.contains(pos)));
        if !secondary_down {
            self.editor_camera_looking = false;
        } else if secondary_pressed && hovering_viewport {
            self.editor_camera_looking = true;
        }
        let viewport_scroll = if hovering_viewport { scroll_delta } else { 0.0 };
        if self.editor_camera_looking {
            self.update_editor_camera(
                Vector2::new(pointer_delta.x, pointer_delta.y),
                viewport_scroll,
                movement_keys,
                shift,
            );
        } else {
            self.adjust_editor_camera_speed(viewport_scroll);
        }
        if self.simulation_state.get() == SimulationState::Stopped
            && self.editor_camera.is_some()
            && let Some(rect) = viewport_rect
        {
            egui::Area::new(egui::Id::unique("editor_camera_speed"))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.right_top() + egui::vec2(-8.0, 8.0))
                .pivot(egui::Align2::RIGHT_TOP)
                .movable(false)
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    ui.set_clip_rect(rect);
                    editor_gizmos::TransformGizmos::overlay_frame(ui.style()).show(ui, |ui| {
                        ui.label(format!("Camera speed: {:.2}", self.editor_camera_speed));
                    });
                });
        }
    }
}

fn main() -> Result<()> {
    #[cfg(not(target_arch = "wasm32"))]
    let engine_root = project_build::find_engine_root()?;
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--standalone-self-check"))
    {
        let path = script_runtime::built_library_path(&engine_root);
        let count = script_runtime::load_library(&engine_root, &path)
            .map_err(|error| anyhow::anyhow!("Cannot load test scripts: {error}"))?;
        anyhow::ensure!(count > 0, "Standalone test scripts were not registered");
        println!("Loaded {count} test script component(s).");
        return Ok(());
    }
    #[cfg(target_arch = "wasm32")]
    let engine_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    #[cfg(not(target_arch = "wasm32"))]
    let project_root = {
        let mut args = std::env::args_os().skip(1);
        match args.next() {
            None => {
                return fractal_engine_runtime::run_without_project_settings(
                    project_manager::ProjectManager::new(),
                );
            }
            Some(flag) if flag == "--project" => {
                let path = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--project requires a project folder"))?;
                if args.next().is_some() {
                    anyhow::bail!("Unexpected arguments after --project");
                }
                let path = project_manager::validate_project(std::path::Path::new(&path))?;
                std::env::set_current_dir(&path)?;
                path
            }
            Some(_) => anyhow::bail!("Usage: engine [--project <project-folder>]"),
        }
    };
    #[cfg(target_arch = "wasm32")]
    let project_root = engine_root.clone();
    let mut editor = EngineEditor::default();
    editor.project_root = project_root.clone();
    editor.engine_root = engine_root.clone();
    #[cfg(not(target_arch = "wasm32"))]
    {
        editor.config_dir = config_dir();
        let engine_library = project_build::engine_library(&engine_root);
        match project_build::fingerprint(&engine_library) {
            Ok(fingerprint) => editor.engine_library_fingerprint = Some(fingerprint),
            Err(error) => {
                eprintln!(
                    "Could not inspect running engine library '{}': {error}",
                    engine_library.display()
                );
                editor.set_status(
                    "Could not inspect the engine library; project builds are disabled.",
                );
            }
        }
        let cached_scripts = editor
            .engine_library_fingerprint
            .map(|fingerprint| {
                project_build::cached_scripts(&project_root, fingerprint, &engine_root)
            })
            .transpose()?;
        if let Some(cached_scripts) = cached_scripts
            && cached_scripts.is_file()
            && let Err(error) = editor.load_project_scripts()
        {
            eprintln!("Could not load compiled Rust scripts: {error}");
            editor.set_status(format!("Could not load compiled Rust scripts: {error}"));
        }
    }
    fractal_engine_runtime::run(editor)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use cgmath::Vector2;

    use super::{
        EngineEditor, FramePerformanceAccumulator, SceneFileAction, component_definitions,
        plan_component_requirements,
    };
    use fractal_engine_runtime::core::{
        components::{
            ui::EguiWidget,
            viewport::{Viewport, ViewportScene},
        },
        scene::{ComponentType, Scene},
        transform::Transform3D,
    };
    use fractal_engine_runtime::{EditorCommand, Game, ProjectSettings};

    fn undo_snapshot(value: usize) -> super::UndoSnapshot {
        super::UndoSnapshot {
            serialized: value.to_string(),
            selection: None,
        }
    }

    #[test]
    fn undo_history_is_bounded_and_can_be_increased_or_reduced() {
        let mut history = super::UndoHistory::default();
        history.observe(undo_snapshot(0), false);
        for value in 1..=70 {
            history.observe(undo_snapshot(value), false);
        }
        assert_eq!(history.entries.len(), 64);
        assert_eq!(history.entries.front().unwrap().serialized, "6");
        history.set_limit(100);
        for value in 71..=110 {
            history.observe(undo_snapshot(value), false);
        }
        assert_eq!(history.entries.len(), 100);
        history.set_limit(3);
        assert_eq!(history.entries.len(), 3);
        assert_eq!(history.entries.front().unwrap().serialized, "107");
    }

    #[test]
    fn older_editor_options_default_to_64_undo_steps() {
        let options: super::EditorOptions = ron::from_str("(camera_speed: 12.0)").unwrap();
        assert_eq!(options.undo_limit, 64);
        assert!(options.is_valid());
    }

    #[test]
    fn undo_history_groups_continuous_interactions() {
        let mut history = super::UndoHistory::default();
        history.observe(undo_snapshot(0), false);
        history.observe(undo_snapshot(1), true);
        history.observe(undo_snapshot(2), true);
        history.observe(undo_snapshot(3), false);
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries.back().unwrap().serialized, "0");
        history.observe(undo_snapshot(4), false);
        assert_eq!(history.entries.len(), 2);
        assert_eq!(history.entries.back().unwrap().serialized, "3");
    }

    #[test]
    fn new_scene_edits_clear_the_redo_history() {
        let mut history = super::UndoHistory::default();
        history.observe(undo_snapshot(0), false);
        history.redo_entries.push_back(undo_snapshot(1));

        history.observe(undo_snapshot(2), false);

        assert!(history.redo_entries.is_empty());
    }

    #[test]
    fn undo_restores_scene_and_selection_and_keeps_history_on_failure() {
        let path = std::env::temp_dir().join(format!("fractal-undo-{}.fscn", uuid::Uuid::new_v4()));
        std::fs::write(&path, "saved scene").unwrap();
        let mut scene = Scene::new();
        let object = scene.create_object("Original");
        let mut editor = EngineEditor::default();
        editor.create_editor_ui(&mut scene);
        editor.saved_scene_path = Some(path.clone());
        editor.editor_scene_saved(&scene, &path);
        *editor.selected_object.borrow_mut() = Some(object.clone_handle());
        editor.observe_undo(&scene, false);
        object.set_name("Changed");
        editor.scene_changed(&scene);
        assert!(editor.scene_has_unsaved_changes(&scene));
        editor.request_undo(&scene);
        let commands = editor.take_editor_commands();
        let [
            EditorCommand::UndoScene {
                serialized,
                preserved_roots,
            },
        ] = commands.as_slice()
        else {
            panic!("expected an undo command");
        };
        let mut restored: Scene = ron::from_str(serialized).unwrap();
        for root in preserved_roots {
            assert!(restored.add_root(root.clone_handle()));
        }
        editor.editor_command_result("Scene edit undone", Err("assets unavailable".into()));
        assert_eq!(editor.undo_history.entries.len(), 1);
        editor.request_undo(&scene);
        editor.take_editor_commands();
        editor.editor_command_result("Scene edit undone", Ok(()));
        editor.scene_changed(&restored);
        assert_eq!(restored.find_object("Original").unwrap().name(), "Original");
        assert_eq!(
            editor.selected_object.borrow().as_ref().unwrap().name(),
            "Original"
        );
        assert!(editor.undo_history.entries.is_empty());
        assert!(editor.undo_history.current.is_some());
        assert!(!editor.scene_has_unsaved_changes(&restored));

        editor.request_redo(&restored);
        let commands = editor.take_editor_commands();
        let [
            EditorCommand::RedoScene {
                serialized,
                preserved_roots,
            },
        ] = commands.as_slice()
        else {
            panic!("expected a redo command");
        };
        let mut redone: Scene = ron::from_str(serialized).unwrap();
        for root in preserved_roots {
            assert!(redone.add_root(root.clone_handle()));
        }
        editor.editor_command_result("Scene edit redone", Ok(()));
        editor.scene_changed(&redone);
        assert_eq!(redone.find_object("Changed").unwrap().name(), "Changed");
        assert_eq!(
            editor.selected_object.borrow().as_ref().unwrap().name(),
            "Changed"
        );
        assert!(editor.undo_history.redo_entries.is_empty());
        assert_eq!(editor.undo_history.entries.len(), 1);
        assert!(editor.scene_has_unsaved_changes(&redone));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn undo_history_resets_for_scene_navigation_but_survives_play_restore() {
        let mut scene = Scene::new();
        let object = scene.create_object("Original");
        let mut editor = EngineEditor::default();
        editor.observe_undo(&scene, false);
        object.set_name("Changed");
        editor.scene_changed(&scene);
        assert_eq!(editor.undo_history.entries.len(), 1);
        editor.undo_resume_after_play = true;
        editor.scene_changed(&scene);
        assert_eq!(editor.undo_history.entries.len(), 1);
        editor.undo_reset_after_load = true;
        editor.scene_changed(&scene);
        assert!(editor.undo_history.entries.is_empty());
    }

    #[test]
    fn control_z_queues_undo_for_a_scene_edit() {
        let mut scene = Scene::new();
        let object = scene.create_object("Original");
        let mut editor = EngineEditor::default();
        editor.create_editor_ui(&mut scene);
        *editor.selected_object.borrow_mut() = Some(object.clone_handle());
        let context = egui::Context::default();
        let frame = |editor: &mut EngineEditor, events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| editor.egui_ui(ui, &scene),
            );
            output.textures_delta.clear();
        };
        frame(&mut editor, vec![]);
        object.set_name("Changed");
        frame(&mut editor, vec![]);
        frame(
            &mut editor,
            vec![
                egui::Event::ModifiersChanged(egui::Modifiers::CTRL),
                egui::Event::Key {
                    key: egui::Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::CTRL,
                },
            ],
        );
        assert!(matches!(editor.take_editor_commands().as_slice(),
            [EditorCommand::UndoScene { serialized, .. }] if serialized.contains("Original")));
    }

    #[test]
    fn control_shift_z_queues_redo() {
        let mut scene = Scene::new();
        scene.create_object("RedoTarget");
        let mut editor = EngineEditor::default();
        editor.create_editor_ui(&mut scene);
        editor
            .undo_history
            .redo_entries
            .push_back(editor.undo_history.current.clone().unwrap());
        let context = egui::Context::default();
        let frame = |editor: &mut EngineEditor, events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| editor.egui_ui(ui, &scene),
            );
            output.textures_delta.clear();
        };
        frame(&mut editor, vec![]);
        let modifiers = egui::Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        frame(
            &mut editor,
            vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key {
                    key: egui::Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
            ],
        );
        assert!(matches!(
            editor.take_editor_commands().as_slice(),
            [EditorCommand::RedoScene { serialized, .. }] if serialized.contains("RedoTarget")
        ));
    }

    #[test]
    fn editor_settings_are_available_from_the_file_menu() {
        let mut scene = Scene::new();
        let mut editor = EngineEditor::default();
        editor.create_editor_ui(&mut scene);
        let button = scene
            .find_object("Editor Settings")
            .expect("editor settings menu item");
        button.activated().emit(&());
        assert!(editor.editor_settings_open.get());
        let context = egui::Context::default();
        let mut frame = |events| {
            context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| editor.draw_editor_settings(ui),
            )
        };
        let mut output = frame(vec![]);
        output.textures_delta.clear();
        let mut output = frame(vec![]);
        let has_limit = output.shapes.iter().any(|shape| {
            matches!(
                &shape.shape, egui::Shape::Text(text) if text.galley.text() == "Undo history size"
            )
        });
        let value = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "64" => {
                    Some(text.pos + egui::vec2(3.0, 6.0))
                }
                _ => None,
            })
            .expect("undo limit value");
        output.textures_delta.clear();
        assert!(has_limit);
        let mut output = frame(vec![
            egui::Event::PointerMoved(value),
            egui::Event::PointerButton {
                pos: value,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        output.textures_delta.clear();
        let end = value + egui::vec2(120.0, 0.0);
        let mut output = frame(vec![egui::Event::PointerMoved(end)]);
        output.textures_delta.clear();
        let mut output = frame(vec![egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        output.textures_delta.clear();
        drop(frame);
        assert!(editor.undo_history.limit > 64);
    }
    use std::time::Duration;

    #[test]
    fn scene_dirty_state_tracks_edits_saves_reverts_and_deleted_files() {
        let path =
            std::env::temp_dir().join(format!("fractal-dirty-{}.fscn", uuid::Uuid::new_v4()));
        let mut scene = Scene::new();
        let object = scene.create_object("Original");
        let mut editor = EngineEditor::default();
        assert!(editor.scene_has_unsaved_changes(&scene));
        scene.save_excluding_roots(&path, &[]).unwrap();
        editor.saved_scene_path = Some(path.clone());
        editor.editor_scene_saved(&scene, &path);
        assert!(!editor.scene_has_unsaved_changes(&scene));
        object.set_name("Changed");
        assert!(editor.scene_has_unsaved_changes(&scene));
        object.set_name("Original");
        assert!(!editor.scene_has_unsaved_changes(&scene));
        std::fs::remove_file(&path).unwrap();
        assert!(editor.scene_has_unsaved_changes(&scene));
    }

    #[test]
    fn play_mode_changes_do_not_mark_a_clean_scene_dirty() {
        let path =
            std::env::temp_dir().join(format!("fractal-play-dirty-{}.fscn", uuid::Uuid::new_v4()));
        let mut scene = Scene::new();
        let object = scene.create_object("Original");
        scene.save_excluding_roots(&path, &[]).unwrap();
        let mut editor = EngineEditor::default();
        editor.saved_scene_path = Some(path.clone());
        editor.editor_scene_saved(&scene, &path);
        editor.start_simulation(&scene);
        object.set_name("Runtime change");
        assert!(!editor.scene_has_unsaved_changes(&scene));
        object.set_name("Original");
        editor.editor_command_result("Scene restored", Ok(()));
        editor.scene_changed(&scene);
        assert!(!editor.scene_has_unsaved_changes(&scene));
        object.set_name("Edited before play");
        editor.start_simulation(&scene);
        object.set_name("Runtime change");
        assert!(editor.scene_has_unsaved_changes(&scene));
        object.set_name("Edited before play");
        editor.editor_command_result("Scene restored", Ok(()));
        editor.scene_changed(&scene);
        assert!(editor.scene_has_unsaved_changes(&scene));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn scene_tree_title_marks_unsaved_changes() {
        let path =
            std::env::temp_dir().join(format!("fractal-title-{}.fscn", uuid::Uuid::new_v4()));
        let mut scene = Scene::new();
        let object = scene.create_object("Object");
        let mut editor = EngineEditor::default();
        editor.create_editor_ui(&mut scene);
        scene
            .save_excluding_roots(&path, &editor.editor_roots)
            .unwrap();
        editor.saved_scene_path = Some(path.clone());
        editor.editor_scene_saved(&scene, &path);
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let context = egui::Context::default();
        let frame = |editor: &mut EngineEditor| {
            let mut output =
                context.run_ui(egui::RawInput::default(), |ui| editor.egui_ui(ui, &scene));
            let labels = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            output.textures_delta.clear();
            labels
        };
        assert!(frame(&mut editor).contains(&name));
        object.set_name("Changed");
        assert!(frame(&mut editor).contains(&format!("{name} *")));
        object.set_name("Object");
        assert!(frame(&mut editor).contains(&name));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn clean_scene_closes_without_confirmation_but_dirty_settings_do_not() {
        let path =
            std::env::temp_dir().join(format!("fractal-clean-{}.fscn", uuid::Uuid::new_v4()));
        let scene = Scene::new();
        scene.save_excluding_roots(&path, &[]).unwrap();
        let mut editor = EngineEditor::default();
        editor.saved_scene_path = Some(path.clone());
        editor.editor_scene_saved(&scene, &path);
        assert!(!editor.request_close());
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            editor.draw_leave_dialog(ui, &scene);
            editor.finish_leave(&scene);
        });
        output.textures_delta.clear();
        assert!(editor.should_quit());

        let mut editor = EngineEditor::default();
        editor.saved_scene_path = Some(path.clone());
        editor.editor_scene_saved(&scene, &path);
        let settings = ProjectSettings::for_game::<EngineEditor>();
        editor.project_settings_changed(&settings);
        editor.draft_game_settings.as_mut().unwrap().fixed_update_hz += 1;
        editor.request_close();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            editor.draw_leave_dialog(ui, &scene);
            editor.finish_leave(&scene);
        });
        output.textures_delta.clear();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            editor.draw_leave_dialog(ui, &scene);
            editor.finish_leave(&scene);
        });
        let prompted = output.shapes.iter().any(|shape| {
            matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "Save changes before continuing?")
        });
        output.textures_delta.clear();
        std::fs::remove_file(path).unwrap();
        assert!(!editor.should_quit());
        assert!(prompted);
    }

    #[test]
    fn asset_delete_shortcuts_do_not_delete_selected_scene_object() {
        for permanent in [false, true] {
            let mut scene = Scene::new();
            let object = scene.create_object("Scene object");
            let mut editor = EngineEditor::default();
            editor.create_editor_ui(&mut scene);
            *editor.selected_object.borrow_mut() = Some(object);
            let context = egui::Context::default();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
            let mut frame = |events| {
                context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ui| editor.egui_ui(ui, &scene),
                )
            };
            let mut output = frame(vec![]);
            let position = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == "engine.fscn" => {
                        Some(text.pos + egui::vec2(4.0, 6.0))
                    }
                    _ => None,
                })
                .expect("asset is visible");
            output.textures_delta.clear();
            for pressed in [true, false] {
                let mut output = frame(vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                output.textures_delta.clear();
            }
            let modifiers = if permanent {
                egui::Modifiers::SHIFT
            } else {
                egui::Modifiers::NONE
            };
            let mut output = frame(vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key {
                    key: egui::Key::Delete,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
            ]);
            output.textures_delta.clear();
            let mut output = frame(vec![]);
            output.textures_delta.clear();
            let mut output = frame(vec![]);
            let title = if permanent {
                "Permanently Delete Assets"
            } else {
                "Move Assets to Trash"
            };
            let shown = output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == title));
            output.textures_delta.clear();
            assert!(shown, "{title} was not shown");
            assert!(
                !editor
                    .take_editor_commands()
                    .iter()
                    .any(|command| matches!(command, EditorCommand::DestroyObject(_)))
            );
        }
    }

    #[test]
    fn save_shortcut_saves_current_scene_without_game_settings() {
        let mut scene = Scene::new();
        let mut editor = EngineEditor::default();
        editor.create_editor_ui(&mut scene);
        editor.saved_scene_path = Some("res/current.fscn".into());
        editor.game_settings = Some(ProjectSettings::for_game::<EngineEditor>());
        editor.draft_game_settings = editor.game_settings.clone();
        editor.draft_game_settings.as_mut().unwrap().fixed_update_hz += 1;
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![
                    egui::Event::ModifiersChanged(egui::Modifiers::CTRL),
                    egui::Event::Key {
                        key: egui::Key::S,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::CTRL,
                    },
                ],
                ..Default::default()
            },
            |ui| editor.egui_ui(ui, &scene),
        );
        output.textures_delta.clear();
        let commands = editor.take_editor_commands();
        assert!(
            matches!(commands.as_slice(), [EditorCommand::SaveSceneExcludingRoots { path, .. }] if path == std::path::Path::new("res/current.fscn"))
        );
    }

    #[test]
    fn f2_renames_and_delete_does_not_destroy_while_editing() {
        let mut scene = Scene::new();
        let object = scene.create_object("Old name");
        let mut editor = EngineEditor::default();
        editor.create_editor_ui(&mut scene);
        *editor.selected_object.borrow_mut() = Some(object);
        let ctx = egui::Context::default();
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| editor.egui_ui(ui, &scene),
            );
            output.textures_delta.clear();
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![]);
        frame(vec![key(egui::Key::F2)]);
        frame(vec![
            key(egui::Key::Delete),
            egui::Event::Text("New name".into()),
        ]);
        frame(vec![key(egui::Key::Enter)]);
        let commands = editor.take_editor_commands();
        assert!(
            matches!(commands.as_slice(), [EditorCommand::RenameObject { name, .. }] if name == "New name")
        );
    }

    #[test]
    fn delete_shortcut_targets_the_selected_scene_object() {
        let mut scene = Scene::new();
        let object = scene.create_object("Target");
        let mut editor = EngineEditor::default();
        editor.create_editor_ui(&mut scene);
        *editor.selected_object.borrow_mut() = Some(object.clone_handle());
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: egui::Key::Delete,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| editor.egui_ui(ui, &scene),
        );
        output.textures_delta.clear();
        assert!(matches!(editor.take_editor_commands().as_slice(),
            [EditorCommand::DestroyObject(target)] if target.is_same_object(&object)));
    }

    #[test]
    fn save_shortcut_commits_an_active_rename_before_saving() {
        let mut scene = Scene::new();
        let object = scene.create_object("Old");
        let mut editor = EngineEditor::default();
        editor.create_editor_ui(&mut scene);
        editor.saved_scene_path = Some("res/current.fscn".into());
        *editor.selected_object.borrow_mut() = Some(object);
        let ctx = egui::Context::default();
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| editor.egui_ui(ui, &scene),
            );
            output.textures_delta.clear();
        };
        frame(vec![]);
        frame(vec![egui::Event::Key {
            key: egui::Key::F2,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        frame(vec![egui::Event::Text("New".into())]);
        frame(vec![
            egui::Event::ModifiersChanged(egui::Modifiers::CTRL),
            egui::Event::Key {
                key: egui::Key::S,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::CTRL,
            },
        ]);
        assert!(matches!(editor.take_editor_commands().as_slice(),
            [EditorCommand::RenameObject { name, .. }, EditorCommand::SaveSceneExcludingRoots { .. }] if name == "New"));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn panel_sizes_survive_reopening_the_project() {
        let project = std::env::temp_dir().join(format!(
            "fractal-layout-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&project).unwrap();
        let mut editor = EngineEditor {
            project_root: project.clone(),
            config_dir: project.clone(),
            ..Default::default()
        };
        let context = egui::Context::default();
        editor.initialize_panel_layout(&context);
        let expected = super::EditorPanelLayout {
            toolbar: Some(40.0),
            inspector: Some(321.0),
            hierarchy: Some(270.0),
            assets: Some(190.0),
            console: Some(145.0),
        };
        super::set_editor_panel_layout(&context, expected.clone());
        let mut output = context.run_ui(egui::RawInput::default(), |_| {
            editor.save_panel_layout(&context)
        });
        output.textures_delta.clear();
        let mut reopened = EngineEditor {
            project_root: project.clone(),
            config_dir: project.clone(),
            ..Default::default()
        };
        let fresh_context = egui::Context::default();
        reopened.initialize_panel_layout(&fresh_context);
        assert_eq!(super::editor_panel_layout(&fresh_context), Some(expected));
        std::fs::remove_dir_all(project).unwrap();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn editor_options_survive_reopening_and_restore_render_modes() {
        let project =
            std::env::temp_dir().join(format!("fractal-options-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&project).unwrap();
        let mut scene = Scene::new();
        let mut editor = EngineEditor {
            project_root: project.clone(),
            config_dir: project.clone(),
            ..Default::default()
        };
        editor.create_editor_ui(&mut scene);
        editor.initialize_editor_options();
        let gizmo = ron::from_str("(tool: Scale, space: World, snap: true, move_snap: 2.0, rotate_snap: 30.0, scale_snap: 0.25)").unwrap();
        editor.transform_gizmos.apply_settings(&gizmo);
        editor.editor_camera_speed = 23.0;
        editor.undo_history.set_limit(256);
        editor.render_options = super::EditorRenderOptions {
            wireframe: true,
            colliders: true,
            overlay: false,
            gizmos: false,
        };
        editor.export_target = super::project_export::ExportTarget::Windows;
        editor
            .file_explorer_widget
            .as_ref()
            .unwrap()
            .get_component_mut::<EguiWidget>()
            .unwrap()
            .set_asset_filter(super::AssetFilter::Scripts);
        editor
            .console_widget
            .as_ref()
            .unwrap()
            .get_component_mut::<EguiWidget>()
            .unwrap()
            .set_console_collapsed(true);
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |_| {
            editor.save_editor_options(&context)
        });
        output.textures_delta.clear();

        let mut reopened_scene = Scene::new();
        let mut reopened = EngineEditor {
            project_root: project.clone(),
            config_dir: project.clone(),
            ..Default::default()
        };
        reopened.create_editor_ui(&mut reopened_scene);
        reopened.initialize_editor_options();
        assert_eq!(reopened.transform_gizmos.settings(), gizmo);
        assert_eq!(reopened.editor_camera_speed, 23.0);
        assert_eq!(reopened.undo_history.limit, 256);
        assert_eq!(
            reopened.export_target,
            super::project_export::ExportTarget::Windows
        );
        assert_eq!(
            reopened
                .file_explorer_widget
                .as_ref()
                .unwrap()
                .get_component::<EguiWidget>()
                .unwrap()
                .asset_filter(),
            super::AssetFilter::Scripts
        );
        assert!(
            reopened
                .console_widget
                .as_ref()
                .unwrap()
                .get_component::<EguiWidget>()
                .unwrap()
                .console_collapsed()
        );
        reopened.update(
            &reopened_scene,
            &fractal_engine_runtime::core::input::Input::default(),
            std::time::Duration::ZERO,
            &fractal_engine_runtime::FrameDiagnostics {
                wireframe_overlay_enabled: true,
                gizmos_enabled: true,
                ..Default::default()
            },
        );
        assert!(matches!(
            reopened.take_editor_commands().as_slice(),
            [
                EditorCommand::ToggleRenderMode(super::RenderMode::WireframeOverlay),
                EditorCommand::ToggleRenderMode(super::RenderMode::Gizmos),
                EditorCommand::ToggleRenderMode(super::RenderMode::Wireframe),
                EditorCommand::ToggleRenderMode(super::RenderMode::ColliderView),
            ]
        ));
        std::fs::remove_dir_all(project).unwrap();
    }

    #[test]
    fn failed_main_scene_load_is_built_and_retried_without_scene_history() {
        let mut editor = EngineEditor::default();
        let (_sender, receiver) = std::sync::mpsc::channel();
        editor.build_receiver = Some(receiver);
        editor
            .startup_scene_load_failed(anyhow::anyhow!("script is not loaded"))
            .unwrap();
        let mut settings = ProjectSettings::for_game::<EngineEditor>();
        settings.startup_scene = super::StartupScene::File("res/main.fscn".into());
        editor.project_settings_changed(&settings);
        let pending = editor
            .pending_scene_open
            .take()
            .expect("main scene queued after build");
        editor.finish_loaded_build(&Scene::new(), Some(pending), false, 1);
        assert!(editor.scene_history.is_empty());
        assert!(
            matches!(editor.take_editor_commands().as_slice(), [EditorCommand::LoadScene { path, .. }] if path == std::path::Path::new("res/main.fscn"))
        );
        assert!(editor.scene_change_in_flight.unwrap().previous.is_none());
    }

    #[test]
    fn successfully_loaded_main_scene_does_not_trigger_a_build() {
        let mut editor = EngineEditor::default();
        let mut settings = ProjectSettings::for_game::<EngineEditor>();
        settings.startup_scene = super::StartupScene::File("res/main.fscn".into());
        editor.project_settings_changed(&settings);
        assert!(editor.pending_scene_open.is_none());
        assert!(editor.build_receiver.is_none());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn file_menu_includes_project_lifecycle_actions() {
        let mut editor = EngineEditor::default();
        let mut scene = Scene::new();
        editor.create_editor_ui(&mut scene);
        let menu = scene
            .descendants()
            .find(|object| object.name() == "File Menu")
            .unwrap();
        let actions = menu
            .children()
            .map(|object| object.name())
            .collect::<Vec<_>>();
        assert!(actions.contains(&"Close Project".to_owned()));
        assert!(actions.contains(&"Quit".to_owned()));
        assert!(!editor.should_quit());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn quit_requires_confirmation_and_waits_for_builds() {
        let mut editor = EngineEditor::default();
        let scene = Scene::new();
        editor
            .requested_project_action
            .set(Some(super::ProjectAction::Quit));
        let context = egui::Context::default();
        let frame = |editor: &mut EngineEditor, events| {
            context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.draw_leave_dialog(ui, &scene);
                    editor.finish_leave(&scene);
                },
            )
        };
        let mut output = frame(&mut editor, Vec::new());
        output.textures_delta.clear();
        let mut output = frame(&mut editor, Vec::new());
        let position = dialog_text_position(&output, "Discard and continue");
        output.textures_delta.clear();
        let (_sender, receiver) = std::sync::mpsc::channel();
        editor.build_receiver = Some(receiver);
        for pressed in [true, false] {
            let mut output = frame(
                &mut editor,
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            output.textures_delta.clear();
        }
        assert!(!editor.should_quit());
        editor.build_receiver = None;
        let mut output = frame(&mut editor, Vec::new());
        output.textures_delta.clear();
        let mut output = frame(&mut editor, Vec::new());
        let position = dialog_text_position(&output, "Discard and continue");
        output.textures_delta.clear();
        for pressed in [true, false] {
            let mut output = frame(
                &mut editor,
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            output.textures_delta.clear();
        }
        assert!(editor.should_quit());
    }

    #[test]
    fn window_close_and_save_wait_for_success_before_quitting() {
        let mut editor = EngineEditor::default();
        let scene = Scene::new();
        let settings = ProjectSettings::for_game::<EngineEditor>();
        editor.project_settings_changed(&settings);
        editor.draft_game_settings.as_mut().unwrap().fixed_update_hz += 1;
        assert!(!editor.request_close());
        assert!(!editor.should_quit());
        editor.queue_leave_scene_save("res/scene.fscn".into());
        assert!(matches!(
            &editor.take_editor_commands()[..],
            [EditorCommand::SaveSceneExcludingRoots { .. }]
        ));
        editor.editor_command_result("Saved scene 'res/scene.fscn'", Err("disk full".into()));
        editor.finish_leave(&scene);
        assert!(!editor.should_quit());
        assert!(editor.leave_action.is_some());
        editor.queue_leave_scene_save("res/scene.fscn".into());
        editor.take_editor_commands();
        editor.editor_command_result("Saved scene 'res/scene.fscn'", Ok(()));
        assert!(matches!(
            &editor.take_editor_commands()[..],
            [EditorCommand::SetProjectSettings(_)]
        ));
        editor.editor_command_result("Game settings updated", Err("invalid settings".into()));
        editor.finish_leave(&scene);
        assert!(!editor.should_quit());
        assert!(editor.leave_action.is_some());
        editor.queue_leave_scene_save("res/scene.fscn".into());
        editor.take_editor_commands();
        editor.editor_command_result("Saved scene 'res/scene.fscn'", Ok(()));
        editor.take_editor_commands();
        editor.editor_command_result("Game settings updated", Ok(()));
        editor.finish_leave(&scene);
        assert!(editor.should_quit());
    }

    #[test]
    fn closing_window_pauses_running_game_before_confirmation() {
        let mut editor = EngineEditor::default();
        editor.simulation_state.set(super::SimulationState::Running);
        assert!(!editor.request_close());
        assert_eq!(
            editor.simulation_state.get(),
            super::SimulationState::Paused
        );
        assert!(matches!(
            editor.leave_action,
            Some(super::LeaveAction::Project(super::ProjectAction::Quit))
        ));
        assert!(!editor.should_quit());
    }

    #[test]
    fn saving_untitled_scene_before_quit_opens_save_dialog() {
        let mut editor = EngineEditor::default();
        let scene = Scene::new();
        assert!(!editor.request_close());
        let context = egui::Context::default();
        let frame = |editor: &mut EngineEditor, events| {
            context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| editor.draw_leave_dialog(ui, &scene),
            )
        };
        let mut output = frame(&mut editor, Vec::new());
        output.textures_delta.clear();
        let mut output = frame(&mut editor, Vec::new());
        let save = dialog_text_position(&output, "Save and continue");
        output.textures_delta.clear();
        for pressed in [true, false] {
            let mut output = frame(
                &mut editor,
                vec![
                    egui::Event::PointerMoved(save),
                    egui::Event::PointerButton {
                        pos: save,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            output.textures_delta.clear();
        }
        assert!(matches!(
            editor.leave_save_state,
            Some(super::LeaveSaveState::ChoosingPath)
        ));
        assert!(matches!(
            editor.scene_file_action.get(),
            Some(super::SceneFileAction::Save)
        ));
        assert!(!editor.should_quit());
    }

    fn dialog_frame(
        context: &egui::Context,
        editor: &mut EngineEditor,
        events: Vec<egui::Event>,
        settings: bool,
    ) -> egui::FullOutput {
        context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1200.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                if settings {
                    editor.draw_game_settings(ui);
                } else {
                    editor.draw_scene_file_dialog(ui);
                }
            },
        )
    }

    fn dialog_click(
        context: &egui::Context,
        editor: &mut EngineEditor,
        position: egui::Pos2,
        settings: bool,
    ) {
        for pressed in [true, false] {
            let mut output = dialog_frame(
                context,
                editor,
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                settings,
            );
            output.textures_delta.clear();
        }
    }

    fn dialog_text_position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
        output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + egui::vec2(4.0, 6.0))
                }
                _ => None,
            })
            .last()
            .expect("dialog control is visible")
    }

    #[test]
    fn scene_save_dialog_requires_overwrite_confirmation() {
        let path = std::env::temp_dir().join(format!(
            "fractal-scene-dialog-{}-{}.fscn",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        let mut editor = EngineEditor {
            scene_file_path: path.to_string_lossy().into_owned(),
            ..EngineEditor::default()
        };
        editor.scene_file_action.set(Some(SceneFileAction::Save));
        let context = egui::Context::default();
        let mut output = dialog_frame(&context, &mut editor, Vec::new(), false);
        output.textures_delta.clear();
        let mut output = dialog_frame(&context, &mut editor, Vec::new(), false);
        let save = dialog_text_position(&output, "Save Scene");
        let confirm = dialog_text_position(&output, "Overwrite existing file");
        output.textures_delta.clear();
        dialog_click(&context, &mut editor, save, false);
        assert!(editor.pending_commands.borrow().is_empty());
        dialog_click(&context, &mut editor, confirm, false);
        assert!(editor.confirm_scene_overwrite);
        dialog_click(&context, &mut editor, save, false);
        let commands = editor.take_editor_commands();
        assert!(matches!(
            &commands[..],
            [EditorCommand::SaveSceneExcludingRoots { path: selected, .. }] if selected == &path
        ));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn object_scene_dialog_validates_extension_and_confirms_overwrite() {
        let path =
            std::env::temp_dir().join(format!("fractal-dialog-{}.fscn", uuid::Uuid::new_v4()));
        std::fs::write(&path, "original").unwrap();
        let mut scene = Scene::new();
        let object = scene.create_object("Object");
        let mut editor = EngineEditor {
            scene_file_path: path.with_extension("txt").to_string_lossy().into_owned(),
            scene_save_object: Some(object),
            ..EngineEditor::default()
        };
        editor
            .scene_file_action
            .set(Some(SceneFileAction::SaveObject));
        let context = egui::Context::default();
        let mut output = dialog_frame(&context, &mut editor, Vec::new(), false);
        output.textures_delta.clear();
        let mut output = dialog_frame(&context, &mut editor, Vec::new(), false);
        let save = dialog_text_position(&output, "Save Object as Scene");
        output.textures_delta.clear();
        dialog_click(&context, &mut editor, save, false);
        assert!(editor.pending_commands.borrow().is_empty());

        editor.scene_file_path = path.to_string_lossy().into_owned();
        let mut output = dialog_frame(&context, &mut editor, Vec::new(), false);
        let save = dialog_text_position(&output, "Save Object as Scene");
        let confirm = dialog_text_position(&output, "Overwrite existing file");
        output.textures_delta.clear();
        dialog_click(&context, &mut editor, save, false);
        assert!(editor.pending_commands.borrow().is_empty());
        dialog_click(&context, &mut editor, confirm, false);
        dialog_click(&context, &mut editor, save, false);
        assert!(matches!(
            &editor.take_editor_commands()[..],
            [EditorCommand::SaveObjectScene { path: selected, .. }] if selected == &path
        ));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn game_settings_dialog_submits_the_edited_settings() {
        let mut editor = EngineEditor::default();
        let settings = ProjectSettings::for_game::<EngineEditor>();
        editor.project_settings_changed(&settings);
        editor.game_settings_open.set(true);
        let draft = editor.draft_game_settings.as_mut().unwrap();
        draft.name = "Example Game".to_owned();
        draft.fixed_update_hz = 144;
        draft.gravity_3d = [1.0, -4.0, 2.0];
        let expected = draft.clone();

        let context = egui::Context::default();
        let mut output = dialog_frame(&context, &mut editor, Vec::new(), true);
        output.textures_delta.clear();
        let mut output = dialog_frame(&context, &mut editor, Vec::new(), true);
        for label in [
            "Project name",
            "Startup",
            "Rendering",
            "World and physics",
            "2D gravity",
            "3D gravity",
        ] {
            let _ = dialog_text_position(&output, label);
        }
        let apply = dialog_text_position(&output, "Apply and Save");
        output.textures_delta.clear();
        dialog_click(&context, &mut editor, apply, true);
        let commands = editor.take_editor_commands();
        assert!(matches!(
            &commands[..],
            [EditorCommand::SetProjectSettings(submitted)] if submitted == &expected
        ));
        assert_eq!(editor.game_settings.as_ref(), Some(&settings));
    }

    #[test]
    fn playing_with_taa_rejects_multiple_independent_viewports() {
        let mut scene = Scene::new();
        let editor_viewport = scene.create_object("Editor viewport");
        editor_viewport.add_component(Viewport::new());
        let first = scene.create_object("First viewport");
        first.add_component(Viewport::for_target(&first));
        first.add_component(EguiWidget::viewport());
        let second = scene.create_object("Second viewport");
        second.add_component(Viewport::for_target(&second));
        second.add_component(EguiWidget::viewport());
        let mut editor = EngineEditor {
            editor_viewport: Some(editor_viewport),
            ..EngineEditor::default()
        };
        let mut settings = ProjectSettings::for_game::<EngineEditor>();
        settings.anti_aliasing = super::AntiAliasing::Taa;
        editor.project_settings_changed(&settings);
        editor
            .requested_playback_action
            .set(Some(super::PlaybackAction::Play));
        editor.process_playback_action(&scene);
        assert_eq!(
            editor.simulation_state.get(),
            super::SimulationState::Stopped
        );
        assert!(editor.status.borrow().contains("one active game viewport"));

        first.add_component(ViewportScene);
        editor.start_simulation(&scene);
        assert_eq!(
            editor.simulation_state.get(),
            super::SimulationState::Running
        );
    }

    #[test]
    fn main_scene_request_preserves_settings_and_unsaved_drafts() {
        let mut editor = EngineEditor::default();
        let settings = ProjectSettings::for_game::<EngineEditor>();
        editor.project_settings_changed(&settings);
        editor.set_main_scene("res/levels/main.fscn".to_owned());
        let mut expected = settings.clone();
        expected.startup_scene = super::StartupScene::File("res/levels/main.fscn".to_owned());
        assert!(matches!(
            editor.take_editor_commands().as_slice(),
            [EditorCommand::SetProjectSettings(submitted)] if submitted == &expected
        ));

        editor.draft_game_settings.as_mut().unwrap().fixed_update_hz += 1;
        editor.set_main_scene("res/other.fscn".to_owned());
        assert!(editor.take_editor_commands().is_empty());
        assert!(editor.status.borrow().contains("unsaved Game Settings"));
    }

    #[test]
    fn failed_build_does_not_start_play() {
        let mut editor = EngineEditor::default();
        let scene = Scene::new();
        let (sender, receiver) = std::sync::mpsc::channel();
        editor.build_receiver = Some(receiver);
        editor.play_after_build = true;
        sender.send(Err("build error".to_owned())).unwrap();
        editor.poll_build(&scene);
        assert_eq!(
            editor.simulation_state.get(),
            super::SimulationState::Stopped
        );
        assert!(!editor.play_after_build);
        assert!(editor.status.borrow().contains("build error"));
    }

    #[test]
    fn opening_scene_waits_for_build_and_cancels_on_failure() {
        let mut editor = EngineEditor::default();
        let scene = Scene::new();
        let (sender, receiver) = std::sync::mpsc::channel();
        editor.build_receiver = Some(receiver);
        editor.request_scene_open(super::SceneOpenTarget::File {
            path: "res/level.fscn".into(),
            back: false,
        });
        assert!(editor.pending_scene_open.is_some());
        assert!(editor.take_editor_commands().is_empty());
        sender.send(Err("compile failed".to_owned())).unwrap();
        editor.poll_build(&scene);
        assert!(editor.pending_scene_open.is_none());
        assert!(editor.take_editor_commands().is_empty());
        assert!(editor.status.borrow().contains("compile failed"));
    }

    #[test]
    fn opening_scene_queues_load_after_scripts_are_built() {
        let mut editor = EngineEditor::default();
        let scene = Scene::new();
        let (_sender, receiver) = std::sync::mpsc::channel();
        editor.build_receiver = Some(receiver);
        editor.begin_leave(super::LeaveAction::Open(super::SceneOpenTarget::File {
            path: "res/level.fscn".into(),
            back: false,
        }));
        editor.leave_ready = true;
        editor.finish_leave(&scene);
        assert!(editor.take_editor_commands().is_empty());
        let target = editor.pending_scene_open.take().unwrap();
        editor.build_receiver = None;
        editor.finish_loaded_build(&scene, Some(target), false, 1);
        assert!(matches!(
            &editor.take_editor_commands()[..],
            [EditorCommand::LoadScene { path, .. }] if path == std::path::Path::new("res/level.fscn")
        ));
    }

    #[test]
    fn scene_navigation_preserves_previous_snapshot_only_after_success() {
        let mut editor = EngineEditor::default();
        let mut scene = Scene::new();
        scene.create_object("Unsaved object");
        let previous = super::SceneHistoryEntry {
            serialized: ron::ser::to_string(&scene).unwrap(),
            source_path: None,
            source_is_local: false,
        };
        editor.pending_previous_scene = Some(previous.clone());
        editor.queue_scene_open(super::SceneOpenTarget::File {
            path: "res/level.fscn".into(),
            back: false,
        });
        assert!(matches!(
            &editor.take_editor_commands()[..],
            [EditorCommand::LoadScene { path, .. }] if path == std::path::Path::new("res/level.fscn")
        ));
        editor.editor_command_result("Loaded scene 'res/level.fscn'", Err("bad scene".into()));
        assert!(editor.scene_history.is_empty());

        editor.pending_previous_scene = Some(previous);
        editor.queue_scene_open(super::SceneOpenTarget::File {
            path: "res/level.fscn".into(),
            back: false,
        });
        editor.take_editor_commands();
        editor.editor_command_result("Loaded scene 'res/level.fscn'", Ok(()));
        assert_eq!(editor.scene_history.len(), 1);
        let target = editor.scene_back_target(&scene).unwrap();
        editor.queue_scene_open(target);
        let commands = editor.take_editor_commands();
        assert!(matches!(
            &commands[..],
            [EditorCommand::RestoreSceneAtSource { serialized, source_path: None, .. }]
                if serialized.contains("Unsaved object")
        ));
        editor.editor_command_result("Previous scene restored", Err("bad snapshot".into()));
        assert_eq!(editor.scene_history.len(), 1);
        editor.queue_scene_open(editor.scene_back_target(&scene).unwrap());
        editor.take_editor_commands();
        editor.editor_command_result("Previous scene restored", Ok(()));
        assert!(editor.scene_history.is_empty());
    }

    #[test]
    fn discarding_before_open_keeps_only_the_saved_previous_scene() {
        let path =
            std::env::temp_dir().join(format!("fractal-previous-{}.fscn", uuid::Uuid::new_v4()));
        let mut saved = Scene::new();
        saved.create_object("Saved object");
        std::fs::write(&path, ron::ser::to_string(&saved).unwrap()).unwrap();
        let mut current = Scene::new();
        current.create_object("Unsaved object");
        let mut editor = EngineEditor::default();
        editor.saved_scene_path = Some(path.clone());
        let (_sender, receiver) = std::sync::mpsc::channel();
        editor.build_receiver = Some(receiver);
        editor.begin_leave(super::LeaveAction::Open(super::SceneOpenTarget::File {
            path: "res/next.fscn".into(),
            back: false,
        }));
        editor.leave_ready = true;
        editor.finish_leave(&current);
        let previous = editor.pending_previous_scene.as_ref().unwrap();
        assert!(previous.serialized.contains("Saved object"));
        assert!(!previous.serialized.contains("Unsaved object"));
        assert_eq!(previous.source_path.as_deref(), Some(path.as_path()));
        assert!(editor.pending_scene_open.is_some());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn build_button_is_on_the_right_of_the_top_toolbar() {
        let mut scene = Scene::new();
        let mut editor = EngineEditor::default();
        editor.create_editor_ui(&mut scene);
        let context = egui::Context::default();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 900.0),
                )),
                ..Default::default()
            },
            |ui| editor.egui_ui(ui, &scene),
        );
        let position = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text)
                    if text.galley.text() == "Build" && clipped.clip_rect.contains(text.pos) =>
                {
                    Some(text.pos)
                }
                _ => None,
            });
        output.textures_delta.clear();
        let position = position.expect("Build is visible");
        let viewport = editor.viewport_rect.expect("viewport is visible");
        assert!(position.y < viewport.min.y);
        assert!(position.x > viewport.center().x);
    }

    #[test]
    fn stopping_cancels_pending_play_without_starting_another_build() {
        let mut editor = EngineEditor::default();
        let scene = Scene::new();
        let (_sender, receiver) = std::sync::mpsc::channel();
        editor.build_receiver = Some(receiver);
        editor.start_build(true);
        assert!(editor.play_after_build);
        editor
            .requested_playback_action
            .set(Some(super::PlaybackAction::Stop));
        editor.process_playback_action(&scene);
        assert!(!editor.play_after_build);
        assert!(editor.build_receiver.is_some());
        assert_eq!(
            editor.simulation_state.get(),
            super::SimulationState::Stopped
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn component_picker_displays_and_adds_loaded_script() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let status = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "-p",
                "fractal-script-fixture",
                "--lib",
                "--features",
                "fractal-script-fixture/editor",
            ])
            .args(super::script_runtime::compile_profile_args())
            .current_dir(root)
            .status()
            .expect("build script fixture");
        assert!(status.success());

        let fixture = super::script_runtime::built_library_path(root).with_file_name(format!(
            "{}fractal_script_fixture.{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_EXTENSION
        ));
        super::script_runtime::load_library(root, &fixture).expect("load script fixture");

        let mut scene = Scene::new();
        let selected = scene.create_object("Selected Object");
        let mut editor = EngineEditor::default();
        editor.create_editor_ui(&mut scene);
        *editor.selected_object.borrow_mut() = Some(selected);
        let context = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 900.0));

        let frame = |editor: &mut EngineEditor, events: Vec<egui::Event>| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| super::Game::egui_ui(editor, ui, &scene),
            );
            let labels = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) => {
                        let position = text.pos + egui::vec2(4.0, 6.0);
                        clipped
                            .clip_rect
                            .contains(position)
                            .then(|| (text.galley.text().to_owned(), position))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            output.textures_delta.clear();
            labels
        };
        let click = |editor: &mut EngineEditor, position| {
            for pressed in [true, false] {
                frame(
                    editor,
                    vec![
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::default(),
                        },
                    ],
                );
            }
        };

        let labels = frame(&mut editor, Vec::new());
        let add_button = labels
            .iter()
            .filter(|(text, _)| text == "+")
            .min_by(|(_, left), (_, right)| left.x.total_cmp(&right.x))
            .expect("inspector add button is visible")
            .1;
        click(&mut editor, add_button);
        let labels = frame(&mut editor, Vec::new());
        let search = labels
            .iter()
            .find(|(text, _)| text == "Search components")
            .expect("component search is visible")
            .1;
        click(&mut editor, search);
        let labels = frame(
            &mut editor,
            vec![egui::Event::Text("Test Movement".to_owned())],
        );
        let script = labels
            .iter()
            .find(|(text, _)| text == "Test Movement")
            .expect("loaded script is visible in the add component list")
            .1;
        click(&mut editor, script);
        assert!(
            super::Game::take_editor_commands(&mut editor)
                .iter()
                .any(|command| matches!(command, super::EditorCommand::AddComponent { name, .. } if name == "Test Movement"))
        );
    }

    #[test]
    fn component_catalog_names_are_unique_and_all_factories_construct() {
        let mut names = HashSet::new();
        let definitions = component_definitions();
        for definition in &definitions {
            assert!(
                names.insert(definition.name),
                "duplicate component option: {}",
                definition.name
            );
            let _component = (definition.create)();
        }
    }

    #[test]
    fn editor_component_planning_adds_only_compatible_requirements() {
        let definitions = component_definitions();
        let mut scene = Scene::new();
        let object = scene.create_object("Physics body");
        let rigid_body = definitions
            .iter()
            .find(|definition| definition.name == "RigidBody3D")
            .expect("3D rigid body is registered");
        let requested = (rigid_body.create)();
        let mut planned = Vec::new();
        let existing_types = object
            .component_statuses()
            .into_iter()
            .map(|(component_type, _)| component_type)
            .collect::<Vec<_>>();
        plan_component_requirements(
            &object,
            &*requested,
            &definitions,
            &mut planned,
            &[],
            &existing_types,
        );
        assert_eq!(planned.len(), 1);
        assert_eq!(
            planned[0].1.component_type(),
            ComponentType::of::<Transform3D>()
        );

        let incompatible_object = scene.create_object("2D object");
        incompatible_object
            .add_component(fractal_engine_runtime::core::transform::Transform2D::new());
        let mesh = definitions
            .iter()
            .find(|definition| definition.name == "Mesh3D")
            .expect("cube mesh is registered");
        let requested = (mesh.create)();
        let mut planned = Vec::new();
        let existing_types = incompatible_object
            .component_statuses()
            .into_iter()
            .map(|(component_type, _)| component_type)
            .collect::<Vec<_>>();
        plan_component_requirements(
            &incompatible_object,
            &*requested,
            &definitions,
            &mut planned,
            &[],
            &existing_types,
        );
        assert!(planned.is_empty());
    }

    #[test]
    fn f5_toggles_playback_and_f8_stops() {
        let mut editor = super::EngineEditor::default();
        editor.simulation_state.set(super::SimulationState::Running);
        editor.update_playback_shortcut(true, false);
        assert!(matches!(
            editor.requested_playback_action.take(),
            Some(super::PlaybackAction::Pause)
        ));
        editor.update_playback_shortcut(false, false);
        assert!(editor.requested_playback_action.take().is_none());
        editor.update_playback_shortcut(false, true);
        assert!(matches!(
            editor.requested_playback_action.take(),
            Some(super::PlaybackAction::Stop)
        ));
        editor.simulation_state.set(super::SimulationState::Paused);
        editor.update_playback_shortcut(true, false);
        assert!(matches!(
            editor.requested_playback_action.take(),
            Some(super::PlaybackAction::Play)
        ));
    }

    #[test]
    fn play_main_scene_button_opens_the_configured_main_scene() {
        let mut scene = Scene::new();
        let mut editor = super::EngineEditor::default();
        editor.create_editor_ui(&mut scene);
        let mut settings = ProjectSettings::for_game::<super::EngineEditor>();
        settings.startup_scene = super::StartupScene::File("res/levels/main.fscn".to_owned());
        editor.game_settings = Some(settings);

        scene
            .find_object("Play Main Scene")
            .expect("main-scene playback button")
            .activated()
            .emit(&());
        editor.process_playback_action(&scene);

        assert!(matches!(
            editor.leave_action,
            Some(super::LeaveAction::OpenAndPlay(
                super::SceneOpenTarget::File { ref path, back: false }
            )) if path == std::path::Path::new("res/levels/main.fscn")
        ));
    }

    #[test]
    fn successful_main_scene_open_starts_playback() {
        let mut editor = super::EngineEditor::default();
        let scene = Scene::new();
        let message = "Loaded scene 'res/levels/main.fscn'";
        editor.play_after_scene_open = true;
        editor.scene_change_in_flight = Some(super::SceneChangeInFlight {
            expected_message: message.to_owned(),
            previous: None,
            pop_history: false,
            source_path: Some(std::path::PathBuf::from("res/levels/main.fscn")),
        });

        editor.editor_command_result(message, Ok(()));
        editor.start_play_after_scene_open(&scene);

        assert_eq!(
            editor.simulation_state.get(),
            super::SimulationState::Running
        );
        assert!(!editor.play_after_scene_open);
    }

    #[test]
    fn editor_camera_moves_from_navigation_input() {
        let mut scene = Scene::new();
        let camera = scene.create_object("Editor Camera");
        camera.add_component(Transform3D::new());

        let mut editor = EngineEditor::default();
        editor.editor_camera = Some(camera.clone_handle());
        editor.editor_camera_speed = 6.0;
        editor.frame_delta = Duration::from_millis(100);
        editor.update_editor_camera(
            Vector2::new(20.0, 0.0),
            0.0,
            [true, false, false, false, false, false],
            false,
        );

        assert_ne!(
            camera.get_component::<Transform3D>().unwrap().position(),
            cgmath::Vector3::new(0.0, 0.0, 0.0)
        );
    }

    #[test]
    fn viewport_scroll_changes_camera_speed_without_mouse_look() {
        let mut scene = Scene::new();
        let camera = scene.create_object("Editor Camera");
        camera.add_component(Transform3D::new());
        let mut editor = EngineEditor::default();
        editor.editor_camera = Some(camera);
        editor.editor_camera_speed = 6.0;
        editor.create_editor_ui(&mut scene);
        let context = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 900.0));
        let frame = |editor: &mut EngineEditor, events: Vec<egui::Event>| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| editor.egui_ui(ui, &scene),
            );
            output.textures_delta.clear();
            output
        };
        let _ = frame(&mut editor, Vec::new());
        let output = frame(&mut editor, Vec::new());
        let viewport = editor.viewport_rect.unwrap();
        let text = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "Camera speed: 6.00" => {
                    Some((text, shape.clip_rect))
                }
                _ => None,
            })
            .expect("camera speed is visible");
        assert!(viewport.contains(text.0.pos));
        assert_eq!(text.1, viewport);

        let wheel = || egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(
            &mut editor,
            vec![egui::Event::PointerMoved(egui::pos2(5.0, 5.0)), wheel()],
        );
        assert_eq!(editor.editor_camera_speed, 6.0);
        let _ = frame(
            &mut editor,
            vec![egui::Event::PointerMoved(viewport.center())],
        );
        assert_eq!(editor.editor_camera_speed, 6.0);
        let _ = frame(&mut editor, vec![wheel()]);
        assert!(editor.editor_camera_speed > 6.0);
        assert!(!editor.editor_camera_looking);

        editor.adjust_editor_camera_speed(f32::INFINITY);
        let speed = editor.editor_camera_speed;
        editor.simulation_state.set(super::SimulationState::Running);
        let _ = frame(&mut editor, vec![wheel()]);
        assert_eq!(editor.editor_camera_speed, speed);
        editor.simulation_state.set(super::SimulationState::Stopped);
        editor.adjust_editor_camera_speed(-10_000.0);
        assert_eq!(editor.editor_camera_speed, 0.5);
        editor.adjust_editor_camera_speed(10_000.0);
        editor.adjust_editor_camera_speed(10_000.0);
        assert_eq!(editor.editor_camera_speed, 1000.0);
    }

    #[test]
    fn scene_scroll_area_consumes_wheel_before_editor_camera() {
        let mut scene = Scene::new();
        let camera = scene.create_object("Editor Camera");
        camera.add_component(Transform3D::new());
        let mut scroll = scene.create_object("Scroll area");
        scroll.add_component(EguiWidget::scroll_area());
        for index in 0..100 {
            scroll
                .create_object("Line")
                .add_component(EguiWidget::label(format!("Scene line {index}")));
        }
        let mut editor = EngineEditor::default();
        editor.editor_camera = Some(camera);
        editor.editor_camera_speed = 6.0;
        editor.create_editor_ui(&mut scene);
        let context = egui::Context::default();
        let frame = |editor: &mut EngineEditor, events: Vec<egui::Event>| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 900.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| editor.egui_ui(ui, &scene),
            );
            output.textures_delta.clear();
            output
        };
        let first = frame(&mut editor, Vec::new());
        let pos = first
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "Scene line 0" => {
                    Some(text.pos + egui::vec2(5.0, 5.0))
                }
                _ => None,
            })
            .expect("scene scroll area is visible");
        assert!(editor.viewport_rect.unwrap().contains(pos));
        let _ = frame(&mut editor, vec![egui::Event::PointerMoved(pos)]);
        let _ = frame(
            &mut editor,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -100.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(editor.editor_camera_speed, 6.0);
        let after = frame(&mut editor, Vec::new());
        let line = after.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == "Scene line 0" => Some(text.pos),
            _ => None,
        });
        assert!(line.is_none_or(|position| position.y < pos.y - 5.0));
    }

    #[test]
    fn frame_performance_updates_once_per_second_with_frame_time_ranges() {
        let mut accumulator = FramePerformanceAccumulator::default();

        assert!(
            accumulator
                .record(Duration::from_millis(250), 0.0)
                .is_none()
        );
        let performance = accumulator
            .record(Duration::from_millis(750), 0.0)
            .expect("one second of samples publishes metrics");

        assert!((performance.frame_time_ms - 750.0).abs() < f32::EPSILON);
        assert!((performance.min_frame_time_ms - 250.0).abs() < f32::EPSILON);
        assert!((performance.max_frame_time_ms - 750.0).abs() < f32::EPSILON);
        assert!((performance.average_frame_time_ms - 500.0).abs() < f32::EPSILON);
        assert!((performance.average_fps - 2.0).abs() < f32::EPSILON);
        assert!(accumulator.record(Duration::from_millis(50), 0.0).is_none());
    }

    #[test]
    fn running_game_viewport_gets_and_restores_scene_wide_scope() {
        let mut scene = Scene::new();
        let editor_viewport = scene.create_object("Editor Viewport");
        editor_viewport.add_component(Viewport::new());
        editor_viewport.add_component(ViewportScene);
        let game_viewport = scene.create_object("Game Viewport");
        game_viewport.add_component(Viewport::for_target(&game_viewport));
        game_viewport.add_component(EguiWidget::viewport());

        let mut editor = EngineEditor {
            editor_viewport: Some(editor_viewport.clone_handle()),
            ..EngineEditor::default()
        };
        editor.enable_game_viewport_scene_scope(&scene);
        assert!(
            game_viewport
                .component_status::<ViewportScene>()
                .is_some_and(|status| status.is_active())
        );

        editor.disable_game_viewport_scene_scope();
        assert!(game_viewport.component_status::<ViewportScene>().is_none());
    }

    #[test]
    fn multiple_game_viewports_keep_their_own_scopes() {
        let mut scene = Scene::new();
        let editor_viewport = scene.create_object("Editor Viewport");
        editor_viewport.add_component(Viewport::new());
        let first = scene.create_object("First");
        first.add_component(Viewport::for_target(&first));
        first.add_component(EguiWidget::viewport());
        let second = scene.create_object("Second");
        second.add_component(Viewport::for_target(&second));
        second.add_component(EguiWidget::viewport());

        let mut editor = EngineEditor {
            editor_viewport: Some(editor_viewport),
            ..EngineEditor::default()
        };
        editor.enable_game_viewport_scene_scope(&scene);
        assert!(first.component_status::<ViewportScene>().is_none());
        assert!(second.component_status::<ViewportScene>().is_none());
    }
}
