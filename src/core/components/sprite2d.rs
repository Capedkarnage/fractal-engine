// SPDX-License-Identifier: MPL-2.0
use std::{any::Any, rc::Rc};

use cgmath::Vector2;
use serde::{Deserialize, Serialize};

#[cfg(feature = "editor")]
use crate::core::scene::ComponentField;
use crate::core::{
    render::Texture,
    scene::{Component, ComponentType},
    transform::{Transform2D, Transform3D},
};

#[derive(Serialize, Deserialize)]
/// A textured or solid-color rectangle rendered by a 2D camera.
pub struct Sprite2D {
    size: Vector2<f32>,
    color: [f32; 4],
    #[serde(default)]
    z_index: i32,
    image_path: Option<String>,
    #[serde(skip)]
    texture: Option<Rc<Texture>>,
}

impl Sprite2D {
    pub fn new(size: Vector2<f32>) -> Self {
        Self {
            size: sanitize_size(size),
            color: [1.0; 4],
            z_index: 0,
            image_path: None,
            texture: None,
        }
    }

    pub fn from_image(size: Vector2<f32>, image_path: impl Into<String>) -> Self {
        let mut sprite = Self::new(size);
        sprite.image_path = Some(image_path.into());
        sprite
    }

    pub fn size(&self) -> Vector2<f32> {
        sanitize_size(self.size)
    }

    pub fn set_size(&mut self, size: Vector2<f32>) {
        self.size = sanitize_size(size);
    }

    pub fn color(&self) -> [f32; 4] {
        sanitize_color(self.color)
    }

    pub fn set_color(&mut self, color: [f32; 4]) {
        self.color = sanitize_color(color);
    }

    pub fn z_index(&self) -> i32 {
        self.z_index
    }

    pub fn set_z_index(&mut self, z_index: i32) {
        self.z_index = z_index;
    }

    pub fn image_path(&self) -> Option<&str> {
        self.image_path.as_deref()
    }

    pub fn set_image_path(&mut self, image_path: Option<String>) {
        self.image_path = image_path;
        self.texture = None;
    }

    pub fn texture(&self) -> Option<&Rc<Texture>> {
        self.texture.as_ref()
    }

    pub fn set_texture(&mut self, texture: Rc<Texture>) {
        self.texture = Some(texture);
    }
}

#[typetag::serde(name = "engine.sprite2d")]
impl Component for Sprite2D {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn required_components(&self) -> Vec<ComponentType> {
        vec![ComponentType::of::<Transform2D>()]
    }

    fn incompatible_components(&self) -> Vec<ComponentType> {
        vec![ComponentType::of::<Transform3D>()]
    }

    #[cfg(feature = "editor")]
    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        vec![ComponentField::custom("Sprite", |ui| {
            crate::core::components::ui::component_properties::draw_sprite(ui, self);
        })]
    }
}

fn sanitize_size(size: Vector2<f32>) -> Vector2<f32> {
    Vector2::new(
        finite_or(size.x, 1.0).max(0.0),
        finite_or(size.y, 1.0).max(0.0),
    )
}

fn sanitize_color(color: [f32; 4]) -> [f32; 4] {
    color.map(|value| finite_or(value, 1.0).clamp(0.0, 1.0))
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}
