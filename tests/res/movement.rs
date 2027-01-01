// SPDX-License-Identifier: MIT
use std::{any::Any, time::Duration};

use serde::{Deserialize, Serialize};

use crate::core::{
    components::script_runtime::{ScriptComponent, register_script_component},
    scene::{ComponentField, ComponentType, Object},
    transform::Transform3D,
};

#[derive(Deserialize, Serialize)]
pub struct Movement {
    pub speed: f32,
    #[serde(default)]
    label: String,
    #[serde(default)]
    custom_clicked: bool,
}

impl Default for Movement {
    fn default() -> Self {
        Self {
            speed: 1.0,
            label: "Fixture value".to_owned(),
            custom_clicked: false,
        }
    }
}

pub const COMPONENT_NAME: &str = "Test Movement";

fn factor() -> f32 {
    option_env!("FRACTAL_TEST_FACTOR")
        .unwrap_or("1")
        .parse()
        .unwrap()
}

impl ScriptComponent for Movement {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn required_components(&self) -> Vec<ComponentType> {
        vec![ComponentType::of::<Transform3D>()]
    }

    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        vec![
            ComponentField::float("Speed", &mut self.speed),
            ComponentField::text("Label", &mut self.label),
            ComponentField::custom("Custom", |ui| {
                if ui.button("Script custom control").clicked() {
                    self.custom_clicked = true;
                }
            }),
        ]
    }

    fn start(&mut self, object: &Object) {
        let weak = object.downgrade();
        let factor = factor();
        object.activated().connect(move |_| {
            let Some(object) = weak.upgrade() else {
                return;
            };
            object.set_name(format!("Activated by script {factor}"));
            if let Some(mut transform) = object.get_component_mut::<Transform3D>() {
                transform.translate_position(cgmath::Vector3::new(0.0, 0.0, factor));
            }
        });
    }

    fn update(&mut self, object: &Object, delta: Duration) {
        assert_ne!(object.name(), "Panic", "test script panic");
        assert!(
            object
                .get_component::<Transform3D>()
                .unwrap()
                .position()
                .x
                .is_finite()
        );
        if let Some(mut transform) = object.get_component_mut::<Transform3D>() {
            transform.translate_position(cgmath::Vector3::new(
                self.speed * factor() * delta.as_secs_f32(),
                0.0,
                0.0,
            ));
            transform.add_rotation(cgmath::Vector3::new(
                0.0,
                self.speed * factor() * delta.as_secs_f32(),
                0.0,
            ));
        }
    }

    fn fixed_update(&mut self, object: &Object, delta: Duration) {
        if let Some(mut transform) = object.get_component_mut::<Transform3D>() {
            transform.translate_position(cgmath::Vector3::new(0.0, delta.as_secs_f32(), 0.0));
        }
    }
}

register_script_component!(Movement);
