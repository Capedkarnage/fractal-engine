// SPDX-License-Identifier: MPL-2.0
mod components;
mod world2d;
mod world3d;

pub use components::{
    Collider2D, Collider3D, ColliderShape2D, ColliderShape3D, CollisionPair, RigidBody2D,
    RigidBody3D, StaticBody2D, StaticBody3D,
};
pub use world2d::PhysicsWorld2D;
pub use world3d::PhysicsWorld3D;
