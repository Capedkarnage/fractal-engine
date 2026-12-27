use std::{path::PathBuf, time::Duration};

use anyhow::Result;
use cgmath::Vector3;
use winit::dpi::PhysicalSize;

use crate::core::{
    input::Input,
    physics::{PhysicsWorld2D, PhysicsWorld3D},
    render::{AntiAliasing, FpsStats},
    scene::{Component, ComponentType, Object, Scene},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
/// Runtime update mode controlled by an editor or host application.
pub enum SimulationState {
    #[default]
    Stopped,
    Running,
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderMode {
    Wireframe,
    ColliderView,
    WireframeOverlay,
}

/// Commands for scene editing that the engine applies between game and scene updates.
pub enum EditorCommand {
    /// Persist the scene while omitting editor-only objects by name.
    SaveScene {
        path: PathBuf,
        excluded_objects: Vec<String>,
    },
    /// Persist the game scene while omitting the supplied editor-only roots.
    SaveSceneExcludingRoots {
        path: PathBuf,
        excluded_roots: Vec<Object>,
    },
    /// Load a filesystem scene and reattach the supplied editor objects.
    LoadScene {
        path: PathBuf,
        preserved_roots: Vec<Object>,
    },
    /// Restore a serialized scene snapshot and reattach editor-only roots.
    RestoreScene {
        serialized: String,
        preserved_roots: Vec<Object>,
    },
    /// Create an empty, cube, or sphere node at a parent-relative position.
    CreateObject {
        parent: Object,
        name: String,
        kind: EditorObjectKind,
        position: Vector3<f32>,
    },
    /// Create an empty object at the scene root.
    CreateRootObject { name: String },
    /// Add a unit cube with a transform and mesh to the hierarchy.
    CreateCube { parent: Object, name: String },
    /// Detach an object and its descendants from the scene.
    DestroyObject(Object),
    /// Change an object's name.
    RenameObject { object: Object, name: String },
    /// Attach a concrete component to an object.
    AddComponent {
        object: Object,
        name: String,
        component: Box<dyn Component>,
    },
    /// Remove a component from an object.
    RemoveComponent {
        object: Object,
        component_type: ComponentType,
    },
    /// Load a model asset onto an object and prepare its material overrides.
    LoadMeshAsset { object: Object, asset_path: String },
    /// Instantiate a prefab asset under an object already in the scene.
    InstantiatePrefab { parent: Object, prefab_path: String },
    /// Reparent an object under another object, or to the scene root.
    ReparentObject {
        object: Object,
        new_parent: Option<Object>,
    },
    /// Load assets changed by an inspector edit before the next render.
    PrepareSceneAssets,
    /// Toggle an editor rendering diagnostic.
    ToggleRenderMode(RenderMode),
    /// Update the global chunk size and rebase transforms without moving them in world space.
    SetChunkSizes {
        chunk_size_2d: f32,
        chunk_size_3d: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Built-in object templates available in the editor.
pub enum EditorObjectKind {
    Empty,
    Cube,
    Sphere,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
/// Windowed or borderless-fullscreen display mode.
pub enum WindowMode {
    #[default]
    Windowed,
    Fullscreen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Physical-pixel window size and display mode.
pub struct WindowSettings {
    /// Windowed width in physical pixels; retained while fullscreen.
    pub width: u32,
    /// Windowed height in physical pixels; retained while fullscreen.
    pub height: u32,
    pub mode: WindowMode,
}

impl WindowSettings {
    pub const DEFAULT: Self = Self::windowed(1920, 1080);

    pub const fn windowed(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            mode: WindowMode::Windowed,
        }
    }

    pub const fn fullscreen(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            mode: WindowMode::Fullscreen,
        }
    }

    pub const fn is_valid(self) -> bool {
        self.width > 0 && self.height > 0
    }
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A window configuration requested by the game.
pub enum WindowCommand {
    SetSettings(WindowSettings),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FrameDiagnostics {
    pub fps: f32,
    pub fps_stats: Option<FpsStats>,
    pub wireframe_enabled: bool,
    pub collider_view_enabled: bool,
    pub wireframe_overlay_enabled: bool,
}

/// Game lifecycle hooks. Connectable signals are reserved for runtime events
/// such as collision notifications.
pub trait Game: 'static {
    /// Optional default scene resource loaded by the engine before `initialize`.
    const DEFAULT_SCENE_PATH: Option<&'static str> = None;
    /// Anti-aliasing mode selected by the engine during startup.
    const ANTI_ALIASING: AntiAliasing = AntiAliasing::None;
    /// Global 2D chunk size in world units. Non-positive values disable chunk movement.
    const CHUNK_SIZE_2D: f32 = 0.0;
    /// Global 3D chunk size in world units. Non-positive values disable chunk movement.
    const CHUNK_SIZE_3D: f32 = 0.0;
    /// Number of chunks rendered on each axis around the camera's chunk.
    /// Zero renders only objects in the same chunk; a zero chunk size disables culling.
    const CHUNK_RENDER_DISTANCE: u32 = 0;
    /// Initial size and display mode for the native window.
    const DEFAULT_WINDOW_SETTINGS: WindowSettings = WindowSettings::DEFAULT;
    /// Number of fixed updates per second.
    const FIXED_UPDATE_HZ: u32 = 60;

    /// Returns whether runtime scene and physics updates should currently run.
    fn simulation_state(&self) -> SimulationState {
        SimulationState::Running
    }

    /// Hands pending scene-editing operations to the engine.
    fn take_editor_commands(&mut self) -> Vec<EditorCommand> {
        Vec::new()
    }

    /// Hands pending window changes to the engine for application outside the event callback.
    fn take_window_commands(&mut self) -> Vec<WindowCommand> {
        Vec::new()
    }

    /// Notifies the game after initial setup and each successful editor command that changes the scene.
    fn scene_changed(&mut self, scene: &Scene) {
        self.scene_edited(scene);
    }

    /// Compatibility hook called by the default [`Game::scene_changed`] implementation.
    fn scene_edited(&mut self, _scene: &Scene) {}

    /// Notifies the game when the editor creates an object.
    fn editor_object_created(&mut self, _object: &Object) {}

    /// Reports an editor command's outcome for display or logging by the game.
    fn editor_command_result(&mut self, _message: &str, _result: Result<(), String>) {}

    fn initialize(
        &mut self,
        _scene: &mut Scene,
        _window_size: PhysicalSize<u32>,
        _physics_2d: &PhysicsWorld2D,
        _physics_3d: &PhysicsWorld3D,
    ) -> Result<()> {
        Ok(())
    }

    /// Updates the game with the scene currently loaded by the engine.
    fn update(
        &mut self,
        _scene: &Scene,
        _input: &Input,
        _delta: Duration,
        _diagnostics: &FrameDiagnostics,
    ) {
    }

    /// Draws the game's immediate-mode interface for this frame.
    fn egui_ui(&mut self, _ui: &mut egui::Ui, _scene: &Scene) {}

    /// Overrides the scene viewport's surface rectangle using egui points.
    fn egui_viewport_rect(&self) -> Option<egui::Rect> {
        None
    }

    fn fixed_update(
        &mut self,
        _scene: &Scene,
        _input: &Input,
        _physics_2d: &mut PhysicsWorld2D,
        _physics_3d: &mut PhysicsWorld3D,
        _delta: Duration,
    ) {
    }

    fn resize(&mut self, _scene: &Scene, _width: u32, _height: u32) {}
}
