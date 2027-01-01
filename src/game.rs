// SPDX-License-Identifier: MPL-2.0
use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail};
use cgmath::Vector3;
use serde::{Deserialize, Serialize};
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
    Gizmos,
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
    /// Save a scene object and its descendants as a scene asset.
    SaveObjectScene { path: PathBuf, object: Object },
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
    /// Restore a previous editor scene state without changing the scene source.
    UndoScene {
        serialized: String,
        preserved_roots: Vec<Object>,
    },
    /// Restore the next editor scene state after an undo.
    RedoScene {
        serialized: String,
        preserved_roots: Vec<Object>,
    },
    /// Restore a previously visited editor scene and its original asset context.
    RestoreSceneAtSource {
        serialized: String,
        source_path: Option<PathBuf>,
        source_is_local: bool,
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
    /// Replace a linked scene wrapper with its local root objects.
    MakePrefabLocal { instance: Object },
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
    /// Validate, persist, and apply project-wide settings.
    SetProjectSettings(ProjectSettings),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Built-in object templates available in the editor.
pub enum EditorObjectKind {
    Empty,
    Cube,
    Sphere,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
/// Windowed or borderless-fullscreen display mode.
pub enum WindowMode {
    #[default]
    Windowed,
    Fullscreen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

/// Scene to open when the project starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupScene {
    GameDefault,
    None,
    File(String),
}

/// Persistent settings shared by the editor and game runtime.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectSettings {
    pub name: String,
    pub startup_scene: StartupScene,
    pub window: WindowSettings,
    pub anti_aliasing: AntiAliasing,
    pub chunk_size_2d: f32,
    pub chunk_size_3d: f32,
    pub chunk_render_distance: u32,
    pub fixed_update_hz: u32,
    #[serde(default = "default_physics_interpolation_3d")]
    pub physics_interpolation_3d: bool,
    pub gravity_2d: [f32; 2],
    pub gravity_3d: [f32; 3],
}

fn default_physics_interpolation_3d() -> bool {
    true
}

impl ProjectSettings {
    pub const FILE_NAME: &'static str = "project.fproj";

    pub fn for_game<G: Game>() -> Self {
        Self {
            name: "My Fractal Engine Game".to_string(),
            startup_scene: if G::DEFAULT_SCENE_PATH.is_some() {
                StartupScene::GameDefault
            } else {
                StartupScene::None
            },
            window: G::DEFAULT_WINDOW_SETTINGS,
            anti_aliasing: G::ANTI_ALIASING,
            chunk_size_2d: Self::default_chunk_size(G::CHUNK_SIZE_2D),
            chunk_size_3d: Self::default_chunk_size(G::CHUNK_SIZE_3D),
            chunk_render_distance: G::CHUNK_RENDER_DISTANCE,
            fixed_update_hz: G::FIXED_UPDATE_HZ.max(1),
            physics_interpolation_3d: default_physics_interpolation_3d(),
            gravity_2d: [0.0, -9.81],
            gravity_3d: [0.0, -9.81, 0.0],
        }
    }

    pub fn validate(&self) -> Result<()> {
        if !self.window.is_valid() {
            bail!("Window width and height must be greater than zero");
        }
        if [self.chunk_size_2d, self.chunk_size_3d]
            .iter()
            .any(|size| !size.is_finite() || *size < 0.0)
        {
            bail!("Chunk sizes must be finite and non-negative");
        }
        if self.fixed_update_hz == 0 {
            bail!("Fixed update rate must be greater than zero");
        }
        if self
            .gravity_2d
            .iter()
            .chain(&self.gravity_3d)
            .any(|v| !v.is_finite())
        {
            bail!("Gravity values must be finite");
        }
        if matches!(&self.startup_scene, StartupScene::File(path) if path.trim().is_empty()) {
            bail!("Startup scene path cannot be empty");
        }
        Ok(())
    }

    fn default_chunk_size(size: f32) -> f32 {
        if size.is_finite() && size > 0.0 {
            size
        } else {
            0.0
        }
    }

    pub fn load_or_default<G: Game>(path: impl AsRef<std::path::Path>) -> Result<Self> {
        let settings = Self::load_optional(path)?.unwrap_or_else(Self::for_game::<G>);
        settings.validate()?;
        Ok(settings)
    }

    /// Loads and validates settings if the file exists.
    pub fn load_optional(path: impl AsRef<std::path::Path>) -> Result<Option<Self>> {
        let path = path.as_ref();
        #[cfg(not(target_arch = "wasm32"))]
        let packaged_text = if crate::core::resource_pack::mounted()
            && path.file_name() == Some(std::ffi::OsStr::new(Self::FILE_NAME))
        {
            Some(
                crate::core::resource_pack::read_project_text(std::path::Path::new(
                    Self::FILE_NAME,
                ))
                .context("Cannot read packaged project settings")?,
            )
        } else {
            None
        };
        #[cfg(target_arch = "wasm32")]
        let packaged_text: Option<String> = None;
        let text = if let Some(text) = packaged_text {
            text
        } else {
            match std::fs::read_to_string(path) {
                Ok(text) => text,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    match std::fs::symlink_metadata(path) {
                        Err(metadata_error)
                            if metadata_error.kind() == std::io::ErrorKind::NotFound =>
                        {
                            return Ok(None);
                        }
                        Err(metadata_error) => {
                            return Err(metadata_error).with_context(|| {
                                format!("Cannot inspect project settings '{}'", path.display())
                            });
                        }
                        Ok(_) => {
                            return Err(error).with_context(|| {
                                format!("Cannot read project settings '{}'", path.display())
                            });
                        }
                    }
                }
                Err(error) => {
                    return Err(error).with_context(|| {
                        format!("Cannot read project settings '{}'", path.display())
                    });
                }
            }
        };
        let settings = ron::de::from_str::<Self>(&text)
            .with_context(|| format!("Cannot parse project settings '{}'", path.display()))?;
        settings
            .validate()
            .with_context(|| format!("Invalid project settings '{}'", path.display()))?;
        Ok(Some(settings))
    }

    pub fn save(&self, path: impl AsRef<std::path::Path>) -> Result<()> {
        self.validate()?;
        let path = path.as_ref();
        #[cfg(not(target_arch = "wasm32"))]
        if crate::core::resource_pack::mounted()
            && path.file_name() == Some(std::ffi::OsStr::new(Self::FILE_NAME))
        {
            anyhow::bail!("Packaged project settings are read-only");
        }
        let text = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::new())?;
        crate::core::file_io::write_atomic(path, text.as_bytes())
            .with_context(|| format!("Cannot save project settings '{}'", path.display()))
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
    pub gizmos_enabled: bool,
}

/// Game lifecycle hooks. Connectable signals are reserved for runtime events
/// such as collision notifications.
pub trait Game: 'static {
    /// Title of the native game window.
    const WINDOW_TITLE: &'static str = "Fractal Engine Runtime";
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

    /// Requests that the host close its window after the current frame.
    fn should_quit(&self) -> bool {
        false
    }

    /// Returns whether a window close request may exit immediately.
    fn request_close(&mut self) -> bool {
        true
    }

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

    /// Notifies the host when project settings are loaded or successfully applied.
    fn project_settings_changed(&mut self, _settings: &ProjectSettings) {}

    /// Handles a startup scene load failure. The default aborts startup.
    fn startup_scene_load_failed(&mut self, error: anyhow::Error) -> Result<()> {
        Err(error)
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

    /// Notifies the editor immediately after a scene was successfully saved.
    fn editor_scene_saved(&mut self, _scene: &Scene, _path: &std::path::Path) {}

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
    fn egui_ui(&mut self, ui: &mut egui::Ui, scene: &Scene) {
        scene.egui_ui(ui);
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

#[cfg(test)]
mod tests {
    use super::*;

    struct ConfiguredGame;

    impl Game for ConfiguredGame {
        const ANTI_ALIASING: AntiAliasing = AntiAliasing::Fxaa;
        const CHUNK_SIZE_2D: f32 = 12.0;
        const CHUNK_SIZE_3D: f32 = 24.0;
        const CHUNK_RENDER_DISTANCE: u32 = 3;
        const FIXED_UPDATE_HZ: u32 = 120;
        const DEFAULT_WINDOW_SETTINGS: WindowSettings = WindowSettings::fullscreen(800, 600);
    }

    #[test]
    fn project_settings_default_to_the_game_configuration() {
        let settings = ProjectSettings::for_game::<ConfiguredGame>();
        assert_eq!(settings.startup_scene, StartupScene::None);
        assert_eq!(settings.window, WindowSettings::fullscreen(800, 600));
        assert_eq!(settings.anti_aliasing, AntiAliasing::Fxaa);
        assert_eq!(
            (settings.chunk_size_2d, settings.chunk_size_3d),
            (12.0, 24.0)
        );
        assert_eq!(settings.chunk_render_distance, 3);
        assert_eq!(settings.fixed_update_hz, 120);
        assert_eq!(settings.gravity_2d, [0.0, -9.81]);
        assert_eq!(settings.gravity_3d, [0.0, -9.81, 0.0]);
    }

    #[test]
    fn game_configured_default_scene_remains_supported() {
        struct GameWithDefaultScene;

        impl Game for GameWithDefaultScene {
            const DEFAULT_SCENE_PATH: Option<&'static str> = Some("main.fscn");
        }

        assert_eq!(
            ProjectSettings::for_game::<GameWithDefaultScene>().startup_scene,
            StartupScene::GameDefault
        );
        assert_eq!(
            ron::from_str::<StartupScene>("GameDefault").unwrap(),
            StartupScene::GameDefault
        );
    }

    #[test]
    fn project_settings_persist_and_invalid_changes_do_not_overwrite() {
        let path = std::env::temp_dir().join(format!(
            "fractal-project-settings-{}-{}.fproj",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut settings = ProjectSettings::for_game::<ConfiguredGame>();
        settings.startup_scene = StartupScene::File("levels/first.fscn".to_owned());
        settings.gravity_2d = [1.0, -4.5];
        settings.gravity_3d = [1.0, -5.0, 2.0];
        settings.physics_interpolation_3d = false;
        settings.save(&path).unwrap();
        assert_eq!(
            ProjectSettings::load_or_default::<ConfiguredGame>(&path).unwrap(),
            settings
        );
        let saved = std::fs::read_to_string(&path).unwrap();
        settings.fixed_update_hz = 0;
        assert!(settings.save(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
        std::fs::write(&path, "invalid settings").unwrap();
        assert!(ProjectSettings::load_or_default::<ConfiguredGame>(&path).is_err());
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            ProjectSettings::load_or_default::<ConfiguredGame>(&path).unwrap(),
            ProjectSettings::for_game::<ConfiguredGame>()
        );
    }

    #[test]
    fn older_project_settings_keep_3d_interpolation_enabled() {
        let settings = ProjectSettings::for_game::<ConfiguredGame>();
        let serialized = ron::to_string(&settings).unwrap();
        let legacy = serialized.replace("physics_interpolation_3d:true,", "");
        assert_ne!(legacy, serialized);
        assert!(
            ron::from_str::<ProjectSettings>(&legacy)
                .unwrap()
                .physics_interpolation_3d
        );
    }
}
