// SPDX-License-Identifier: MPL-2.0
#![cfg(not(target_arch = "wasm32"))]

use std::{path::Path, process::Command, time::Duration};

use fractal_engine_runtime::core::{
    components::{script_runtime, ui::EguiWidget},
    scene::{ComponentType, Scene},
    transform::Transform3D,
};

fn count_script_files(directory: &Path) -> usize {
    std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                count_script_files(&path)
            } else if path.is_file()
                && path
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
            {
                1
            } else {
                0
            }
        })
        .sum()
}

#[test]
fn project_scripts_compile_and_register_as_components() {
    let project_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    script_runtime::compile_scripts(project_root).expect("compile project scripts");
    let count = script_runtime::load_latest(project_root).expect("load project scripts");
    let names = script_runtime::component_names();
    assert_eq!(count, count_script_files(&project_root.join("res")));
    assert_eq!(names.len(), count);
    for name in &names {
        assert!(
            script_runtime::create_component(name).unwrap().is_some(),
            "component '{name}' can be created"
        );
    }
    println!("Available script components: {names:?}");
}

fn build_fixture(project_root: &Path, factor: &str) {
    let mut command = Command::new(env!("CARGO"));
    command.args(["build", "-p", "fractal-script-fixture", "--lib"]);
    if cfg!(feature = "editor") {
        command.args(["--features", "fractal-script-fixture/editor"]);
    }
    let status = command
        .args(script_runtime::compile_profile_args())
        .env("FRACTAL_TEST_FACTOR", factor)
        .current_dir(project_root)
        .status()
        .expect("run cargo to build the script fixture");
    assert!(status.success(), "script fixture build failed");
}

#[test]
fn scripts_access_engine_components_and_reload_callbacks() {
    let project_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let extension = std::env::consts::DLL_EXTENSION;
    let prefix = std::env::consts::DLL_PREFIX;
    let fixture_path = script_runtime::built_library_path(project_root)
        .with_file_name(format!("{prefix}fractal_script_fixture.{extension}"));

    build_fixture(project_root, "1");
    assert_eq!(
        script_runtime::load_library(project_root, &fixture_path).unwrap(),
        2
    );
    {
        let mut inspector_scene = Scene::new();
        let object = inspector_scene.create_object("Script");
        object.add_boxed_component(
            script_runtime::create_component("Test Movement")
                .unwrap()
                .unwrap(),
        );
        inspector_scene
            .create_object("Inspector")
            .add_component(EguiWidget::inspector());
        let mut selected = Some(object);
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            inspector_scene.egui_ui_with_selection(ui, &mut selected);
        });
        let text = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(text.contains(&"Label"));
        assert!(text.contains(&"Fixture value"));
        assert!(text.contains(&"Script custom control"));
        let button = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "Script custom control" => {
                    Some(text.pos + egui::vec2(4.0, 5.0))
                }
                _ => None,
            })
            .unwrap();
        output.textures_delta.clear();
        for pressed in [true, false] {
            let mut output = context.run_ui(
                egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(button),
                        egui::Event::PointerButton {
                            pos: button,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::default(),
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    inspector_scene.egui_ui_with_selection(ui, &mut selected);
                },
            );
            output.textures_delta.clear();
        }
        assert!(
            ron::ser::to_string(&inspector_scene)
                .unwrap()
                .contains("custom_clicked:true")
        );
    }
    let component = script_runtime::create_component("Test Movement")
        .unwrap()
        .expect("fixture script is registered");

    let mut scene = Scene::new();
    let object = scene.create_object("Runtime Script");
    object.add_boxed_component(component);
    assert!(
        object
            .component_statuses()
            .iter()
            .any(|(_, status)| !status.is_active())
    );
    object.add_component(Transform3D::new());
    assert!(
        object
            .component_statuses()
            .iter()
            .all(|(_, status)| status.is_active())
    );

    scene.update(Duration::from_millis(500));
    scene.fixed_update(Duration::from_millis(250));
    assert_eq!(
        object.get_component::<Transform3D>().unwrap().position().x,
        0.5
    );
    assert_eq!(
        object.get_component::<Transform3D>().unwrap().position().y,
        0.25
    );
    assert!(
        (object
            .get_component::<Transform3D>()
            .unwrap()
            .rotation_euler()
            .y
            - 0.5)
            .abs()
            < 1.0e-5
    );
    object.activated().emit(&());
    assert_eq!(object.name(), "Activated by script 1");

    let mut other_scene = Scene::new();
    let parent = other_scene.create_object("Script parent");
    parent.add_component(Transform3D::new());
    parent.add_boxed_component(
        script_runtime::create_component("Test Movement")
            .unwrap()
            .unwrap(),
    );
    parent.add_boxed_component(
        script_runtime::create_component("Test Observer")
            .unwrap()
            .unwrap(),
    );
    other_scene.update(Duration::ZERO);
    other_scene.update(Duration::from_secs(1));
    assert_eq!(
        parent.get_component::<Transform3D>().unwrap().position().x,
        2.0
    );
    let removal = other_scene.create_object("Removal test");
    removal.add_component(Transform3D::new());
    removal.add_boxed_component(
        script_runtime::create_component("Test Movement")
            .unwrap()
            .unwrap(),
    );
    removal.add_boxed_component(
        script_runtime::create_component("Test Observer")
            .unwrap()
            .unwrap(),
    );
    other_scene.update(Duration::ZERO);
    assert_eq!(removal.component_statuses().len(), 2);
    let addition = other_scene.create_object("Addition test");
    addition.add_component(Transform3D::new());
    addition.add_boxed_component(
        script_runtime::create_component("Test Observer")
            .unwrap()
            .unwrap(),
    );
    other_scene.update(Duration::ZERO);
    assert_eq!(addition.component_statuses().len(), 3);
    let saved = ron::ser::to_string(&other_scene).unwrap();
    let restored: Scene = ron::de::from_str(&saved).unwrap();
    assert_eq!(
        restored
            .find_object("Addition test")
            .unwrap()
            .component_statuses()
            .len(),
        3
    );

    build_fixture(project_root, "2");
    assert_eq!(
        script_runtime::load_library(project_root, &fixture_path).unwrap(),
        2
    );
    let reload_probe = other_scene.create_object("Reload probe");
    reload_probe.add_component(Transform3D::new());
    reload_probe.add_boxed_component(
        script_runtime::create_component("Test Movement")
            .unwrap()
            .unwrap(),
    );
    reload_probe.add_boxed_component(
        script_runtime::create_component("Test Observer")
            .unwrap()
            .unwrap(),
    );
    other_scene.update(Duration::ZERO);
    other_scene.update(Duration::from_secs(1));
    assert_eq!(
        reload_probe
            .get_component::<Transform3D>()
            .unwrap()
            .position()
            .x,
        4.0
    );
    scene.update(Duration::from_millis(500));
    scene.fixed_update(Duration::from_millis(250));
    assert_eq!(
        object.get_component::<Transform3D>().unwrap().position().x,
        1.5
    );
    assert_eq!(
        object.get_component::<Transform3D>().unwrap().position().y,
        0.5
    );
    assert!(
        (object
            .get_component::<Transform3D>()
            .unwrap()
            .rotation_euler()
            .y
            - 1.5)
            .abs()
            < 1.0e-5
    );

    object.activated().emit(&());
    assert_eq!(object.name(), "Activated by script 2");
    assert_eq!(
        object.get_component::<Transform3D>().unwrap().position().z,
        3.0
    );

    let serialized = ron::ser::to_string(&scene).unwrap();
    let restored: Scene = ron::de::from_str(&serialized).unwrap();
    assert_eq!(
        restored
            .find_object("Activated by script 2")
            .unwrap()
            .component_statuses()
            .len(),
        2
    );
    assert!(object.remove_component_type(ComponentType::script("movement")));
    object.set_name("Removed");
    object.activated().emit(&());
    assert_eq!(object.name(), "Removed");

    let panic_object = scene.create_object("Panic");
    panic_object.add_component(Transform3D::new());
    panic_object.add_boxed_component(
        script_runtime::create_component("Test Movement")
            .unwrap()
            .unwrap(),
    );
    scene.update(Duration::from_millis(500));
    panic_object.set_name("Recovered");
    scene.update(Duration::from_millis(500));
    assert_eq!(
        panic_object
            .get_component::<Transform3D>()
            .unwrap()
            .position()
            .x,
        1.0
    );

    let weak = {
        let mut temporary_scene = Scene::new();
        let object = temporary_scene.create_object("Temporary");
        object.add_component(Transform3D::new());
        object.add_boxed_component(
            script_runtime::create_component("Test Movement")
                .unwrap()
                .unwrap(),
        );
        temporary_scene.update(Duration::ZERO);
        object.downgrade()
    };
    assert!(weak.upgrade().is_none());
}
