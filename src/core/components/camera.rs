// SPDX-License-Identifier: MPL-2.0
use serde::{Deserialize, Serialize};
use std::any::Any;

#[cfg(feature = "editor")]
use crate::core::scene::ComponentField;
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

    pub fn set_mode(&mut self, mode: CameraMode) {
        self.mode = mode;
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

    pub fn set_fov_y_degrees(&mut self, fov_y_degrees: f32) {
        if fov_y_degrees.is_finite() {
            self.fov_y_degrees = fov_y_degrees.clamp(1.0, 179.0);
        }
    }

    /// Horizontal FOV in degrees derived from `fov_y_degrees` and `aspect_ratio`.
    pub fn fov_x_degrees(&self) -> f32 {
        let aspect = self.valid_aspect_ratio();
        let half_y = self.fov_y_degrees.to_radians() * 0.5;
        (2.0 * (half_y.tan() * aspect).atan())
            .to_degrees()
            .clamp(1.0, 179.0)
    }

    /// Updates `fov_y_degrees` so horizontal FOV matches `fov_x_degrees` for the current aspect ratio.
    pub fn set_fov_x_degrees(&mut self, fov_x_degrees: f32) {
        if !fov_x_degrees.is_finite() {
            return;
        }
        let aspect = self.valid_aspect_ratio();
        let clamped_x = fov_x_degrees.clamp(1.0, 179.0);
        let half_x = clamped_x.to_radians() * 0.5;
        let fov_y = (2.0 * (half_x.tan() / aspect).atan()).to_degrees();
        self.set_fov_y_degrees(fov_y);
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
        if aspect_ratio.is_finite() && aspect_ratio > 0.0 {
            self.aspect_ratio = aspect_ratio;
        }
    }

    pub fn near(&self) -> f32 {
        self.near
    }

    pub fn far(&self) -> f32 {
        self.far
    }

    pub fn set_near(&mut self, near: f32) {
        if near.is_finite() && near > 0.0 {
            self.near = near.min((self.far - 0.001).max(0.001));
        }
    }

    pub fn set_far(&mut self, far: f32) {
        if far.is_finite() {
            self.far = far.max(self.near + 0.001);
        }
    }

    fn valid_aspect_ratio(&self) -> f32 {
        if self.aspect_ratio.is_finite() && self.aspect_ratio > 0.0 {
            self.aspect_ratio
        } else {
            16.0 / 9.0
        }
    }

    fn new_with_mode(aspect_ratio: f32, mode: CameraMode) -> Self {
        Self {
            mode,
            active: true,
            fov_y_degrees: 58.72,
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

    #[cfg(feature = "editor")]
    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        let camera_ptr: *mut Camera = self;
        vec![ComponentField::custom("Projection", move |ui| {
            let camera = unsafe { &mut *camera_ptr };
            crate::core::components::ui::component_properties::draw_camera(ui, camera, 0);
        })]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspector_setters_keep_camera_projection_values_valid() {
        let mut camera = Camera::new_3d(16.0 / 9.0);
        camera.set_fov_y_degrees(200.0);
        camera.set_near(2.0);
        camera.set_far(1.0);
        camera.set_aspect_ratio(f32::NAN);

        assert_eq!(camera.fov_y_degrees(), 179.0);
        assert!(camera.near() > 0.0);
        assert!(camera.far() > camera.near());
        assert_eq!(camera.aspect_ratio(), 16.0 / 9.0);

        let original_y = camera.fov_y_degrees();
        let fov_x = camera.fov_x_degrees();
        camera.set_fov_x_degrees(fov_x);
        assert!((camera.fov_y_degrees() - original_y).abs() < 0.01);

        camera.set_fov_x_degrees(110.0);
        assert!((camera.fov_x_degrees() - 110.0).abs() < 0.05);

        camera.set_mode(CameraMode::TwoD);
        camera.set_orthographic_size(4.0);
        assert_eq!(camera.mode(), CameraMode::TwoD);
        assert_eq!(camera.orthographic_size(), 4.0);
    }
}
