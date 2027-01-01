// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::core::render::AntiAliasing;
use winit::{event_loop::EventLoop, platform::x11::EventLoopBuilderExtX11, window::Window};

#[derive(Default)]
struct TestGame {
    commands: Vec<EditorCommand>,
    last_error: Option<String>,
}

impl Game for TestGame {
    fn take_editor_commands(&mut self) -> Vec<EditorCommand> {
        std::mem::take(&mut self.commands)
    }

    fn editor_command_result(&mut self, _message: &str, result: Result<(), String>) {
        self.last_error = result.err();
    }
}

#[test]
#[ignore = "requires a working X11 display and GPU"]
#[allow(deprecated)]
fn project_settings_apply_and_survive_scene_loading() {
    let event_loop = EventLoop::builder()
        .with_x11()
        .with_any_thread(true)
        .build()
        .unwrap();
    let window = Arc::new(
        event_loop
            .create_window(Window::default_attributes().with_visible(false))
            .unwrap(),
    );
    let initial = ProjectSettings::for_game::<TestGame>();
    let mut state =
        pollster::block_on(State::new(window, TestGame::default(), initial, false)).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "fractal-project-runtime-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    let settings_path = directory.join("project.fproj");
    let scene_path = directory.join("test.fscn");
    let mut saved_scene = Scene::new();
    let object = saved_scene.create_object("Loaded object");
    let mut transform = Transform3D::new();
    transform.set_chunk_size(0.0);
    transform.override_position(Vector3::new(21.0, 0.0, 0.0));
    object.add_component(transform);
    saved_scene.save(&scene_path).unwrap();

    let mut settings = ProjectSettings::for_game::<TestGame>();
    settings.startup_scene = StartupScene::File(scene_path.to_string_lossy().into_owned());
    settings.anti_aliasing = AntiAliasing::Fxaa;
    settings.chunk_size_3d = 8.0;
    settings.chunk_render_distance = 4;
    settings.fixed_update_hz = 90;
    settings.gravity_2d = [1.0, -4.0];
    settings.gravity_3d = [2.0, -6.0, 1.0];
    state
        .apply_project_settings(settings.clone(), &settings_path)
        .unwrap();
    assert_eq!(state.renderer.anti_aliasing(), AntiAliasing::Fxaa);
    assert_eq!(state.physics_2d.gravity(), settings.gravity_2d);
    assert_eq!(state.physics_3d.gravity(), settings.gravity_3d);
    assert_eq!(state.settings, settings);
    assert_eq!(
        ProjectSettings::load_or_default::<TestGame>(&settings_path).unwrap(),
        settings
    );
    state.game.commands.push(EditorCommand::LoadScene {
        path: scene_path.clone(),
        preserved_roots: Vec::new(),
    });
    state.process_editor_commands();
    assert!(state.game.last_error.is_none());
    assert_eq!(state.physics_2d.gravity(), settings.gravity_2d);
    assert_eq!(state.physics_3d.gravity(), settings.gravity_3d);
    let object = state.scene.find_object("Loaded object").unwrap();
    let transform = object.get_component::<Transform3D>().unwrap();
    assert_eq!(transform.chunk_size(), 8.0);
    assert_eq!(transform.chunk().x, 3);
    assert_eq!(transform.position().x, -3.0);
    drop(transform);

    state.game.commands.push(EditorCommand::LoadScene {
        path: directory.join("missing.fscn"),
        preserved_roots: Vec::new(),
    });
    state.process_editor_commands();
    assert!(state.game.last_error.is_some());
    assert!(state.scene.find_object("Loaded object").is_some());

    let first = state.scene.create_object("First viewport");
    first.add_component(crate::core::components::viewport::Viewport::for_target(
        &first,
    ));
    first.add_component(crate::core::components::ui::EguiWidget::viewport());
    let second = state.scene.create_object("Second viewport");
    second.add_component(crate::core::components::viewport::Viewport::for_target(
        &second,
    ));
    second.add_component(crate::core::components::ui::EguiWidget::viewport());
    let mut frame = crate::core::components::ui::ViewportUiFrame::default();
    frame.rects.insert(first.identity(), egui::Rect::EVERYTHING);
    frame
        .rects
        .insert(second.identity(), egui::Rect::EVERYTHING);
    crate::core::components::ui::set_viewport_ui_frame(&state.egui_context, frame);
    let mut incompatible = settings.clone();
    incompatible.anti_aliasing = AntiAliasing::Taa;
    assert!(
        state
            .apply_project_settings(incompatible, &settings_path)
            .is_err()
    );
    assert_eq!(state.settings, settings);

    let mut invalid = settings.clone();
    invalid.fixed_update_hz = 0;
    assert!(
        state
            .apply_project_settings(invalid, &settings_path)
            .is_err()
    );
    assert_eq!(state.settings, settings);
    assert_eq!(
        ProjectSettings::load_or_default::<TestGame>(&settings_path).unwrap(),
        settings
    );
    let prefab_path = directory.join("prefab.fscn");
    let source_path = directory.join("source.fscn");
    let moved_dir = directory.join("moved");
    std::fs::create_dir(&moved_dir).unwrap();
    let moved_path = moved_dir.join("copy.fscn");
    let mut prefab = Scene::new();
    prefab.create_object("Prefab contents");
    prefab.save(&prefab_path).unwrap();
    crate::core::scene::serialize::SceneData {
        children: vec![crate::core::scene::serialize::ObjectData {
            id: None,
            local_scopes: Vec::new(),
            name: "Prefab instance".to_owned(),
            children: Vec::new(),
            components: Vec::new(),
            prefab_path: Some("prefab.fscn".to_owned()),
        }],
    }
    .save_ron(&source_path)
    .unwrap();
    state.game.commands.push(EditorCommand::LoadScene {
        path: source_path.clone(),
        preserved_roots: Vec::new(),
    });
    state.process_editor_commands();
    assert!(state.game.last_error.is_none());
    assert!(state.scene.find_object("Prefab contents").is_some());
    state
        .game
        .commands
        .push(EditorCommand::SaveSceneExcludingRoots {
            path: moved_path.clone(),
            excluded_roots: Vec::new(),
        });
    state.process_editor_commands();
    assert!(state.game.last_error.is_none());
    state.game.commands.push(EditorCommand::LoadScene {
        path: moved_path.clone(),
        preserved_roots: Vec::new(),
    });
    state.process_editor_commands();
    assert!(
        state.game.last_error.is_none(),
        "{:?}",
        state.game.last_error
    );
    assert!(state.scene.find_object("Prefab contents").is_some());

    let window = state.window.clone();
    drop(state);
    let loaded = ProjectSettings::load_or_default::<TestGame>(&settings_path).unwrap();
    let restarted =
        pollster::block_on(State::new(window, TestGame::default(), loaded, true)).unwrap();
    assert!(restarted.scene.find_object("Loaded object").is_some());
    assert_eq!(restarted.physics_3d.gravity(), settings.gravity_3d);
    assert_eq!(restarted.renderer.anti_aliasing(), settings.anti_aliasing);
    assert_eq!(
        restarted
            .scene
            .find_object("Loaded object")
            .unwrap()
            .get_component::<Transform3D>()
            .unwrap()
            .chunk_size(),
        settings.chunk_size_3d
    );
    drop(restarted);
    std::fs::remove_file(settings_path).unwrap();
    std::fs::remove_file(scene_path).unwrap();
    std::fs::remove_file(prefab_path).unwrap();
    std::fs::remove_file(source_path).unwrap();
    std::fs::remove_file(moved_path).unwrap();
    std::fs::remove_dir(moved_dir).unwrap();
    std::fs::remove_dir(directory).unwrap();
}
