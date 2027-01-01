// SPDX-License-Identifier: MPL-2.0
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use cgmath::{Matrix3, One, SquareMatrix};

use rapier3d::{
    geometry::{ColliderHandle, CollisionEvent},
    pipeline::{ActiveEvents, ChannelEventCollector},
};
use rapier3d::{
    math::{Rotation as RapierRotation, Vector as RapierVector3},
    prelude::{ColliderBuilder, PhysicsWorld, RigidBodyBuilder, RigidBodyHandle},
};

use crate::core::{
    events::Signal,
    physics::{Collider3D, ColliderShape3D, CollisionPair, RigidBody3D, StaticBody3D},
    scene::{Object, Scene},
    transform::{ChunkPosition3D, Transform3D},
};

#[derive(Clone, Copy, PartialEq)]
struct BodySignature3D {
    dynamic: bool,
    mass: f32,
    collider: Option<Collider3D>,
}

struct BodyEntry3D {
    handle: RigidBodyHandle,
    collider_handle: Option<ColliderHandle>,
    object: Object,
    signature: BodySignature3D,
}

struct RenderTransform3D {
    object: Object,
    previous_position: ChunkPosition3D,
    current_position: ChunkPosition3D,
    previous_rotation: cgmath::Quaternion<f32>,
    current_rotation: cgmath::Quaternion<f32>,
    parent_identity: Option<usize>,
}

pub struct PhysicsWorld3D {
    rapier: PhysicsWorld,
    bodies: HashMap<usize, BodyEntry3D>,
    render_transforms: HashMap<usize, RenderTransform3D>,
    gravity: [f32; 3],
    event_handler: ChannelEventCollector,
    collision_events: Receiver<CollisionEvent>,
    collision_started: Signal<CollisionPair>,
    collision_ended: Signal<CollisionPair>,
    active_collisions: HashMap<(usize, usize), CollisionPair>,
    physics_origin: Option<ChunkPosition3D>,
}

impl PhysicsWorld3D {
    pub fn new() -> Self {
        let (collision_sender, collision_events) = channel();
        let (contact_force_sender, _contact_force_events) = channel();
        let (soft_body_tear_sender, _soft_body_tear_events) = channel();
        Self {
            rapier: PhysicsWorld::default(),
            bodies: HashMap::new(),
            render_transforms: HashMap::new(),
            gravity: [0.0, -9.81, 0.0],
            event_handler: ChannelEventCollector::new(
                collision_sender,
                contact_force_sender,
                soft_body_tear_sender,
            ),
            collision_events,
            collision_started: Signal::default(),
            collision_ended: Signal::default(),
            active_collisions: HashMap::new(),
            physics_origin: None,
        }
    }

    /// Signal fired when any two 3D colliders begin touching.
    pub fn collision_started(&self) -> Signal<CollisionPair> {
        self.collision_started.clone()
    }

    /// Signal fired when any two 3D colliders stop touching.
    pub fn collision_ended(&self) -> Signal<CollisionPair> {
        self.collision_ended.clone()
    }

    pub fn gravity(&self) -> [f32; 3] {
        self.gravity
    }

    pub fn set_gravity(&mut self, gravity: [f32; 3]) {
        self.gravity = gravity.map(|value| if value.is_finite() { value } else { 0.0 });
    }

    pub fn step(&mut self, scene: &Scene, delta: Duration) {
        let objects = scene_objects(scene);
        let mut active_ids = HashSet::new();
        let mut active_transform_ids = HashSet::new();

        for object in &objects {
            let Some(transform) = object.get_component::<Transform3D>() else {
                continue;
            };
            if !object
                .component_status::<Transform3D>()
                .is_some_and(|status| status.is_active())
            {
                continue;
            }

            let dynamic_body = object
                .component_status::<RigidBody3D>()
                .is_some_and(|status| status.is_active())
                .then(|| object.get_component::<RigidBody3D>())
                .flatten()
                .map(|body| *body);
            let static_body = object
                .component_status::<StaticBody3D>()
                .is_some_and(|status| status.is_active());
            let collider = object
                .component_status::<Collider3D>()
                .is_some_and(|status| status.is_active())
                .then(|| object.get_component::<Collider3D>())
                .flatten()
                .map(|collider| *collider);

            let identity = object.identity();
            let local_position = ChunkPosition3D::from_3d(&transform);
            let local_rotation = transform.rotation();
            let parent_identity = object.parent().map(|parent| parent.identity());
            active_transform_ids.insert(identity);
            match self.render_transforms.get_mut(&identity) {
                Some(entry)
                    if entry.parent_identity != parent_identity
                        || (dynamic_body.is_some()
                            && (entry.current_position != local_position
                                || entry.current_rotation != local_rotation)) =>
                {
                    entry.previous_position = local_position;
                    entry.current_position = local_position;
                    entry.previous_rotation = local_rotation;
                    entry.current_rotation = local_rotation;
                    entry.parent_identity = parent_identity;
                }
                Some(entry) => {
                    entry.previous_position = entry.current_position;
                    entry.current_position = local_position;
                    entry.previous_rotation = entry.current_rotation;
                    entry.current_rotation = local_rotation;
                    entry.parent_identity = parent_identity;
                }
                None => {
                    self.render_transforms.insert(
                        identity,
                        RenderTransform3D {
                            object: object.clone_handle(),
                            previous_position: local_position,
                            current_position: local_position,
                            previous_rotation: local_rotation,
                            current_rotation: local_rotation,
                            parent_identity,
                        },
                    );
                }
            }

            if dynamic_body.is_none() && !static_body && collider.is_none() {
                continue;
            }

            active_ids.insert(identity);
            let signature = BodySignature3D {
                dynamic: dynamic_body.is_some(),
                mass: dynamic_body.map_or(1.0, |body| body.mass()),
                collider,
            };
            drop(transform);
            let (world_position, body_rotation) = world_pose_3d(object);
            let physics_origin = *self.physics_origin.get_or_insert(world_position);
            let body_position = world_position.relative_to(physics_origin);

            let rebuild = self
                .bodies
                .get(&identity)
                .is_some_and(|entry| entry.signature != signature);
            if rebuild {
                self.remove_body(identity);
            }

            if !self.bodies.contains_key(&identity) {
                let builder = body_builder_3d(body_position, body_rotation, dynamic_body);
                let (handle, collider_handle) = if let Some(collider) = signature.collider {
                    let (handle, collider_handle) =
                        self.rapier.insert(builder, collider_builder_3d(collider));
                    (handle, Some(collider_handle))
                } else {
                    (self.rapier.insert_body(builder), None)
                };
                self.bodies.insert(
                    identity,
                    BodyEntry3D {
                        handle,
                        collider_handle,
                        object: object.clone_handle(),
                        signature,
                    },
                );
            }

            let handle = self.bodies[&identity].handle;
            if let Some(body_settings) = dynamic_body {
                if let Some(body) = self.rapier.bodies.get_mut(handle) {
                    let position =
                        RapierVector3::new(body_position.x, body_position.y, body_position.z);
                    let rotation = to_rapier_rotation(body_rotation);
                    if (body.translation() - position).length_squared() > 1.0e-8
                        || 1.0 - body.rotation().dot(rotation).abs() > 1.0e-6
                    {
                        body.set_translation(position, true);
                        body.set_rotation(rotation, true);
                    }

                    let velocity = body_settings.linear_velocity();
                    let linear_velocity = RapierVector3::new(velocity[0], velocity[1], velocity[2]);
                    if (body.linvel() - linear_velocity).length_squared() > 1.0e-8 {
                        body.set_linvel(linear_velocity, true);
                    }
                    let angular_velocity = body_settings.angular_velocity();
                    let angular_velocity = RapierVector3::new(
                        angular_velocity[0],
                        angular_velocity[1],
                        angular_velocity[2],
                    );
                    if (body.angvel() - angular_velocity).length_squared() > 1.0e-8 {
                        body.set_angvel(angular_velocity, true);
                    }
                    if (body.gravity_scale() - body_settings.gravity_scale()).abs() > 1.0e-5 {
                        body.set_gravity_scale(body_settings.gravity_scale(), true);
                    }
                }
            } else if let Some(body) = self.rapier.bodies.get_mut(handle) {
                let position =
                    RapierVector3::new(body_position.x, body_position.y, body_position.z);
                let rotation = to_rapier_rotation(body_rotation);
                if (body.translation() - position).length_squared() > 1.0e-8
                    || 1.0 - body.rotation().dot(rotation).abs() > 1.0e-6
                {
                    body.set_translation(position, true);
                    body.set_rotation(rotation, true);
                }
            }
        }

        let stale_ids: Vec<_> = self
            .bodies
            .keys()
            .filter(|identity| !active_ids.contains(identity))
            .copied()
            .collect();
        for identity in stale_ids {
            self.remove_body(identity);
        }
        self.render_transforms
            .retain(|identity, _| active_transform_ids.contains(identity));
        if self.bodies.is_empty() {
            self.physics_origin = None;
        }

        self.rapier.gravity = RapierVector3::new(self.gravity[0], self.gravity[1], self.gravity[2]);
        self.rapier.integration_parameters.dt = delta.as_secs_f32();
        self.rapier.step_with_events(&(), &self.event_handler);

        for object in objects {
            let identity = object.identity();
            let Some(entry) = self.bodies.get(&identity) else {
                continue;
            };
            if !entry.signature.dynamic {
                continue;
            }
            let Some(body) = self.rapier.bodies.get(entry.handle) else {
                continue;
            };
            let translation = body.translation();
            let rotation = body.rotation().to_array();
            let physics_origin = self
                .physics_origin
                .expect("active physics bodies have an origin");
            let world_position = physics_origin.translated_by(cgmath::Vector3::new(
                f64::from(translation.x),
                f64::from(translation.y),
                f64::from(translation.z),
            ));
            set_local_pose_3d(
                &object,
                world_position,
                cgmath::Quaternion::new(rotation[3], rotation[0], rotation[1], rotation[2]),
            );
            if let Some(transform) = object.get_component::<Transform3D>() {
                let entry = self
                    .render_transforms
                    .get_mut(&identity)
                    .expect("active transforms have render interpolation state");
                entry.current_position = ChunkPosition3D::from_3d(&transform);
                entry.current_rotation = transform.rotation();
            }
            if let Some(mut settings) = object.get_component_mut::<RigidBody3D>() {
                let linear_velocity = body.linvel();
                settings.set_linear_velocity([
                    linear_velocity.x,
                    linear_velocity.y,
                    linear_velocity.z,
                ]);
                let angular_velocity = body.angvel();
                settings.set_angular_velocity([
                    angular_velocity.x,
                    angular_velocity.y,
                    angular_velocity.z,
                ]);
            }
        }

        let collision_objects = self
            .bodies
            .values()
            .filter_map(|entry| {
                entry
                    .collider_handle
                    .map(|handle| (handle, entry.object.clone_handle()))
            })
            .collect();
        self.dispatch_collision_events(&collision_objects);
    }

    pub(crate) fn prepare_render_interpolation(&mut self, enabled: bool, alpha: f32) {
        if enabled {
            self.apply_render_interpolation(alpha);
        } else {
            self.reset_render_interpolation();
        }
    }

    pub(crate) fn apply_render_interpolation(&mut self, alpha: f32) {
        let alpha = f64::from(alpha.clamp(0.0, 1.0));
        for entry in self.render_transforms.values_mut() {
            let parent_identity = entry.object.parent().map(|parent| parent.identity());
            let active = entry
                .object
                .component_status::<Transform3D>()
                .is_some_and(|status| status.is_active());
            if let Some(mut transform) = entry.object.get_component_mut::<Transform3D>() {
                let position = ChunkPosition3D::from_3d(&transform);
                if !active || entry.parent_identity != parent_identity {
                    entry.previous_position = position;
                    entry.current_position = position;
                    entry.previous_rotation = transform.rotation();
                    entry.current_rotation = transform.rotation();
                    entry.parent_identity = parent_identity;
                    transform.set_render_position(None);
                    transform.set_render_rotation(None);
                    continue;
                }

                if entry.current_position != position {
                    entry.previous_position = position;
                    entry.current_position = position;
                    transform.set_render_position(None);
                } else {
                    let delta = entry
                        .current_position
                        .relative_offset(entry.previous_position);
                    transform.set_render_position(Some(
                        entry.previous_position.translated_by(delta * alpha),
                    ));
                }

                if entry.current_rotation != transform.rotation() {
                    entry.previous_rotation = transform.rotation();
                    entry.current_rotation = transform.rotation();
                    transform.set_render_rotation(None);
                } else {
                    transform.set_render_rotation(Some(
                        entry
                            .previous_rotation
                            .slerp(entry.current_rotation, alpha as f32),
                    ));
                }
            }
        }
    }

    pub(crate) fn clear_render_interpolation(&self) {
        for entry in self.render_transforms.values() {
            if let Some(mut transform) = entry.object.get_component_mut::<Transform3D>() {
                transform.set_render_position(None);
                transform.set_render_rotation(None);
            }
        }
    }

    pub(crate) fn reset_render_interpolation(&mut self) {
        for entry in self.render_transforms.values_mut() {
            entry.parent_identity = entry.object.parent().map(|parent| parent.identity());
            if let Some(mut transform) = entry.object.get_component_mut::<Transform3D>() {
                let position = ChunkPosition3D::from_3d(&transform);
                entry.previous_position = position;
                entry.current_position = position;
                entry.previous_rotation = transform.rotation();
                entry.current_rotation = transform.rotation();
                transform.set_render_position(None);
                transform.set_render_rotation(None);
            }
        }
    }

    fn remove_body(&mut self, identity: usize) {
        if let Some(entry) = self.bodies.remove(&identity) {
            self.end_collisions_for(identity);
            self.rapier.remove_body(entry.handle);
        }
    }

    fn end_collisions_for(&mut self, identity: usize) {
        let ended: Vec<_> = self
            .active_collisions
            .keys()
            .filter(|(first, second)| *first == identity || *second == identity)
            .copied()
            .collect();
        for key in ended {
            if let Some(pair) = self.active_collisions.remove(&key) {
                self.emit_collision_ended(&pair);
            }
        }
    }

    fn dispatch_collision_events(&mut self, objects: &HashMap<ColliderHandle, Object>) {
        while let Ok(event) = self.collision_events.try_recv() {
            let (started, first_handle, second_handle) = match event {
                CollisionEvent::Started(first, second, _) => (true, first, second),
                CollisionEvent::Stopped(first, second, _) => (false, first, second),
            };
            let (Some(first), Some(second)) =
                (objects.get(&first_handle), objects.get(&second_handle))
            else {
                continue;
            };
            let first_id = first.identity();
            let second_id = second.identity();
            let key = if first_id < second_id {
                (first_id, second_id)
            } else {
                (second_id, first_id)
            };

            if started {
                if self.active_collisions.contains_key(&key) {
                    continue;
                }
                let pair = CollisionPair {
                    first: first.clone_handle(),
                    second: second.clone_handle(),
                };
                self.active_collisions.insert(key, pair.clone());
                self.emit_collision_started(&pair);
            } else if let Some(pair) = self.active_collisions.remove(&key) {
                self.emit_collision_ended(&pair);
            }
        }
    }

    fn emit_collision_started(&self, pair: &CollisionPair) {
        self.collision_started.emit(pair);
        pair.first.emit_touched(&pair.second);
        pair.second.emit_touched(&pair.first);
    }

    fn emit_collision_ended(&self, pair: &CollisionPair) {
        self.collision_ended.emit(pair);
        pair.first.emit_touch_ended(&pair.second);
        pair.second.emit_touch_ended(&pair.first);
    }
}

impl Default for PhysicsWorld3D {
    fn default() -> Self {
        Self::new()
    }
}

fn body_builder_3d(
    position: cgmath::Vector3<f32>,
    rotation: cgmath::Quaternion<f32>,
    settings: Option<RigidBody3D>,
) -> RigidBodyBuilder {
    let translation = RapierVector3::new(position.x, position.y, position.z);
    if let Some(settings) = settings {
        let velocity = settings.linear_velocity();
        let angular_velocity = settings.angular_velocity();
        RigidBodyBuilder::dynamic()
            .translation(translation)
            .rotation(to_scaled_axis(rotation))
            .linvel(RapierVector3::new(velocity[0], velocity[1], velocity[2]))
            .angvel(RapierVector3::new(
                angular_velocity[0],
                angular_velocity[1],
                angular_velocity[2],
            ))
            .gravity_scale(settings.gravity_scale())
            .additional_mass(settings.mass())
    } else {
        RigidBodyBuilder::fixed()
            .translation(translation)
            .rotation(to_scaled_axis(rotation))
    }
}

fn to_rapier_rotation(rotation: cgmath::Quaternion<f32>) -> RapierRotation {
    let norm = (rotation.s * rotation.s
        + rotation.v.x * rotation.v.x
        + rotation.v.y * rotation.v.y
        + rotation.v.z * rotation.v.z)
        .sqrt();
    if !norm.is_finite() || norm <= f32::EPSILON {
        return RapierRotation::IDENTITY;
    }

    RapierRotation::from_xyzw(
        rotation.v.x / norm,
        rotation.v.y / norm,
        rotation.v.z / norm,
        rotation.s / norm,
    )
}

fn to_scaled_axis(rotation: cgmath::Quaternion<f32>) -> RapierVector3 {
    let rotation = to_rapier_rotation(rotation);
    let w = rotation.w.clamp(-1.0, 1.0);
    let angle = 2.0 * w.acos();
    let sin_half_angle = (1.0 - w * w).sqrt();
    if sin_half_angle <= f32::EPSILON {
        RapierVector3::ZERO
    } else {
        RapierVector3::new(rotation.x, rotation.y, rotation.z) * (angle / sin_half_angle)
    }
}

fn collider_builder_3d(collider: Collider3D) -> ColliderBuilder {
    let builder = match collider.shape() {
        ColliderShape3D::Ball { radius } => ColliderBuilder::ball(radius),
        ColliderShape3D::Cuboid { half_extents } => {
            ColliderBuilder::cuboid(half_extents[0], half_extents[1], half_extents[2])
        }
        ColliderShape3D::CapsuleY {
            half_height,
            radius,
        } => ColliderBuilder::capsule_y(half_height, radius),
        ColliderShape3D::Cylinder {
            half_height,
            radius,
        } => ColliderBuilder::cylinder(half_height, radius),
        ColliderShape3D::Cone {
            half_height,
            radius,
        } => ColliderBuilder::cone(half_height, radius),
    };
    let offset = collider.offset_position();
    let rotation = collider.offset_rotation();
    let rotation = cgmath::Quaternion::from(cgmath::Euler::new(
        cgmath::Rad(rotation[0]),
        cgmath::Rad(rotation[1]),
        cgmath::Rad(rotation[2]),
    ));
    builder
        .translation(RapierVector3::new(offset[0], offset[1], offset[2]))
        .rotation(to_scaled_axis(rotation))
        .active_events(ActiveEvents::COLLISION_EVENTS)
        .friction(collider.friction())
        .restitution(collider.restitution())
        .density(0.0)
}

fn scene_objects(scene: &Scene) -> Vec<Object> {
    fn collect(object: Object, objects: &mut Vec<Object>) {
        let children: Vec<_> = object.children().collect();
        objects.push(object);
        for child in children {
            collect(child, objects);
        }
    }

    let mut objects = Vec::new();
    for root in scene.objects() {
        collect(root, &mut objects);
    }
    objects
}

fn world_pose_3d(object: &Object) -> (ChunkPosition3D, cgmath::Quaternion<f32>) {
    let mut ancestors = Vec::new();
    let mut current = Some(object.clone_handle());
    while let Some(node) = current {
        current = node.parent();
        ancestors.push(node);
    }
    ancestors.reverse();

    let mut position = ChunkPosition3D::origin(0.0);
    let mut rotation = cgmath::Quaternion::one();
    let mut linear = Matrix3::identity();
    for node in ancestors {
        if let Some(transform) = node.get_component::<Transform3D>() {
            let scale = transform.scale();
            position = position.translated(ChunkPosition3D::from_3d(&transform), linear);
            linear = linear
                * Matrix3::from(transform.rotation())
                * Matrix3::from_diagonal(cgmath::Vector3::new(scale.x, scale.y, scale.z));
            rotation = rotation * transform.rotation();
        }
    }
    (position, rotation)
}

fn parent_pose_3d(object: &Object) -> (ChunkPosition3D, cgmath::Quaternion<f32>, Matrix3<f32>) {
    let mut ancestors = Vec::new();
    let mut current = object.parent();
    while let Some(node) = current {
        current = node.parent();
        ancestors.push(node);
    }
    ancestors.reverse();

    let mut position = ChunkPosition3D::origin(0.0);
    let mut rotation = cgmath::Quaternion::one();
    let mut linear = Matrix3::identity();
    for node in ancestors {
        if let Some(transform) = node.get_component::<Transform3D>() {
            position = position.translated(ChunkPosition3D::from_3d(&transform), linear);
            linear = linear
                * Matrix3::from(transform.rotation())
                * Matrix3::from_diagonal(transform.scale());
            rotation = rotation * transform.rotation();
        }
    }
    (position, rotation, linear)
}

fn set_local_pose_3d(
    object: &Object,
    world_position: ChunkPosition3D,
    world_rotation: cgmath::Quaternion<f32>,
) {
    let (parent_position, parent_rotation, parent_linear) = parent_pose_3d(object);
    let local_position = world_position.relative_position(
        parent_position,
        parent_linear.invert().unwrap_or_else(Matrix3::identity),
    );
    if let Some(mut transform) = object.get_component_mut::<Transform3D>() {
        transform.override_chunked_position(local_position.chunk(), local_position.local_offset());
        transform.override_rotation(parent_rotation.conjugate() * world_rotation);
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use cgmath::Rotation3;

    use super::*;

    #[test]
    fn render_interpolation_smooths_motion_without_changing_physics_or_serialization() {
        let mut scene = Scene::new();
        let object = scene.create_object("Player");
        let mut transform = Transform3D::new();
        transform.set_chunk_size(8192.0);
        transform.override_chunk(cgmath::Vector3::new(1_000_000_000, 0, 0));
        transform.override_position(cgmath::Vector3::new(4095.95, 0.0, 0.0));
        let start = ChunkPosition3D::from_3d(&transform);
        object.add_component(transform);
        let mut body = RigidBody3D::new();
        body.set_linear_velocity([2.0, 0.0, 0.0]);
        body.set_angular_velocity([0.0, 0.0, 2.0]);
        object.add_component(body);
        let mut physics = PhysicsWorld3D::new();
        physics.set_gravity([0.0, 0.0, 0.0]);
        physics.step(&scene, Duration::from_millis(100));
        let actual = ChunkPosition3D::from_3d(&object.get_component::<Transform3D>().unwrap());
        assert!((actual.relative_to(start).x - 0.2).abs() < 0.002);

        physics.apply_render_interpolation(0.5);
        let transform = object.get_component::<Transform3D>().unwrap();
        let rendered = transform.render_position();
        assert!((rendered.relative_to(start).x - 0.1).abs() < 0.002);
        let expected_rotation = cgmath::Quaternion::from_angle_z(cgmath::Rad(0.1));
        let rendered_rotation = transform.render_rotation();
        assert!((rendered_rotation.s - expected_rotation.s).abs() < 0.001);
        assert!((rendered_rotation.v.z - expected_rotation.v.z).abs() < 0.001);
        assert_ne!(rendered_rotation, transform.rotation());
        assert_eq!(ChunkPosition3D::from_3d(&transform), actual);
        let serialized = ron::ser::to_string(&*transform).unwrap();
        assert!(!serialized.contains("render_position"));
        assert!(!serialized.contains("render_rotation"));
        let actual_rotation = transform.rotation();
        drop(transform);
        physics.clear_render_interpolation();
        assert_eq!(
            object
                .get_component::<Transform3D>()
                .unwrap()
                .render_position(),
            actual
        );
        assert_eq!(
            object
                .get_component::<Transform3D>()
                .unwrap()
                .render_rotation(),
            actual_rotation
        );
        physics.step(&scene, Duration::from_millis(100));
        physics.apply_render_interpolation(0.0);
        assert_eq!(
            object
                .get_component::<Transform3D>()
                .unwrap()
                .render_position(),
            actual
        );
        physics.apply_render_interpolation(0.5);
        let next = object
            .get_component::<Transform3D>()
            .unwrap()
            .render_position();
        assert!((next.relative_to(start).x - 0.3).abs() < 0.002);
        physics.clear_render_interpolation();
    }

    #[test]
    fn render_interpolation_smooths_non_rigidbody_transforms() {
        let mut scene = Scene::new();
        let camera = scene.create_object("Camera");
        let transform = Transform3D::new();
        let start = ChunkPosition3D::from_3d(&transform);
        camera.add_component(transform);
        let mut physics = PhysicsWorld3D::new();

        physics.step(&scene, Duration::from_millis(100));
        let mut transform = camera.get_component_mut::<Transform3D>().unwrap();
        transform.override_position(cgmath::Vector3::new(2.0, 0.0, 0.0));
        transform.override_rotation(cgmath::Vector3::new(0.0, 0.0, 0.2));
        drop(transform);
        physics.step(&scene, Duration::from_millis(100));
        physics.apply_render_interpolation(0.5);

        let transform = camera.get_component::<Transform3D>().unwrap();
        assert!((transform.render_position().relative_to(start).x - 1.0).abs() < 0.001);
        let expected_rotation = cgmath::Quaternion::from_angle_z(cgmath::Rad(0.1));
        let rendered_rotation = transform.render_rotation();
        assert!((rendered_rotation.s - expected_rotation.s).abs() < 0.001);
        assert!((rendered_rotation.v.z - expected_rotation.v.z).abs() < 0.001);
        assert!((transform.position().x - 2.0).abs() < 0.001);
    }

    #[test]
    fn disabled_render_interpolation_uses_current_pose_and_resets_history() {
        let mut scene = Scene::new();
        let object = scene.create_object("Player");
        object.add_component(Transform3D::new());
        let mut body = RigidBody3D::new();
        body.set_linear_velocity([2.0, 0.0, 0.0]);
        object.add_component(body);
        let mut physics = PhysicsWorld3D::new();
        physics.set_gravity([0.0, 0.0, 0.0]);
        physics.step(&scene, Duration::from_millis(100));

        physics.prepare_render_interpolation(false, 0.0);
        let transform = object.get_component::<Transform3D>().unwrap();
        let current = ChunkPosition3D::from_3d(&transform);
        assert_eq!(transform.render_position(), current);
        drop(transform);

        physics.prepare_render_interpolation(true, 0.0);
        assert_eq!(
            object
                .get_component::<Transform3D>()
                .unwrap()
                .render_position(),
            current
        );
    }

    #[test]
    fn render_interpolation_does_not_sweep_across_teleports() {
        let mut scene = Scene::new();
        let object = scene.create_object("Player");
        object.add_component(Transform3D::new());
        let mut body = RigidBody3D::new();
        body.set_linear_velocity([2.0, 0.0, 0.0]);
        object.add_component(body);
        let mut physics = PhysicsWorld3D::new();
        physics.set_gravity([0.0, 0.0, 0.0]);
        physics.step(&scene, Duration::from_millis(100));
        object
            .get_component_mut::<Transform3D>()
            .unwrap()
            .override_position(cgmath::Vector3::new(100.0, 0.0, 0.0));
        object
            .get_component_mut::<Transform3D>()
            .unwrap()
            .override_rotation(cgmath::Vector3::new(0.0, 0.0, 1.0));
        physics.apply_render_interpolation(0.5);
        let transform = object.get_component::<Transform3D>().unwrap();
        assert_eq!(
            transform.render_position(),
            ChunkPosition3D::from_3d(&transform)
        );
        assert_eq!(transform.render_rotation(), transform.rotation());
    }

    #[test]
    fn position_teleport_does_not_cancel_rotation_interpolation() {
        let mut scene = Scene::new();
        let object = scene.create_object("Player");
        object.add_component(Transform3D::new());
        let mut body = RigidBody3D::new();
        body.set_angular_velocity([0.0, 0.0, 2.0]);
        object.add_component(body);
        let mut physics = PhysicsWorld3D::new();
        physics.set_gravity([0.0, 0.0, 0.0]);
        physics.step(&scene, Duration::from_millis(100));
        object
            .get_component_mut::<Transform3D>()
            .unwrap()
            .override_position(cgmath::Vector3::new(100.0, 0.0, 0.0));

        physics.apply_render_interpolation(0.5);
        let transform = object.get_component::<Transform3D>().unwrap();
        assert_eq!(
            transform.render_position(),
            ChunkPosition3D::from_3d(&transform)
        );
        let expected = cgmath::Quaternion::from_angle_z(cgmath::Rad(0.1));
        assert!((transform.render_rotation().v.z - expected.v.z).abs() < 0.001);
    }

    #[test]
    fn resetting_interpolation_does_not_rewind_after_pause() {
        let mut scene = Scene::new();
        let object = scene.create_object("Player");
        object.add_component(Transform3D::new());
        let mut body = RigidBody3D::new();
        body.set_linear_velocity([2.0, 0.0, 0.0]);
        object.add_component(body);
        let mut physics = PhysicsWorld3D::new();
        physics.set_gravity([0.0, 0.0, 0.0]);
        physics.step(&scene, Duration::from_millis(100));
        physics.reset_render_interpolation();
        physics.apply_render_interpolation(0.0);
        let transform = object.get_component::<Transform3D>().unwrap();
        assert_eq!(
            transform.render_position(),
            ChunkPosition3D::from_3d(&transform)
        );
    }

    #[test]
    fn collider_offsets_are_applied_to_the_local_pose() {
        let mut settings = Collider3D::cuboid([1.0, 2.0, 3.0]);
        settings.set_offset_position([1.25, -0.75, 0.5]);
        settings.set_offset_rotation([0.0, 0.25, 0.0]);

        let collider = collider_builder_3d(settings).build();
        let pose = collider.position();
        assert_eq!(pose.translation.x, 1.25);
        assert_eq!(pose.translation.y, -0.75);
        assert_eq!(pose.translation.z, 0.5);
        assert!((pose.rotation.y - (0.25_f32 * 0.5).sin()).abs() < 1.0e-5);
    }

    #[test]
    fn dynamic_body_lands_on_static_collider() {
        let mut scene = Scene::new();
        let floor = scene.create_object("floor");
        floor.add_component(Transform3D::new());
        floor.add_component(StaticBody3D);
        floor.add_component(Collider3D::cuboid([5.0, 0.5, 5.0]));

        let mut parent = scene.create_object("parent");
        let mut parent_transform = Transform3D::new();
        parent_transform.override_position(cgmath::Vector3::new(0.0, 3.0, 0.0));
        parent.add_component(parent_transform);
        let ball = parent.create_object("ball");
        let mut transform = Transform3D::new();
        transform.override_position(cgmath::Vector3::new(0.0, 2.0, 0.0));
        ball.add_component(transform);
        ball.add_component(RigidBody3D::new());
        ball.add_component(Collider3D::ball(0.5));

        let mut physics = PhysicsWorld3D::new();
        let starts = Rc::new(Cell::new(0));
        let starts_in_handler = Rc::clone(&starts);
        let start_connection = physics
            .collision_started()
            .connect(move |_| starts_in_handler.set(starts_in_handler.get() + 1));
        let ends = Rc::new(Cell::new(0));
        let ends_in_handler = Rc::clone(&ends);
        let end_connection = physics
            .collision_ended()
            .connect(move |_| ends_in_handler.set(ends_in_handler.get() + 1));
        let touched = Rc::new(Cell::new(0));
        let touched_in_handler = Rc::clone(&touched);
        let touched_connection = floor.touched().connect(move |other| {
            assert_eq!(other.name(), "ball");
            touched_in_handler.set(touched_in_handler.get() + 1);
        });
        let touch_ended = Rc::new(Cell::new(0));
        let touch_ended_in_handler = Rc::clone(&touch_ended);
        let touch_ended_connection = floor.touch_ended().connect(move |other| {
            assert_eq!(other.name(), "ball");
            touch_ended_in_handler.set(touch_ended_in_handler.get() + 1);
        });
        let step = Duration::from_secs_f32(1.0 / 60.0);
        for _ in 0..120 {
            physics.step(&scene, step);
        }

        let y = world_pose_3d(&ball)
            .0
            .relative_to(ChunkPosition3D::origin(0.0))
            .y;
        assert!(y > 0.9 && y < 1.1, "ball settled at y={y}");
        assert!(starts.get() > 0);
        assert!(touched.get() > 0);

        scene.destroy_object(&ball);
        physics.step(&scene, step);
        assert!(ends.get() > 0);
        assert!(touch_ended.get() > 0);

        start_connection.disconnect();
        end_connection.disconnect();
        touched_connection.disconnect();
        touch_ended_connection.disconnect();
    }
}
