use anyhow::Result;
use cgmath::{Vector2, Vector3};
use engine::{
    Game, WindowSettings, core::{
        components::{
            camera::Camera, ui::{UiFrame, UiLayout, UiScrollFrame, UiSize, UiViewport}, viewport::Viewport, world_environment::WorldEnvironment,
        }, scene::Scene, transform::Transform3D,
    },
};

struct EngineEditor;

impl EngineEditor {
    const EDITOR_UI_BG: [f32; 4] = [0.01, 0.01, 0.01, 1.0];
    const EDITOR_UI_FG1: [f32; 4] = [0.015, 0.015, 0.015, 1.0];
    const EDITOR_UI_FG2: [f32; 4] = [0.02, 0.02, 0.02, 1.0];
}


impl Game for EngineEditor {
    const CHUNK_SIZE_2D: f32 = 0.0;
    const CHUNK_SIZE_3D: f32 = 0.0;
    const CHUNK_RENDER_DISTANCE: u32 = 0;
    const DEFAULT_WINDOW_SETTINGS: WindowSettings = WindowSettings::windowed(1920, 1080);
    //const DEFAULT_SCENE_PATH: Option<&'static str> = Some("engine.fscn");
    const ANTI_ALIASING: engine::core::render::AntiAliasing =
        engine::core::render::AntiAliasing::Fxaa;


    fn initialize(
        &mut self,
        scene: &mut Scene,
        _window_size: winit::dpi::PhysicalSize<u32>,
        _physics_2d: &engine::core::physics::PhysicsWorld2D,
        _physics_3d: &engine::core::physics::PhysicsWorld3D,
    ) -> Result<()> {
        let mut viewport = scene.create_object("Editor Viewport");
        viewport.add_component(Viewport::new());
        let mut viewport_layout =
            UiLayout::new(UiSize::from_scale(0.5, 0.05), UiSize::from_scale(0.6, 0.55));
        viewport_layout.set_anchor_point(Vector2::new(0.5, 0.0));
        viewport.add_component(viewport_layout);
        viewport.add_component(UiViewport::new());
        viewport.add_component(WorldEnvironment::new());

        let editor_camera = viewport.create_object("Editor Camera");
        let mut camera_transform = Transform3D::new();
        camera_transform.override_position(Vector3::new(0.0, 0.0, 3.0));
        editor_camera.add_component(camera_transform);
        editor_camera.add_component(Camera::new_3d(16.0 / 9.0));

        let mut right_pannel = scene.create_object("Right Editor Pannel");
        let mut right_pannel_layout =
            UiLayout::new(UiSize::from_scale(1.0, 0.0), UiSize::from_scale(0.2, 1.0));
        right_pannel_layout.set_anchor_point(Vector2::new(1.0, 0.0));
        right_pannel.add_component(right_pannel_layout);
        right_pannel.add_component(UiFrame::new(EngineEditor::EDITOR_UI_BG));

        let scene_tree = right_pannel.create_object("Editor Scene Tree");
        let mut scene_tree_layout = UiLayout::new(UiSize::from_scale(0.9, 0.05), UiSize::from_scale(0.8, 0.49));
        scene_tree_layout.set_anchor_point(Vector2::new(1.0, 0.0));
        scene_tree.add_component(scene_tree_layout);
        scene_tree.add_component(UiFrame::new(EngineEditor::EDITOR_UI_FG1));


        let left_pannel = scene.create_object("Left Editor Pannel");
        let mut left_pannel_layout =
            UiLayout::new(UiSize::from_scale(0.0, 0.0), UiSize::from_scale(0.2, 1.0));
        left_pannel_layout.set_anchor_point(Vector2::new(0.0, 0.0));
        left_pannel.add_component(left_pannel_layout);
        left_pannel.add_component(UiFrame::new(EngineEditor::EDITOR_UI_BG));

        let top_bar = scene.create_object("Left Editor Pannel");
        let mut top_bar_layout =
            UiLayout::new(UiSize::from_scale(0.5, 0.0), UiSize::from_scale(0.6, 0.05));
        top_bar_layout.set_anchor_point(Vector2::new(0.5, 0.0));
        top_bar.add_component(top_bar_layout);
        top_bar.add_component(UiFrame::new(EngineEditor::EDITOR_UI_BG));

        let bottom_pannel = scene.create_object("Left Editor Pannel");
        let mut bottom_pannel_layout =
            UiLayout::new(UiSize::from_scale(0.5, 1.0), UiSize::from_scale(0.6, 0.45));
        bottom_pannel_layout.set_anchor_point(Vector2::new(0.5, 1.0));
        bottom_pannel.add_component(bottom_pannel_layout);
        bottom_pannel.add_component(UiFrame::new(EngineEditor::EDITOR_UI_BG));

        Ok(())
    }
}

fn main() -> Result<()> {
    engine::run(EngineEditor)
}
