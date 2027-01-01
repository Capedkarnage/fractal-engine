// SPDX-License-Identifier: MPL-2.0
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use cgmath::{Matrix3, SquareMatrix};

use rapier2d::{
    geometry::{ColliderHandle, CollisionEvent},
    pipeline::{ActiveEvents, ChannelEventCollector},
};
use rapier2d::{
    math::{Vector as RapierVector2, rotation_from_angle},
    prelude::{ColliderBuilder, PhysicsWorld, RigidBodyBuilder, RigidBodyHandle},
};

use crate::core::{
    events::Signal,
    physics::{Collider2D, ColliderShape2D, CollisionPair, RigidBody2D, StaticBody2D},
    scene::{Object, Scene},
    transform::{ChunkPosition3D, Transform2D},
};

#[derive(Clone, Copy, PartialEq)]
struct BodySignature2D {
    dynamic: bool,
    mass: f32,
    collider: Option<Collider2D>,
}

struct BodyEntry2D {
    handle: RigidBodyHandle,
    collider_handle: Option<ColliderHandle>,
    object: Object,
    signature: BodySignature2D,
}

pub struct PhysicsWorld2D {
    rapier: PhysicsWorld,
    bodies: HashMap<usize, BodyEntry2D>,
    gravity: [f32; 2],
    event_handler: ChannelEventCollector,
    collision_events: Receiver<CollisionEvent>,
    collision_started: Signal<CollisionPair>,
    collision_ended: Signal<CollisionPair>,
    active_collisions: HashMap<(usize, usize), CollisionPair>,
    physics_origin: Option<ChunkPosition3D>,
}

impl PhysicsWorld2D {
    pub fn new() -> Self {
        let (collision_sender, collision_events) = channel();
        let (contact_force_sender, _contact_force_events) = channel();
        let (soft_body_tear_sender, _soft_body_tear_events) = channel();
        Self {
            rapier: PhysicsWorld::default(),
            bodies: HashMap::new(),
            gravity: [0.0, -9.81],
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

    /// Signal fired when any two 2D colliders begin touching.
    pub fn collision_started(&self) -> Signal<CollisionPair> {
        self.collision_started.clone()
    }

    /// Signal fired when any two 2D colliders stop touching.
    pub fn collision_ended(&self) -> Signal<CollisionPair> {
        self.collision_ended.clone()
    }

    pub fn gravity(&self) -> [f32; 2] {
        self.gravity
    }

    pub fn set_gravity(&mut self, gravity: [f32; 2]) {
        self.gravity = gravity.map(|value| if value.is_finite() { value } else { 0.0 });
    }

    pub fn step(&mut self, scene: &Scene, delta: Duration) {
        let objects = scene_objects(scene);
        let mut active_ids = HashSet::new();

        for object in &objects {
            let Some(transform) = object.get_component::<Transform2D>() else {
                continue;
            };
            if !object
                .component_status::<Transform2D>()
                .is_some_and(|status| status.is_active())
            {
                continue;
            }

            let dynamic_body = object
                .component_status::<RigidBody2D>()
                .is_some_and(|status| status.is_active())
                .then(|| object.get_component::<RigidBody2D>())
                .flatten()
                .map(|body| *body);
            let static_body = object
                .component_status::<StaticBody2D>()
                .is_some_and(|status| status.is_active());
            let collider = object
                .component_status::<Collider2D>()
                .is_some_and(|status| status.is_active())
                .then(|| object.get_component::<Collider2D>())
                .flatten()
                .map(|collider| *collider);

            if dynamic_body.is_none() && !static_body && collider.is_none() {
                continue;
            }

            let identity = object.identity();
            active_ids.insert(identity);
            let signature = BodySignature2D {
                dynamic: dynamic_body.is_some(),
                mass: dynamic_body.map_or(1.0, |body| body.mass()),
                collider,
            };
            drop(transform);
            let (world_position, body_rotation) = world_pose_2d(object);
            let physics_origin = *self.physics_origin.get_or_insert(world_position);
            let relative_position = world_position.relative_to(physics_origin);
            let body_position = cgmath::Vector2::new(relative_position.x, relative_position.y);

            let rebuild = self
                .bodies
                .get(&identity)
                .is_some_and(|entry| entry.signature != signature);
            if rebuild {
                self.remove_body(identity);
            }

            if !self.bodies.contains_key(&identity) {
                let builder = body_builder_2d(body_position, body_rotation, dynamic_body);
                let (handle, collider_handle) = if let Some(collider) = signature.collider {
                    let collider_builder = collider_builder_2d(collider);
                    let (handle, collider_handle) = self.rapier.insert(builder, collider_builder);
                    (handle, Some(collider_handle))
                } else {
                    (self.rapier.insert_body(builder), None)
                };
                self.bodies.insert(
                    identity,
                    BodyEntry2D {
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
                    let position = RapierVector2::new(body_position.x, body_position.y);
                    if (body.translation() - position).length_squared() > 1.0e-8
                        || (body.rotation().angle() - body_rotation).abs() > 1.0e-5
                    {
                        body.set_translation(position, true);
                        body.set_rotation(rotation_from_angle(body_rotation), true);
                    }

                    let velocity = body_settings.linear_velocity();
                    let linear_velocity = RapierVector2::new(velocity[0], velocity[1]);
                    if (body.linvel() - linear_velocity).length_squared() > 1.0e-8 {
                        body.set_linvel(linear_velocity, true);
                    }
                    if (body.angvel() - body_settings.angular_velocity()).abs() > 1.0e-5 {
                        body.set_angvel(body_settings.angular_velocity(), true);
                    }
                    if (body.gravity_scale() - body_settings.gravity_scale()).abs() > 1.0e-5 {
                        body.set_gravity_scale(body_settings.gravity_scale(), true);
                    }
                }
            } else if let Some(body) = self.rapier.bodies.get_mut(handle) {
                let position = RapierVector2::new(body_position.x, body_position.y);
                if (body.translation() - position).length_squared() > 1.0e-8
                    || (body.rotation().angle() - body_rotation).abs() > 1.0e-5
                {
                    body.set_translation(position, true);
                    body.set_rotation(rotation_from_angle(body_rotation), true);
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
        if self.bodies.is_empty() {
            self.physics_origin = None;
        }

        self.rapier.gravity = RapierVector2::new(self.gravity[0], self.gravity[1]);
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
            let rotation = body.rotation().angle();
            let physics_origin = self
                .physics_origin
                .expect("active physics bodies have an origin");
            let world_position = physics_origin.translated_by(cgmath::Vector3::new(
                f64::from(translation.x),
                f64::from(translation.y),
                0.0,
            ));
            set_local_pose_2d(&object, world_position, rotation);
            if let Some(mut settings) = object.get_component_mut::<RigidBody2D>() {
                let linear_velocity = body.linvel();
                settings.set_linear_velocity([linear_velocity.x, linear_velocity.y]);
                settings.set_angular_velocity(body.angvel());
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

impl Default for PhysicsWorld2D {
    fn default() -> Self {
        Self::new()
    }
}

fn body_builder_2d(
    position: cgmath::Vector2<f32>,
    rotation: f32,
    settings: Option<RigidBody2D>,
) -> RigidBodyBuilder {
    if let Some(settings) = settings {
        RigidBodyBuilder::dynamic()
            .translation(RapierVector2::new(position.x, position.y))
            .rotation(rotation)
            .linvel(RapierVector2::new(
                settings.linear_velocity()[0],
                settings.linear_velocity()[1],
            ))
            .angvel(settings.angular_velocity())
            .gravity_scale(settings.gravity_scale())
            .additional_mass(settings.mass())
    } else {
        RigidBodyBuilder::fixed()
            .translation(RapierVector2::new(position.x, position.y))
            .rotation(rotation)
    }
}

fn collider_builder_2d(collider: Collider2D) -> ColliderBuilder {
    let builder = match collider.shape() {
        ColliderShape2D::Ball { radius } => ColliderBuilder::ball(radius),
        ColliderShape2D::Cuboid { half_extents } => {
            ColliderBuilder::cuboid(half_extents[0], half_extents[1])
        }
        ColliderShape2D::Capsule {
            half_height,
            radius,
        } => ColliderBuilder::capsule_y(half_height, radius),
    };
    let offset = collider.offset_position();
    builder
        .translation(RapierVector2::new(offset[0], offset[1]))
        .rotation(collider.offset_rotation())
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

fn world_pose_2d(object: &Object) -> (ChunkPosition3D, f32) {
    let mut ancestors = Vec::new();
    let mut current = Some(object.clone_handle());
    while let Some(node) = current {
        current = node.parent();
        ancestors.push(node);
    }
    ancestors.reverse();

    let mut position = ChunkPosition3D::origin(0.0);
    let mut rotation = 0.0;
    let mut linear = Matrix3::identity();
    for node in ancestors {
        if let Some(transform) = node.get_component::<Transform2D>() {
            position = position.translated(ChunkPosition3D::from_2d(&transform), linear);
            let scale = transform.scale();
            linear = linear
                * Matrix3::from_angle_z(cgmath::Rad(transform.rotation()))
                * Matrix3::from_diagonal(cgmath::Vector3::new(scale.x, scale.y, 1.0));
            rotation += transform.rotation();
        }
    }
    (position, rotation)
}

fn parent_pose_2d(object: &Object) -> (ChunkPosition3D, f32, Matrix3<f32>) {
    let mut ancestors = Vec::new();
    let mut current = object.parent();
    while let Some(node) = current {
        current = node.parent();
        ancestors.push(node);
    }
    ancestors.reverse();

    let mut position = ChunkPosition3D::origin(0.0);
    let mut rotation = 0.0;
    let mut linear = Matrix3::identity();
    for node in ancestors {
        if let Some(transform) = node.get_component::<Transform2D>() {
            position = position.translated(ChunkPosition3D::from_2d(&transform), linear);
            let local_scale = transform.scale();
            linear = linear
                * Matrix3::from_angle_z(cgmath::Rad(transform.rotation()))
                * Matrix3::from_diagonal(cgmath::Vector3::new(local_scale.x, local_scale.y, 1.0));
            rotation += transform.rotation();
        }
    }
    (position, rotation, linear)
}

fn set_local_pose_2d(object: &Object, world_position: ChunkPosition3D, world_rotation: f32) {
    let (parent_position, parent_rotation, parent_linear) = parent_pose_2d(object);
    let local_position = world_position.relative_position(
        parent_position,
        parent_linear.invert().unwrap_or_else(Matrix3::identity),
    );
    let chunk = local_position.chunk();
    let offset = local_position.local_offset();
    if let Some(mut transform) = object.get_component_mut::<Transform2D>() {
        transform.override_chunked_position(
            cgmath::Vector2::new(chunk.x, chunk.y),
            cgmath::Vector2::new(offset.x, offset.y),
        );
        transform.override_rotation(world_rotation - parent_rotation);
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use super::*;

    #[test]
    fn collider_offsets_are_applied_to_the_local_pose() {
        let mut settings = Collider2D::cuboid([1.0, 2.0]);
        settings.set_offset_position([1.25, -0.75]);
        settings.set_offset_rotation(0.25);

        let collider = collider_builder_2d(settings).build();
        let pose = collider.position();
        assert_eq!(pose.translation.x, 1.25);
        assert_eq!(pose.translation.y, -0.75);
        assert!((pose.rotation.angle() - 0.25).abs() < 1.0e-5);
    }

    #[test]
    fn dynamic_body_lands_on_static_collider() {
        let mut scene = Scene::new();
        let floor = scene.create_object("floor");
        floor.add_component(Transform2D::new());
        floor.add_component(StaticBody2D);
        floor.add_component(Collider2D::cuboid([5.0, 0.5]));

        let mut parent = scene.create_object("parent");
        let mut parent_transform = Transform2D::new();
        parent_transform.override_position(cgmath::Vector2::new(0.0, 3.0));
        parent.add_component(parent_transform);
        let ball = parent.create_object("ball");
        let mut transform = Transform2D::new();
        transform.override_position(cgmath::Vector2::new(0.0, 2.0));
        ball.add_component(transform);
        ball.add_component(RigidBody2D::new());
        ball.add_component(Collider2D::ball(0.5));

        let mut physics = PhysicsWorld2D::new();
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

        let y = world_pose_2d(&ball)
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
