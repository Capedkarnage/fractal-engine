use std::{path::PathBuf, time::Duration};

use anyhow::Result;
use cgmath::Vector3;
use winit::dpi::PhysicalSize;

use crate::core::{
    input::Input,
    physics::{PhysicsWorld2D, PhysicsWorld3D},
    render::{AntiAliasing, FpsStats},
    scene::{Component, Object, Scene},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
/// Runtime update mode controlled by an editor or host application.
pub enum SimulationState {
    #[default]
    Stopped,
    Running,
    Paused,
}

/// Commands for scene editing that the engine applies between game and scene updates.
pub enum EditorCommand {
    /// Persist the scene while omitting editor-only objects by name.
    SaveScene {
        path: PathBuf,
        excluded_objects: Vec<String>,
    },
    /// Load a filesystem scene and reattach the supplied editor UI roots.
    LoadScene {
        path: PathBuf,
        preserved_roots: Vec<Object>,
    },
    /// Add a hierarchy node without adding any components.
    CreateChild { parent: Object, name: String },
    /// Create an empty, cube, or sphere node at a parent-relative position.
    CreateObject {
        parent: Object,
        name: String,
        kind: EditorObjectKind,
        position: Vector3<f32>,
    },
    /// Add a unit cube with a transform and mesh to the hierarchy.
    CreateCube { parent: Object, name: String },
    /// Detach an object and its descendants from the scene.
    DestroyObject(Object),
    /// Attach a concrete component to an object.
    AddComponent {
        object: Object,
        name: String,
        component: Box<dyn Component>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Built-in object templates available in the editor.
pub enum EditorObjectKind {
    Empty,
    Cube,
    Sphere,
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
    /// Global chunk size for all 2D transforms. Set to 0 to disable chunk movement.
    const CHUNK_SIZE_2D: i32 = 0;
    /// Global chunk size for all 3D transforms. Set to 0 to disable chunk movement.
    const CHUNK_SIZE_3D: i32 = 0;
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

    /// Notifies the game after a successful scene mutation or load.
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

    fn update(
        &mut self,
        _scene: &Scene,
        _input: &Input,
        _delta: Duration,
        _diagnostics: &FrameDiagnostics,
    ) {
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
