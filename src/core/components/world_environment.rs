// SPDX-License-Identifier: MPL-2.0
use std::any::Any;

use cgmath::Vector3;
use serde::{Deserialize, Serialize};

use crate::core::scene::Component;
#[cfg(feature = "editor")]
use crate::core::scene::ComponentField;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ToneMapping {
    Linear,
    Reinhard,
    Aces,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FogSettings {
    color: Vector3<f32>,
    start: f32,
    end: f32,
}

impl FogSettings {
    pub fn new(color: Vector3<f32>, start: f32, end: f32) -> Self {
        let start = if start.is_finite() {
            start.max(0.0)
        } else {
            0.0
        };
        let end = if end.is_finite() {
            end.max(start + 0.001)
        } else {
            start + 0.001
        };
        Self { color, start, end }
    }

    pub fn color(&self) -> Vector3<f32> {
        self.color
    }

    pub fn start(&self) -> f32 {
        self.start
    }

    pub fn end(&self) -> f32 {
        self.end
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct WorldEnvironment {
    background_color: Vector3<f32>,
    ambient_color: Vector3<f32>,
    ambient_energy: f32,
    fog: Option<FogSettings>,
    tone_mapping: ToneMapping,
    exposure: f32,
    brightness: f32,
    contrast: f32,
    saturation: f32,
}

impl WorldEnvironment {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn background_color(&self) -> Vector3<f32> {
        self.background_color
    }

    pub fn set_background_color(&mut self, color: Vector3<f32>) {
        self.background_color = color;
    }

    pub fn ambient_color(&self) -> Vector3<f32> {
        self.ambient_color
    }

    pub fn set_ambient_color(&mut self, color: Vector3<f32>) {
        self.ambient_color = color;
    }

    pub fn ambient_energy(&self) -> f32 {
        self.ambient_energy
    }

    pub fn set_ambient_energy(&mut self, energy: f32) {
        self.ambient_energy = energy.max(0.0);
    }

    pub fn fog(&self) -> Option<FogSettings> {
        self.fog
    }

    pub fn set_fog(&mut self, fog: Option<FogSettings>) {
        self.fog = fog;
    }

    pub fn tone_mapping(&self) -> ToneMapping {
        self.tone_mapping
    }

    pub fn set_tone_mapping(&mut self, tone_mapping: ToneMapping) {
        self.tone_mapping = tone_mapping;
    }

    pub fn exposure(&self) -> f32 {
        self.exposure
    }

    pub fn set_exposure(&mut self, exposure: f32) {
        if exposure.is_finite() {
            self.exposure = exposure;
        }
    }

    pub fn set_color_adjustments(&mut self, brightness: f32, contrast: f32, saturation: f32) {
        self.brightness = brightness.max(0.0);
        self.contrast = contrast.max(0.0);
        self.saturation = saturation.max(0.0);
    }

    pub fn color_adjustments(&self) -> (f32, f32, f32) {
        (self.brightness, self.contrast, self.saturation)
    }
}

impl Default for WorldEnvironment {
    fn default() -> Self {
        Self {
            background_color: Vector3::new(0.1, 0.2, 0.3),
            ambient_color: Vector3::new(1.0, 1.0, 1.0),
            ambient_energy: 0.1,
            fog: None,
            tone_mapping: ToneMapping::Linear,
            exposure: 0.0,
            brightness: 1.0,
            contrast: 1.0,
            saturation: 1.0,
        }
    }
}

#[typetag::serde(name = "engine.world_environment")]
impl Component for WorldEnvironment {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    #[cfg(feature = "editor")]
    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        vec![ComponentField::custom("Environment", |ui| {
            crate::core::components::ui::component_properties::draw_world_environment(ui, self, 0);
        })]
    }
}
