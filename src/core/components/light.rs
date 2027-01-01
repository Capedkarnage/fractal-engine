// SPDX-License-Identifier: MPL-2.0
use std::any::Any;

use cgmath::Vector3;
use serde::{Deserialize, Serialize};

#[cfg(feature = "editor")]
use crate::core::scene::ComponentField;
use crate::core::{
    scene::{Component, ComponentType},
    transform::Transform3D,
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum LightType {
    Ambient,
    Directional,
    Point {
        range: f32,
    },
    Spot {
        range: f32,
        inner_angle_degrees: f32,
        outer_angle_degrees: f32,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Light {
    light_type: LightType,
    color: Vector3<f32>,
    intensity: f32,
}

impl Light {
    pub fn new(light_type: LightType, color: Vector3<f32>, intensity: f32) -> Self {
        Self {
            light_type,
            color,
            intensity,
        }
    }

    pub fn ambient(color: Vector3<f32>, intensity: f32) -> Self {
        Self::new(LightType::Ambient, color, intensity)
    }

    pub fn directional(color: Vector3<f32>, intensity: f32) -> Self {
        Self::new(LightType::Directional, color, intensity)
    }

    pub fn point(color: Vector3<f32>, intensity: f32, range: f32) -> Self {
        Self::new(LightType::Point { range }, color, intensity)
    }

    pub fn spot(
        color: Vector3<f32>,
        intensity: f32,
        range: f32,
        inner_angle_degrees: f32,
        outer_angle_degrees: f32,
    ) -> Self {
        Self::new(
            LightType::Spot {
                range,
                inner_angle_degrees,
                outer_angle_degrees,
            },
            color,
            intensity,
        )
    }

    pub fn light_type(&self) -> LightType {
        self.light_type
    }

    pub fn set_light_type(&mut self, light_type: LightType) {
        self.light_type = light_type;
    }

    pub fn color(&self) -> Vector3<f32> {
        self.color
    }

    pub fn set_color(&mut self, color: Vector3<f32>) {
        self.color = color;
    }

    pub fn intensity(&self) -> f32 {
        self.intensity
    }

    pub fn set_intensity(&mut self, intensity: f32) {
        self.intensity = intensity;
    }
}

#[typetag::serde(name = "engine.light")]
impl Component for Light {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn required_components(&self) -> Vec<ComponentType> {
        match self.light_type {
            LightType::Ambient => Vec::new(),
            LightType::Directional | LightType::Point { .. } | LightType::Spot { .. } => {
                vec![ComponentType::of::<Transform3D>()]
            }
        }
    }

    #[cfg(feature = "editor")]
    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        vec![ComponentField::custom("Lighting", |ui| {
            crate::core::components::ui::component_properties::draw_light(ui, self, 0);
        })]
    }
}
