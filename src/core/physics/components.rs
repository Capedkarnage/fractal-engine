// SPDX-License-Identifier: MPL-2.0
use std::any::Any;

use serde::{Deserialize, Serialize};

#[cfg(feature = "editor")]
use crate::core::scene::ComponentField;
use crate::core::{
    scene::Object,
    scene::{Component, ComponentType},
    transform::{Transform2D, Transform3D},
};

/// The two objects involved in a collision event.
#[derive(Clone)]
pub struct CollisionPair {
    pub first: Object,
    pub second: Object,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ColliderShape2D {
    Ball { radius: f32 },
    Cuboid { half_extents: [f32; 2] },
    Capsule { half_height: f32, radius: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ColliderShape3D {
    Ball { radius: f32 },
    Cuboid { half_extents: [f32; 3] },
    CapsuleY { half_height: f32, radius: f32 },
    Cylinder { half_height: f32, radius: f32 },
    Cone { half_height: f32, radius: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Collider2D {
    shape: ColliderShape2D,
    #[serde(default)]
    offset_position: [f32; 2],
    #[serde(default)]
    offset_rotation: f32,
    friction: f32,
    restitution: f32,
}

impl Collider2D {
    pub fn ball(radius: f32) -> Self {
        Self::new(ColliderShape2D::Ball { radius })
    }

    pub fn cuboid(half_extents: [f32; 2]) -> Self {
        Self::new(ColliderShape2D::Cuboid { half_extents })
    }

    pub fn capsule(half_height: f32, radius: f32) -> Self {
        Self::new(ColliderShape2D::Capsule {
            half_height,
            radius,
        })
    }

    pub fn shape(&self) -> ColliderShape2D {
        sanitize_shape_2d(self.shape)
    }

    pub fn set_shape(&mut self, shape: ColliderShape2D) {
        self.shape = sanitize_shape_2d(shape);
    }

    pub fn offset_position(&self) -> [f32; 2] {
        self.offset_position.map(|value| finite_or(value, 0.0))
    }

    pub fn set_offset_position(&mut self, position: [f32; 2]) {
        self.offset_position = position.map(|value| finite_or(value, 0.0));
    }

    /// Returns the local Z-axis rotation offset in radians.
    pub fn offset_rotation(&self) -> f32 {
        finite_or(self.offset_rotation, 0.0)
    }

    /// Sets the local Z-axis rotation offset in radians.
    pub fn set_offset_rotation(&mut self, rotation: f32) {
        self.offset_rotation = finite_or(rotation, 0.0);
    }

    pub fn friction(&self) -> f32 {
        finite_nonnegative(self.friction, 0.5)
    }

    pub fn restitution(&self) -> f32 {
        finite_clamp(self.restitution, 0.0, 1.0, 0.0)
    }

    pub fn set_friction(&mut self, friction: f32) {
        self.friction = finite_nonnegative(friction, 0.5);
    }

    pub fn set_restitution(&mut self, restitution: f32) {
        self.restitution = finite_clamp(restitution, 0.0, 1.0, 0.0);
    }

    fn new(shape: ColliderShape2D) -> Self {
        Self {
            shape: sanitize_shape_2d(shape),
            offset_position: [0.0; 2],
            offset_rotation: 0.0,
            friction: 0.5,
            restitution: 0.0,
        }
    }
}

#[typetag::serde(name = "engine.collider2d")]
impl Component for Collider2D {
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
        vec![ComponentField::custom("Collider", |ui| {
            crate::core::components::ui::component_properties::draw_collider_2d(ui, self, 0);
        })]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Collider3D {
    shape: ColliderShape3D,
    #[serde(default)]
    offset_position: [f32; 3],
    #[serde(default)]
    offset_rotation: [f32; 3],
    friction: f32,
    restitution: f32,
}

impl Collider3D {
    pub fn ball(radius: f32) -> Self {
        Self::new(ColliderShape3D::Ball { radius })
    }

    pub fn cuboid(half_extents: [f32; 3]) -> Self {
        Self::new(ColliderShape3D::Cuboid { half_extents })
    }

    pub fn capsule_y(half_height: f32, radius: f32) -> Self {
        Self::new(ColliderShape3D::CapsuleY {
            half_height,
            radius,
        })
    }

    pub fn cylinder(half_height: f32, radius: f32) -> Self {
        Self::new(ColliderShape3D::Cylinder {
            half_height,
            radius,
        })
    }

    pub fn cone(half_height: f32, radius: f32) -> Self {
        Self::new(ColliderShape3D::Cone {
            half_height,
            radius,
        })
    }

    pub fn shape(&self) -> ColliderShape3D {
        sanitize_shape_3d(self.shape)
    }

    pub fn set_shape(&mut self, shape: ColliderShape3D) {
        self.shape = sanitize_shape_3d(shape);
    }

    pub fn offset_position(&self) -> [f32; 3] {
        self.offset_position.map(|value| finite_or(value, 0.0))
    }

    pub fn set_offset_position(&mut self, position: [f32; 3]) {
        self.offset_position = position.map(|value| finite_or(value, 0.0));
    }

    /// Returns the local XYZ Euler rotation offset in radians.
    pub fn offset_rotation(&self) -> [f32; 3] {
        self.offset_rotation.map(|value| finite_or(value, 0.0))
    }

    /// Sets the local XYZ Euler rotation offset in radians.
    pub fn set_offset_rotation(&mut self, rotation: [f32; 3]) {
        self.offset_rotation = rotation.map(|value| finite_or(value, 0.0));
    }

    pub fn friction(&self) -> f32 {
        finite_nonnegative(self.friction, 0.5)
    }

    pub fn restitution(&self) -> f32 {
        finite_clamp(self.restitution, 0.0, 1.0, 0.0)
    }

    pub fn set_friction(&mut self, friction: f32) {
        self.friction = finite_nonnegative(friction, 0.5);
    }

    pub fn set_restitution(&mut self, restitution: f32) {
        self.restitution = finite_clamp(restitution, 0.0, 1.0, 0.0);
    }

    fn new(shape: ColliderShape3D) -> Self {
        Self {
            shape: sanitize_shape_3d(shape),
            offset_position: [0.0; 3],
            offset_rotation: [0.0; 3],
            friction: 0.5,
            restitution: 0.0,
        }
    }
}

#[typetag::serde(name = "engine.collider3d")]
impl Component for Collider3D {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn required_components(&self) -> Vec<ComponentType> {
        vec![ComponentType::of::<Transform3D>()]
    }

    fn incompatible_components(&self) -> Vec<ComponentType> {
        vec![ComponentType::of::<Transform2D>()]
    }

    #[cfg(feature = "editor")]
    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        vec![ComponentField::custom("Collider", |ui| {
            crate::core::components::ui::component_properties::draw_collider_3d(ui, self, 0);
        })]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigidBody2D {
    linear_velocity: [f32; 2],
    angular_velocity: f32,
    gravity_scale: f32,
    mass: f32,
}

impl RigidBody2D {
    pub fn new() -> Self {
        Self {
            linear_velocity: [0.0; 2],
            angular_velocity: 0.0,
            gravity_scale: 1.0,
            mass: 1.0,
        }
    }

    pub fn linear_velocity(&self) -> [f32; 2] {
        self.linear_velocity.map(|value| finite_or(value, 0.0))
    }

    pub fn set_linear_velocity(&mut self, velocity: [f32; 2]) {
        self.linear_velocity = velocity.map(|value| finite_or(value, 0.0));
    }

    pub fn angular_velocity(&self) -> f32 {
        finite_or(self.angular_velocity, 0.0)
    }

    pub fn set_angular_velocity(&mut self, velocity: f32) {
        self.angular_velocity = finite_or(velocity, 0.0);
    }

    pub fn gravity_scale(&self) -> f32 {
        finite_or(self.gravity_scale, 1.0)
    }

    pub fn set_gravity_scale(&mut self, scale: f32) {
        self.gravity_scale = finite_or(scale, 1.0);
    }

    pub fn mass(&self) -> f32 {
        finite_positive(self.mass, 1.0)
    }

    pub fn set_mass(&mut self, mass: f32) {
        self.mass = finite_positive(mass, 1.0);
    }
}

impl Default for RigidBody2D {
    fn default() -> Self {
        Self::new()
    }
}

#[typetag::serde(name = "engine.rigidbody2d")]
impl Component for RigidBody2D {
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
        vec![
            ComponentType::of::<StaticBody2D>(),
            ComponentType::of::<RigidBody3D>(),
            ComponentType::of::<StaticBody3D>(),
        ]
    }

    #[cfg(feature = "editor")]
    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        vec![ComponentField::custom("Physics", |ui| {
            crate::core::components::ui::component_properties::draw_rigid_body_2d(ui, self);
        })]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StaticBody2D;

#[typetag::serde(name = "engine.staticbody2d")]
impl Component for StaticBody2D {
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
        vec![
            ComponentType::of::<RigidBody2D>(),
            ComponentType::of::<RigidBody3D>(),
            ComponentType::of::<StaticBody3D>(),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigidBody3D {
    linear_velocity: [f32; 3],
    angular_velocity: [f32; 3],
    gravity_scale: f32,
    mass: f32,
}

impl RigidBody3D {
    pub fn new() -> Self {
        Self {
            linear_velocity: [0.0; 3],
            angular_velocity: [0.0; 3],
            gravity_scale: 1.0,
            mass: 1.0,
        }
    }

    pub fn linear_velocity(&self) -> [f32; 3] {
        self.linear_velocity.map(|value| finite_or(value, 0.0))
    }

    pub fn set_linear_velocity(&mut self, velocity: [f32; 3]) {
        self.linear_velocity = velocity.map(|value| finite_or(value, 0.0));
    }

    pub fn angular_velocity(&self) -> [f32; 3] {
        self.angular_velocity.map(|value| finite_or(value, 0.0))
    }

    pub fn set_angular_velocity(&mut self, velocity: [f32; 3]) {
        self.angular_velocity = velocity.map(|value| finite_or(value, 0.0));
    }

    pub fn gravity_scale(&self) -> f32 {
        finite_or(self.gravity_scale, 1.0)
    }

    pub fn set_gravity_scale(&mut self, scale: f32) {
        self.gravity_scale = finite_or(scale, 1.0);
    }

    pub fn mass(&self) -> f32 {
        finite_positive(self.mass, 1.0)
    }

    pub fn set_mass(&mut self, mass: f32) {
        self.mass = finite_positive(mass, 1.0);
    }
}

impl Default for RigidBody3D {
    fn default() -> Self {
        Self::new()
    }
}

#[typetag::serde(name = "engine.rigidbody3d")]
impl Component for RigidBody3D {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn required_components(&self) -> Vec<ComponentType> {
        vec![ComponentType::of::<Transform3D>()]
    }

    fn incompatible_components(&self) -> Vec<ComponentType> {
        vec![
            ComponentType::of::<StaticBody3D>(),
            ComponentType::of::<RigidBody2D>(),
            ComponentType::of::<StaticBody2D>(),
        ]
    }

    #[cfg(feature = "editor")]
    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        vec![ComponentField::custom("Physics", |ui| {
            crate::core::components::ui::component_properties::draw_rigid_body_3d(ui, self);
        })]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StaticBody3D;

#[typetag::serde(name = "engine.staticbody3d")]
impl Component for StaticBody3D {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn required_components(&self) -> Vec<ComponentType> {
        vec![ComponentType::of::<Transform3D>()]
    }

    fn incompatible_components(&self) -> Vec<ComponentType> {
        vec![
            ComponentType::of::<RigidBody3D>(),
            ComponentType::of::<RigidBody2D>(),
            ComponentType::of::<StaticBody2D>(),
        ]
    }
}

fn sanitize_shape_2d(shape: ColliderShape2D) -> ColliderShape2D {
    match shape {
        ColliderShape2D::Ball { radius } => ColliderShape2D::Ball {
            radius: finite_positive(radius, 0.5),
        },
        ColliderShape2D::Cuboid { half_extents } => ColliderShape2D::Cuboid {
            half_extents: half_extents.map(|value| finite_positive(value, 0.5)),
        },
        ColliderShape2D::Capsule {
            half_height,
            radius,
        } => ColliderShape2D::Capsule {
            half_height: finite_nonnegative(half_height, 0.5),
            radius: finite_positive(radius, 0.5),
        },
    }
}

fn sanitize_shape_3d(shape: ColliderShape3D) -> ColliderShape3D {
    match shape {
        ColliderShape3D::Ball { radius } => ColliderShape3D::Ball {
            radius: finite_positive(radius, 0.5),
        },
        ColliderShape3D::Cuboid { half_extents } => ColliderShape3D::Cuboid {
            half_extents: half_extents.map(|value| finite_positive(value, 0.5)),
        },
        ColliderShape3D::CapsuleY {
            half_height,
            radius,
        } => ColliderShape3D::CapsuleY {
            half_height: finite_nonnegative(half_height, 0.5),
            radius: finite_positive(radius, 0.5),
        },
        ColliderShape3D::Cylinder {
            half_height,
            radius,
        } => ColliderShape3D::Cylinder {
            half_height: finite_positive(half_height, 0.5),
            radius: finite_positive(radius, 0.5),
        },
        ColliderShape3D::Cone {
            half_height,
            radius,
        } => ColliderShape3D::Cone {
            half_height: finite_positive(half_height, 0.5),
            radius: finite_positive(radius, 0.5),
        },
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn finite_nonnegative(value: f32, fallback: f32) -> f32 {
    finite_or(value, fallback).max(0.0)
}

fn finite_positive(value: f32, fallback: f32) -> f32 {
    let value = finite_or(value, fallback);
    if value > 0.0 { value } else { fallback }
}

fn finite_clamp(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    finite_or(value, fallback).clamp(min, max)
}
