use anyhow::Result;
use cgmath::{InnerSpace, Quaternion, Rad, Rotation, Rotation3, Vector2, Vector3};
use engine::{
    EditorCommand, EditorObjectKind, Game, RenderMode, SimulationState, WindowSettings,
    core::{
        components::{
            camera::Camera,
            light::Light,
            mesh3d::Mesh3D,
            script_runtime,
            sprite2d::Sprite2D,
            ui::{ConsolePerformance, DockPanelKind, EguiWidget},
            viewport::{Viewport, ViewportScene},
            world_environment::WorldEnvironment,
        },
        input::Input,
        physics::{
            Collider2D, Collider3D, PhysicsWorld2D, PhysicsWorld3D, RigidBody2D, RigidBody3D,
            StaticBody2D, StaticBody3D,
        },
        scene::{Component, ComponentType, Object, Scene},
        transform::{Transform2D, Transform3D},
    },
    egui,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

const EDITOR_UI_ROOT_NAME: &str = "Editor UI";
const EDITOR_VIEWPORT_ROOT_NAME: &str = "Editor Viewport";

#[derive(Clone, Copy)]
enum PlaybackAction {
    Play,
    Pause,
    Stop,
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

#[derive(Default)]
struct EngineEditor {
    selected_object: Rc<RefCell<Option<Object>>>,
    scene_tree_root: Option<Object>,
    scene_tree_widget: Option<Object>,
    file_explorer_widget: Option<Object>,
    inspector_widget: Option<Object>,
    pending_commands: Rc<RefCell<Vec<EditorCommand>>>,
    status: Rc<RefCell<String>>,
    status_widget: Option<Object>,
    console_widget: Option<Object>,
    editor_viewport: Option<Object>,
    editor_camera: Option<Object>,
    editor_camera_yaw: f32,
    editor_camera_pitch: f32,
    editor_camera_speed: f32,
    editor_camera_looking: bool,
    frame_delta: Duration,
    frame_performance: FramePerformanceAccumulator,
    game_settings_open: Rc<Cell<bool>>,
    game_chunk_size_2d: f32,
    game_chunk_size_3d: f32,
    draft_chunk_size_2d: f32,
    draft_chunk_size_3d: f32,
    game_viewport_scene_scope: Option<Object>,
    editor_roots: Vec<Object>,
    render_mode_buttons: Vec<(Object, RenderMode)>,
    simulation_state: Cell<SimulationState>,
    requested_playback_action: Rc<Cell<Option<PlaybackAction>>>,
    play_snapshot: Option<String>,
    viewport_rect: Option<egui::Rect>,
}

impl EngineEditor {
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
        let mut editor_root = scene.create_object(EDITOR_UI_ROOT_NAME);
        editor_root.add_component(EguiWidget::editor_root());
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

        let save_button =
            Self::add_widget(&mut file_menu, "Save Scene", EguiWidget::button("Save"));
        let pending_commands = Rc::clone(&self.pending_commands);
        let excluded_roots = self.editor_roots.clone();
        save_button.activated().connect(move |_| {
            pending_commands
                .borrow_mut()
                .push(EditorCommand::SaveSceneExcludingRoots {
                    path: PathBuf::from("scene.fscn"),
                    excluded_roots: excluded_roots.clone(),
                });
        });

        let load_button =
            Self::add_widget(&mut file_menu, "Load Scene", EguiWidget::button("Load"));
        let pending_commands = Rc::clone(&self.pending_commands);
        let preserved_roots = self.editor_roots.clone();
        load_button.activated().connect(move |_| {
            pending_commands
                .borrow_mut()
                .push(EditorCommand::LoadScene {
                    path: PathBuf::from("scene.fscn"),
                    preserved_roots: preserved_roots.clone(),
                });
        });

        let settings_button = Self::add_widget(
            &mut file_menu,
            "Game Settings",
            EguiWidget::button("Game Settings"),
        );
        let game_settings_open = Rc::clone(&self.game_settings_open);
        settings_button
            .activated()
            .connect(move |_| game_settings_open.set(true));

        let mut playback_group = Self::add_widget(
            &mut toolbar_layout,
            "Playback Controls",
            EguiWidget::horizontal(),
        );
        for (label, action) in [
            ("Play", PlaybackAction::Play),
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

        let mut hierarchy = Self::add_widget(
            &mut editor_root,
            "Hierarchy",
            EguiWidget::dock_panel(DockPanelKind::Left),
        );
        let mut hierarchy_layout =
            Self::add_widget(&mut hierarchy, "Hierarchy Layout", EguiWidget::vertical());
        self.scene_tree_widget = Some(Self::add_widget(
            &mut hierarchy_layout,
            "Scene Tree",
            EguiWidget::scene_tree_excluding_roots(vec![
                EDITOR_UI_ROOT_NAME.to_owned(),
                EDITOR_VIEWPORT_ROOT_NAME.to_owned(),
            ]),
        ));
        self.file_explorer_widget = Some(Self::add_widget(
            &mut hierarchy_layout,
            "File Explorer",
            EguiWidget::file_explorer(),
        ));

        let mut inspector = Self::add_widget(
            &mut editor_root,
            "Inspector Panel",
            EguiWidget::dock_panel(DockPanelKind::Right),
        );
        let options = component_option_names();
        let mut inspector_widget = EguiWidget::inspector();
        inspector_widget.set_component_options(options);
        self.inspector_widget = Some(Self::add_widget(
            &mut inspector,
            "Inspector",
            inspector_widget,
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
                )
            });
        if let Some((true, _, _, _)) = requests {
            self.pending_commands
                .borrow_mut()
                .push(EditorCommand::CreateRootObject {
                    name: "New Object".to_owned(),
                });
        }
        if let Some((_, Some(identity), _, _)) = requests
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
        if let Some((_, _, Some(identity), _)) = requests
            && let Some(object) = scene.find_object_by_identity(identity)
        {
            self.pending_commands
                .borrow_mut()
                .push(EditorCommand::DestroyObject(object));
        }
        if let Some((_, _, _, Some((identity, parent_identity)))) = requests
            && let Some(object) = scene.find_object_by_identity(identity)
        {
            let new_parent =
                parent_identity.and_then(|parent| scene.find_object_by_identity(parent));
            if parent_identity.is_none() || new_parent.is_some() {
                self.pending_commands
                    .borrow_mut()
                    .push(EditorCommand::ReparentObject { object, new_parent });
            }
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

    fn process_file_explorer_request(&mut self) {
        let requests = self
            .file_explorer_widget
            .as_ref()
            .and_then(|explorer| explorer.get_component_mut::<EguiWidget>())
            .map(|mut widget| {
                (
                    widget.take_mesh_asset_request(),
                    widget.take_prefab_asset_request(),
                )
            });
        let Some((mesh_asset, prefab_asset)) = requests else {
            return;
        };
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
                    match scene.serialize_excluding_roots(&self.editor_roots) {
                        Ok(snapshot) => {
                            self.play_snapshot = Some(snapshot);
                            self.enable_game_viewport_scene_scope(scene);
                            self.disable_editor_viewport();
                            self.simulation_state.set(SimulationState::Running);
                        }
                        Err(error) => {
                            self.set_status(format!("Could not start simulation: {error}"));
                        }
                    }
                }
            },
            PlaybackAction::Pause => {
                if self.simulation_state.get() == SimulationState::Running {
                    self.simulation_state.set(SimulationState::Paused);
                }
            }
            PlaybackAction::Stop => {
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

    fn disable_editor_viewport(&self) {
        if let Some(viewport) = &self.editor_viewport {
            viewport.remove_component::<Viewport>();
        }
    }

    fn enable_editor_viewport(&self) {
        if let Some(viewport) = &self.editor_viewport
            && viewport.component_status::<Viewport>().is_none()
        {
            viewport.add_component(Viewport::new());
        }
    }

    fn enable_game_viewport_scene_scope(&mut self, scene: &Scene) {
        let Some(editor_viewport) = &self.editor_viewport else {
            return;
        };
        let is_game_viewport = |object: &Object| {
            object
                .component_status::<Viewport>()
                .is_some_and(|status| status.is_active())
                && !object.is_same_object(editor_viewport)
        };
        if scene.descendants().any(|object| {
            is_game_viewport(&object)
                && object
                    .component_status::<ViewportScene>()
                    .is_some_and(|status| status.is_active())
        }) {
            return;
        }
        if let Some(viewport) = scene.descendants().find(is_game_viewport) {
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

        let scroll = scroll_delta.clamp(-10.0, 10.0);
        self.editor_camera_speed =
            (self.editor_camera_speed * (scroll * 0.2).exp()).clamp(0.5, 1000.0);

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

    fn draw_game_settings(&mut self, ui: &mut egui::Ui) {
        let mut open = self.game_settings_open.get();
        if !open {
            return;
        }
        let mut apply = false;
        let mut revert = false;
        egui::Window::new("Game Settings")
            .open(&mut open)
            .resizable(false)
            .show(ui, |ui| {
                ui.label("Chunk size in world units; set to 0 to disable chunking.");
                ui.horizontal(|ui| {
                    ui.label("2D");
                    ui.add(
                        egui::DragValue::new(&mut self.draft_chunk_size_2d)
                            .speed(0.1)
                            .range(0.0..=f32::MAX),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("3D");
                    ui.add(
                        egui::DragValue::new(&mut self.draft_chunk_size_3d)
                            .speed(0.1)
                            .range(0.0..=f32::MAX),
                    );
                });
                ui.horizontal(|ui| {
                    apply = ui.button("Apply").clicked();
                    revert = ui.button("Revert").clicked();
                });
            });
        self.game_settings_open.set(open);

        if revert {
            self.draft_chunk_size_2d = self.game_chunk_size_2d;
            self.draft_chunk_size_3d = self.game_chunk_size_3d;
        }
        if apply {
            let chunk_size_2d = valid_chunk_size(self.draft_chunk_size_2d);
            let chunk_size_3d = valid_chunk_size(self.draft_chunk_size_3d);
            self.draft_chunk_size_2d = chunk_size_2d;
            self.draft_chunk_size_3d = chunk_size_3d;
            if chunk_size_2d != self.game_chunk_size_2d || chunk_size_3d != self.game_chunk_size_3d
            {
                self.game_chunk_size_2d = chunk_size_2d;
                self.game_chunk_size_3d = chunk_size_3d;
                self.pending_commands
                    .borrow_mut()
                    .push(EditorCommand::SetChunkSizes {
                        chunk_size_2d,
                        chunk_size_3d,
                    });
            }
        }
    }
}

fn valid_chunk_size(chunk_size: f32) -> f32 {
    if chunk_size.is_finite() {
        chunk_size.max(0.0)
    } else {
        0.0
    }
}

impl Game for EngineEditor {
    const DEFAULT_WINDOW_SETTINGS: WindowSettings = WindowSettings::windowed(1920, 1080);
    const ANTI_ALIASING: engine::core::render::AntiAliasing =
        engine::core::render::AntiAliasing::Fxaa;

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
        self.game_chunk_size_2d = <Self as Game>::CHUNK_SIZE_2D;
        self.game_chunk_size_3d = <Self as Game>::CHUNK_SIZE_3D;
        self.draft_chunk_size_2d = self.game_chunk_size_2d;
        self.draft_chunk_size_3d = self.game_chunk_size_3d;

        let initial_selection = scene.objects().find(|root| {
            root.name() != EDITOR_UI_ROOT_NAME && root.name() != EDITOR_VIEWPORT_ROOT_NAME
        });
        let mut viewport = scene.create_object(EDITOR_VIEWPORT_ROOT_NAME);
        viewport.add_component(Viewport::new());
        viewport.add_component(ViewportScene);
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
        *self.selected_object.borrow_mut() = initial_selection;
        Ok(())
    }

    fn take_editor_commands(&mut self) -> Vec<EditorCommand> {
        std::mem::take(&mut *self.pending_commands.borrow_mut())
    }

    fn editor_object_created(&mut self, object: &Object) {
        *self.selected_object.borrow_mut() = Some(object.clone_handle());
    }

    fn editor_command_result(&mut self, message: &str, result: Result<(), String>) {
        if message == "Scene restored" && result.is_ok() {
            self.play_snapshot = None;
            *self.selected_object.borrow_mut() = self.scene_tree_root.clone();
        }
        let status = match result {
            Ok(()) => message.to_owned(),
            Err(error) => format!("{message}: {error}"),
        };
        self.push_console_line(&status);
        *self.status.borrow_mut() = status;
    }

    fn egui_viewport_rect(&self) -> Option<egui::Rect> {
        self.viewport_rect
    }

    fn update(
        &mut self,
        _scene: &Scene,
        _input: &Input,
        delta: Duration,
        diagnostics: &engine::FrameDiagnostics,
    ) {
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
            };
            if let Some(mut widget) = button.get_component_mut::<EguiWidget>() {
                widget.set_toggle_button_selected(selected);
            }
        }
    }

    fn egui_ui(&mut self, ui: &mut egui::Ui, scene: &Scene) {
        self.viewport_rect = None;
        if let Some(inspector) = &self.inspector_widget
            && let Some(mut widget) = inspector.get_component_mut::<EguiWidget>()
        {
            widget.set_component_options(component_option_names());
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
        self.viewport_rect =
            scene.egui_ui_with_editor_state(ui, &mut selected, self.scene_tree_root.as_ref());
        self.draw_game_settings(ui);
        *self.selected_object.borrow_mut() = selected;
        self.process_scene_tree_requests(scene);
        self.process_file_explorer_request();
        self.process_component_request();
        self.process_inspector_requests(scene);
        self.process_playback_action(scene);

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
                input.smooth_scroll_delta.y,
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
        if !secondary_down {
            self.editor_camera_looking = false;
        } else if secondary_pressed
            && viewport_rect
                .is_some_and(|rect| hover_position.is_some_and(|pos| rect.contains(pos)))
        {
            self.editor_camera_looking = true;
        }
        if self.editor_camera_looking {
            self.update_editor_camera(
                Vector2::new(pointer_delta.x, pointer_delta.y),
                scroll_delta,
                movement_keys,
                shift,
            );
        }
    }
}

fn main() -> Result<()> {
    let project_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let script_library = script_runtime::built_library_path(&project_root);
    if script_library.is_file()
        && let Err(error) = script_runtime::load_latest(&project_root)
    {
        log::warn!("Could not load compiled Rust scripts: {error}");
    }
    engine::run(EngineEditor::default())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use cgmath::Vector2;

    use super::{
        EngineEditor, FramePerformanceAccumulator, component_definitions,
        plan_component_requirements,
    };
    use engine::core::{
        components::viewport::{Viewport, ViewportScene},
        scene::{ComponentType, Scene},
        transform::Transform3D,
    };
    use std::time::Duration;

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
        incompatible_object.add_component(engine::core::transform::Transform2D::new());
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
        game_viewport.add_component(Viewport::new());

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
}
