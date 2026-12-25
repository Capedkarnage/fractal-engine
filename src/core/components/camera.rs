use serde::{Deserialize, Serialize};
use std::any::Any;

use crate::core::{
    scene::{Component, ComponentType},
    transform::{Transform2D, Transform3D},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraMode {
    TwoD,
    ThreeD,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Camera {
    mode: CameraMode,
    active: bool,
    fov_y_degrees: f32,
    #[serde(default = "default_orthographic_size")]
    orthographic_size: f32,
    aspect_ratio: f32,
    near: f32,
    far: f32,
}

impl Camera {
    pub fn new(aspect_ratio: f32) -> Self {
        Self::new_3d(aspect_ratio)
    }

    pub fn new_2d(aspect_ratio: f32) -> Self {
        Self::new_with_mode(aspect_ratio, CameraMode::TwoD)
    }

    pub fn new_3d(aspect_ratio: f32) -> Self {
        Self::new_with_mode(aspect_ratio, CameraMode::ThreeD)
    }

    pub fn mode(&self) -> CameraMode {
        self.mode
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn set_active(&mut self, active: bool) {
        self.active = active;
    }

    pub fn fov_y_degrees(&self) -> f32 {
        self.fov_y_degrees
    }

    /// Returns the vertical world-space span of a 2D orthographic camera.
    pub fn orthographic_size(&self) -> f32 {
        if self.orthographic_size.is_finite() && self.orthographic_size > 0.0 {
            self.orthographic_size
        } else {
            default_orthographic_size()
        }
    }

    pub fn set_orthographic_size(&mut self, size: f32) {
        if size.is_finite() && size > 0.0 {
            self.orthographic_size = size;
        }
    }

    pub fn aspect_ratio(&self) -> f32 {
        self.aspect_ratio
    }

    pub fn set_aspect_ratio(&mut self, aspect_ratio: f32) {
        if aspect_ratio > 0.0 {
            self.aspect_ratio = aspect_ratio;
        }
    }

    pub fn near(&self) -> f32 {
        self.near
    }

    pub fn far(&self) -> f32 {
        self.far
    }

    fn new_with_mode(aspect_ratio: f32, mode: CameraMode) -> Self {
        Self {
            mode,
            active: true,
            fov_y_degrees: 45.0,
            orthographic_size: default_orthographic_size(),
            aspect_ratio,
            near: 0.1,
            far: 1000.0,
        }
    }
}

fn default_orthographic_size() -> f32 {
    10.0
}

#[typetag::serde(name = "engine.camera")]
impl Component for Camera {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn required_components(&self) -> Vec<ComponentType> {
        match self.mode {
            CameraMode::TwoD => vec![ComponentType::of::<Transform2D>()],
            CameraMode::ThreeD => vec![ComponentType::of::<Transform3D>()],
        }
    }

    fn incompatible_components(&self) -> Vec<ComponentType> {
        match self.mode {
            CameraMode::TwoD => vec![ComponentType::of::<Transform3D>()],
            CameraMode::ThreeD => vec![ComponentType::of::<Transform2D>()],
        }
    }
}
