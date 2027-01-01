// SPDX-License-Identifier: MPL-2.0
#[cfg(feature = "editor")]
use crate::core::scene::ComponentField;
use crate::core::scene::{Component, ComponentType};
use cgmath::{
    InnerSpace, Matrix3, One, Quaternion, Rad, Rotation3, SquareMatrix, Vector2, Vector3, Zero,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU32, Ordering};

fn sanitize_chunk_size(chunk_size: f32) -> f32 {
    if chunk_size.is_finite() && chunk_size > 0.0 {
        chunk_size
    } else {
        0.0
    }
}

fn wrap_axis(position: f64, chunk: &mut i64, chunk_size: f32) -> f32 {
    if !position.is_finite() {
        return position as f32;
    }

    let size = f64::from(sanitize_chunk_size(chunk_size));
    if size <= 0.0 {
        return position as f32;
    }
    let half_size = size * 0.5;
    let wrapped = (position + half_size).rem_euclid(size) - half_size;
    let chunk_delta = ((position - wrapped) / size).round();
    let chunk_delta = if chunk_delta >= i64::MAX as f64 {
        i64::MAX
    } else if chunk_delta <= i64::MIN as f64 {
        i64::MIN
    } else {
        chunk_delta as i64
    };
    *chunk = chunk.saturating_add(chunk_delta);
    wrapped as f32
}

fn translate_axis(position: f32, offset: f32, chunk: &mut i64, chunk_size: f32) -> f32 {
    wrap_axis(f64::from(position) + f64::from(offset), chunk, chunk_size)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChunkPosition3D {
    chunk: Vector3<i64>,
    offset: Vector3<f32>,
    chunk_size: f32,
}

impl ChunkPosition3D {
    pub(crate) fn origin(chunk_size: f32) -> Self {
        Self {
            chunk: Vector3::zero(),
            offset: Vector3::zero(),
            chunk_size: sanitize_chunk_size(chunk_size),
        }
    }

    pub(crate) fn from_2d(transform: &Transform2D) -> Self {
        Self {
            chunk: Vector3::new(transform.chunk.x, transform.chunk.y, 0),
            offset: Vector3::new(transform.position.x, transform.position.y, 0.0),
            chunk_size: sanitize_chunk_size(transform.chunk_size),
        }
    }

    pub(crate) fn from_3d(transform: &Transform3D) -> Self {
        Self {
            chunk: transform.chunk,
            offset: transform.position,
            chunk_size: sanitize_chunk_size(transform.chunk_size),
        }
    }

    pub(crate) fn chunk(self) -> Vector3<i64> {
        self.chunk
    }

    pub(crate) fn is_within_chunk_render_distance(self, origin: Self, distance: u32) -> bool {
        if self.chunk_size <= 0.0
            || origin.chunk_size <= 0.0
            || self.chunk_size != origin.chunk_size
        {
            return true;
        }
        let distance = i128::from(distance);
        (i128::from(self.chunk.x) - i128::from(origin.chunk.x)).abs() <= distance
            && (i128::from(self.chunk.y) - i128::from(origin.chunk.y)).abs() <= distance
            && (i128::from(self.chunk.z) - i128::from(origin.chunk.z)).abs() <= distance
    }

    pub(crate) fn local_offset(self) -> Vector3<f32> {
        self.offset
    }

    pub(crate) fn translated(mut self, local: Self, linear: Matrix3<f32>) -> Self {
        if self.chunk_size == 0.0 {
            self.chunk_size = local.chunk_size;
        }
        if self.chunk_size == local.chunk_size && linear == Matrix3::identity() {
            self.chunk.x = self.chunk.x.saturating_add(local.chunk.x);
            self.chunk.y = self.chunk.y.saturating_add(local.chunk.y);
            self.chunk.z = self.chunk.z.saturating_add(local.chunk.z);
            self.add_offset(Vector3::new(
                f64::from(local.offset.x),
                f64::from(local.offset.y),
                f64::from(local.offset.z),
            ));
            return self;
        }

        let local_size = f64::from(local.chunk_size);
        let local_position = Vector3::new(
            local.chunk.x as f64 * local_size + f64::from(local.offset.x),
            local.chunk.y as f64 * local_size + f64::from(local.offset.y),
            local.chunk.z as f64 * local_size + f64::from(local.offset.z),
        );
        let transformed = Vector3::new(
            f64::from(linear.x.x) * local_position.x
                + f64::from(linear.y.x) * local_position.y
                + f64::from(linear.z.x) * local_position.z,
            f64::from(linear.x.y) * local_position.x
                + f64::from(linear.y.y) * local_position.y
                + f64::from(linear.z.y) * local_position.z,
            f64::from(linear.x.z) * local_position.x
                + f64::from(linear.y.z) * local_position.y
                + f64::from(linear.z.z) * local_position.z,
        );
        self.add_offset(transformed);
        self
    }

    pub(crate) fn translated_by(mut self, offset: Vector3<f64>) -> Self {
        self.add_offset(offset);
        self
    }

    pub(crate) fn relative_to(self, origin: Self) -> Vector3<f32> {
        let offset = self.relative_offset(origin);
        Vector3::new(offset.x as f32, offset.y as f32, offset.z as f32)
    }

    pub(crate) fn relative_offset(self, origin: Self) -> Vector3<f64> {
        let size = f64::from(self.chunk_size);
        let origin_size = f64::from(origin.chunk_size);
        let chunk_delta = |self_chunk: i64, origin_chunk: i64| {
            if self.chunk_size == origin.chunk_size {
                (i128::from(self_chunk) - i128::from(origin_chunk)) as f64 * size
            } else {
                self_chunk as f64 * size - origin_chunk as f64 * origin_size
            }
        };
        Vector3::new(
            chunk_delta(self.chunk.x, origin.chunk.x) + f64::from(self.offset.x)
                - f64::from(origin.offset.x),
            chunk_delta(self.chunk.y, origin.chunk.y) + f64::from(self.offset.y)
                - f64::from(origin.offset.y),
            chunk_delta(self.chunk.z, origin.chunk.z) + f64::from(self.offset.z)
                - f64::from(origin.offset.z),
        )
    }

    pub(crate) fn relative_position(self, origin: Self, inverse_linear: Matrix3<f32>) -> Self {
        let mut result = Self::origin(self.chunk_size);
        let origin_is_unconfigured_zero = origin.chunk_size == 0.0
            && origin.chunk == Vector3::zero()
            && origin.offset == Vector3::zero();
        if (self.chunk_size == origin.chunk_size || origin_is_unconfigured_zero)
            && inverse_linear == Matrix3::identity()
        {
            result.chunk = Vector3::new(
                (i128::from(self.chunk.x) - i128::from(origin.chunk.x))
                    .clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64,
                (i128::from(self.chunk.y) - i128::from(origin.chunk.y))
                    .clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64,
                (i128::from(self.chunk.z) - i128::from(origin.chunk.z))
                    .clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64,
            );
            result.add_offset(Vector3::new(
                f64::from(self.offset.x) - f64::from(origin.offset.x),
                f64::from(self.offset.y) - f64::from(origin.offset.y),
                f64::from(self.offset.z) - f64::from(origin.offset.z),
            ));
            return result;
        }

        let delta = self.relative_offset(origin);
        result.add_offset(Vector3::new(
            f64::from(inverse_linear.x.x) * delta.x
                + f64::from(inverse_linear.y.x) * delta.y
                + f64::from(inverse_linear.z.x) * delta.z,
            f64::from(inverse_linear.x.y) * delta.x
                + f64::from(inverse_linear.y.y) * delta.y
                + f64::from(inverse_linear.z.y) * delta.z,
            f64::from(inverse_linear.x.z) * delta.x
                + f64::from(inverse_linear.y.z) * delta.y
                + f64::from(inverse_linear.z.z) * delta.z,
        ));
        result
    }

    fn add_offset(&mut self, offset: Vector3<f64>) {
        let size = f64::from(self.chunk_size);
        if size <= 0.0 {
            self.offset.x = (f64::from(self.offset.x) + offset.x) as f32;
            self.offset.y = (f64::from(self.offset.y) + offset.y) as f32;
            self.offset.z = (f64::from(self.offset.z) + offset.z) as f32;
            return;
        }
        self.offset.x =
            add_wrapped_offset(offset.x, &mut self.chunk.x, f64::from(self.offset.x), size) as f32;
        self.offset.y =
            add_wrapped_offset(offset.y, &mut self.chunk.y, f64::from(self.offset.y), size) as f32;
        self.offset.z =
            add_wrapped_offset(offset.z, &mut self.chunk.z, f64::from(self.offset.z), size) as f32;
    }
}

fn add_wrapped_offset(offset: f64, chunk: &mut i64, current: f64, size: f64) -> f64 {
    if !offset.is_finite() || !current.is_finite() {
        return current + offset;
    }
    let combined = current + offset;
    let carry = ((combined + size * 0.5) / size).floor();
    let carry = if carry >= i64::MAX as f64 {
        i64::MAX
    } else if carry <= i64::MIN as f64 {
        i64::MIN
    } else {
        carry as i64
    };
    *chunk = chunk.saturating_add(carry);
    combined - carry as f64 * size
}

static CHUNK_SIZE_2D: AtomicU32 = AtomicU32::new(0.0_f32.to_bits());
static CHUNK_SIZE_3D: AtomicU32 = AtomicU32::new(0.0_f32.to_bits());

pub(crate) fn set_chunk_sizes(chunk_size_2d: f32, chunk_size_3d: f32) {
    CHUNK_SIZE_2D.store(
        sanitize_chunk_size(chunk_size_2d).to_bits(),
        Ordering::Relaxed,
    );
    CHUNK_SIZE_3D.store(
        sanitize_chunk_size(chunk_size_3d).to_bits(),
        Ordering::Relaxed,
    );
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(from = "Transform2DData")]
pub struct Transform2D {
    chunk: Vector2<i64>,
    chunk_size: f32,
    position: Vector2<f32>,
    rotation: f32,
    scale: Vector2<f32>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(from = "Transform3DData")]
pub struct Transform3D {
    chunk: Vector3<i64>,
    chunk_size: f32,
    position: Vector3<f32>,
    rotation: Quaternion<f32>,
    scale: Vector3<f32>,
    #[serde(skip)]
    render_position: Option<ChunkPosition3D>,
    #[serde(skip)]
    render_rotation: Option<Quaternion<f32>>,
}

#[derive(Serialize, Deserialize)]
struct Transform2DData {
    chunk: Vector2<i64>,
    chunk_size: f32,
    position: Vector2<f32>,
    rotation: f32,
    scale: Vector2<f32>,
}

#[derive(Serialize, Deserialize)]
struct Transform3DData {
    chunk: Vector3<i64>,
    chunk_size: f32,
    position: Vector3<f32>,
    rotation: Quaternion<f32>,
    scale: Vector3<f32>,
}

impl From<Transform2DData> for Transform2D {
    fn from(data: Transform2DData) -> Self {
        let mut transform = Self {
            chunk: data.chunk,
            chunk_size: sanitize_chunk_size(data.chunk_size),
            position: data.position,
            rotation: data.rotation,
            scale: data.scale,
        };
        transform.normalize_position();
        transform
    }
}

impl From<Transform3DData> for Transform3D {
    fn from(data: Transform3DData) -> Self {
        let mut transform = Self {
            chunk: data.chunk,
            chunk_size: sanitize_chunk_size(data.chunk_size),
            position: data.position,
            rotation: data.rotation,
            scale: data.scale,
            render_position: None,
            render_rotation: None,
        };
        transform.normalize_position();
        transform
    }
}

#[typetag::serde(name = "engine.transform2d")]
impl Component for Transform2D {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn incompatible_components(&self) -> Vec<ComponentType> {
        vec![ComponentType::of::<Transform3D>()]
    }

    #[cfg(feature = "editor")]
    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        vec![ComponentField::custom("Transform", |ui| {
            crate::core::components::ui::component_properties::draw_transform_2d(ui, self);
        })]
    }
}

#[typetag::serde(name = "engine.transform3d")]
impl Component for Transform3D {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn incompatible_components(&self) -> Vec<ComponentType> {
        vec![ComponentType::of::<Transform2D>()]
    }

    #[cfg(feature = "editor")]
    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        vec![ComponentField::custom("Transform", |ui| {
            crate::core::components::ui::component_properties::draw_transform_3d(ui, self);
        })]
    }
}

impl Transform2D {
    pub fn new() -> Self {
        Self {
            chunk: Vector2::zero(),
            chunk_size: f32::from_bits(CHUNK_SIZE_2D.load(Ordering::Relaxed)),
            position: Vector2::zero(),
            rotation: 0.0,
            scale: Vector2::new(1.0, 1.0),
        }
    }

    pub fn chunk(&self) -> Vector2<i64> {
        self.chunk
    }

    pub fn chunk_size(&self) -> f32 {
        self.chunk_size
    }

    pub fn set_chunk_size(&mut self, chunk_size: f32) {
        let chunk_size = sanitize_chunk_size(chunk_size);
        if self.chunk_size == chunk_size {
            return;
        }
        let old_chunk_size = f64::from(self.chunk_size);
        let world_position = Vector2::new(
            f64::from(self.position.x) + self.chunk.x as f64 * old_chunk_size,
            f64::from(self.position.y) + self.chunk.y as f64 * old_chunk_size,
        );
        self.chunk_size = chunk_size;
        self.chunk = Vector2::zero();
        self.position.x = wrap_axis(world_position.x, &mut self.chunk.x, self.chunk_size);
        self.position.y = wrap_axis(world_position.y, &mut self.chunk.y, self.chunk_size);
    }

    pub fn translate_chunk(&mut self, offset: Vector2<i64>) {
        if self.chunk_size > 0.0 {
            self.chunk.x = self.chunk.x.saturating_add(offset.x);
            self.chunk.y = self.chunk.y.saturating_add(offset.y);
        }
    }

    pub fn override_chunk(&mut self, chunk: Vector2<i64>) {
        if self.chunk_size > 0.0 {
            self.chunk = chunk;
        }
    }

    /// Returns the local position, wrapped to `[-chunk_size / 2, chunk_size / 2)` when enabled.
    pub fn position(&self) -> Vector2<f32> {
        self.position
    }

    pub fn translate_position(&mut self, offset: Vector2<f32>) {
        self.position.x = translate_axis(
            self.position.x,
            offset.x,
            &mut self.chunk.x,
            self.chunk_size,
        );
        self.position.y = translate_axis(
            self.position.y,
            offset.y,
            &mut self.chunk.y,
            self.chunk_size,
        );
    }

    pub fn override_position(&mut self, position: Vector2<f32>) {
        self.position.x = wrap_axis(f64::from(position.x), &mut self.chunk.x, self.chunk_size);
        self.position.y = wrap_axis(f64::from(position.y), &mut self.chunk.y, self.chunk_size);
    }

    pub(crate) fn override_chunked_position(
        &mut self,
        chunk: Vector2<i64>,
        position: Vector2<f32>,
    ) {
        self.chunk = chunk;
        self.position = position;
        self.normalize_position();
    }

    fn normalize_position(&mut self) {
        self.position.x = wrap_axis(
            f64::from(self.position.x),
            &mut self.chunk.x,
            self.chunk_size,
        );
        self.position.y = wrap_axis(
            f64::from(self.position.y),
            &mut self.chunk.y,
            self.chunk_size,
        );
    }

    pub fn rotation(&self) -> f32 {
        self.rotation
    }

    pub fn add_rotation(&mut self, rad: f32) {
        self.rotation += rad;
    }

    pub fn override_rotation(&mut self, rad: f32) {
        self.rotation = rad;
    }

    pub fn scale(&self) -> Vector2<f32> {
        self.scale
    }

    pub fn add_scale(&mut self, addition: Vector2<f32>) {
        self.scale += addition;
    }

    pub fn override_scale(&mut self, scale: Vector2<f32>) {
        self.scale = scale;
    }
}

/// A 3D rotation represented by a quaternion or XYZ Euler angles in radians.
pub enum Rotation3D {
    Quaternion(Quaternion<f32>),
    Euler(Vector3<f32>),
}

impl From<Quaternion<f32>> for Rotation3D {
    fn from(rotation: Quaternion<f32>) -> Self {
        Self::Quaternion(rotation)
    }
}

impl From<Vector3<f32>> for Rotation3D {
    fn from(rotation: Vector3<f32>) -> Self {
        Self::Euler(rotation)
    }
}

impl Rotation3D {
    fn into_quaternion(self) -> Quaternion<f32> {
        match self {
            Self::Quaternion(rotation) => rotation,
            Self::Euler(rotation) => Transform3D::euler_to_quaternion(rotation),
        }
    }
}

impl Transform3D {
    pub fn new() -> Self {
        Self {
            chunk: Vector3::zero(),
            chunk_size: f32::from_bits(CHUNK_SIZE_3D.load(Ordering::Relaxed)),
            position: Vector3::zero(),
            rotation: Quaternion::one(),
            scale: Vector3::new(1.0, 1.0, 1.0),
            render_position: None,
            render_rotation: None,
        }
    }

    pub(crate) fn render_position(&self) -> ChunkPosition3D {
        self.render_position
            .unwrap_or_else(|| ChunkPosition3D::from_3d(self))
    }

    pub(crate) fn set_render_position(&mut self, position: Option<ChunkPosition3D>) {
        self.render_position = position;
    }

    pub(crate) fn render_rotation(&self) -> Quaternion<f32> {
        self.render_rotation.unwrap_or(self.rotation)
    }

    pub(crate) fn set_render_rotation(&mut self, rotation: Option<Quaternion<f32>>) {
        self.render_rotation = rotation;
    }

    pub fn chunk(&self) -> Vector3<i64> {
        self.chunk
    }

    pub fn chunk_size(&self) -> f32 {
        self.chunk_size
    }

    pub fn set_chunk_size(&mut self, chunk_size: f32) {
        let chunk_size = sanitize_chunk_size(chunk_size);
        if self.chunk_size == chunk_size {
            return;
        }
        let old_chunk_size = f64::from(self.chunk_size);
        let world_position = Vector3::new(
            f64::from(self.position.x) + self.chunk.x as f64 * old_chunk_size,
            f64::from(self.position.y) + self.chunk.y as f64 * old_chunk_size,
            f64::from(self.position.z) + self.chunk.z as f64 * old_chunk_size,
        );
        self.chunk_size = chunk_size;
        self.chunk = Vector3::zero();
        self.position.x = wrap_axis(world_position.x, &mut self.chunk.x, self.chunk_size);
        self.position.y = wrap_axis(world_position.y, &mut self.chunk.y, self.chunk_size);
        self.position.z = wrap_axis(world_position.z, &mut self.chunk.z, self.chunk_size);
    }

    pub fn translate_chunk(&mut self, offset: Vector3<i64>) {
        if self.chunk_size > 0.0 {
            self.chunk.x = self.chunk.x.saturating_add(offset.x);
            self.chunk.y = self.chunk.y.saturating_add(offset.y);
            self.chunk.z = self.chunk.z.saturating_add(offset.z);
        }
    }

    pub fn override_chunk(&mut self, chunk: Vector3<i64>) {
        if self.chunk_size > 0.0 {
            self.chunk = chunk;
        }
    }

    /// Returns the local position, wrapped to `[-chunk_size / 2, chunk_size / 2)` when enabled.
    pub fn position(&self) -> Vector3<f32> {
        self.position
    }

    pub fn translate_position(&mut self, offset: Vector3<f32>) {
        self.position.x = translate_axis(
            self.position.x,
            offset.x,
            &mut self.chunk.x,
            self.chunk_size,
        );
        self.position.y = translate_axis(
            self.position.y,
            offset.y,
            &mut self.chunk.y,
            self.chunk_size,
        );
        self.position.z = translate_axis(
            self.position.z,
            offset.z,
            &mut self.chunk.z,
            self.chunk_size,
        );
    }

    pub fn override_position(&mut self, position: Vector3<f32>) {
        self.position.x = wrap_axis(f64::from(position.x), &mut self.chunk.x, self.chunk_size);
        self.position.y = wrap_axis(f64::from(position.y), &mut self.chunk.y, self.chunk_size);
        self.position.z = wrap_axis(f64::from(position.z), &mut self.chunk.z, self.chunk_size);
    }

    pub(crate) fn override_chunked_position(
        &mut self,
        chunk: Vector3<i64>,
        position: Vector3<f32>,
    ) {
        self.chunk = chunk;
        self.position = position;
        self.normalize_position();
    }

    fn normalize_position(&mut self) {
        self.position.x = wrap_axis(
            f64::from(self.position.x),
            &mut self.chunk.x,
            self.chunk_size,
        );
        self.position.y = wrap_axis(
            f64::from(self.position.y),
            &mut self.chunk.y,
            self.chunk_size,
        );
        self.position.z = wrap_axis(
            f64::from(self.position.z),
            &mut self.chunk.z,
            self.chunk_size,
        );
    }

    pub fn rotation(&self) -> Quaternion<f32> {
        self.rotation
    }

    /// Returns XYZ Euler angles in radians. Equivalent orientations can have different angles.
    pub fn rotation_euler(&self) -> Vector3<f32> {
        Self::quaternion_to_euler(self.rotation)
    }

    /// Applies a local rotation, accepting a quaternion or XYZ Euler angles in radians.
    pub fn add_rotation(&mut self, delta: impl Into<Rotation3D>) {
        self.rotation = (self.rotation * delta.into().into_quaternion()).normalize();
    }

    /// Sets the rotation from a quaternion or XYZ Euler angles in radians.
    pub fn override_rotation(&mut self, rotation: impl Into<Rotation3D>) {
        self.rotation = rotation.into().into_quaternion();
    }

    /// Converts XYZ Euler angles in radians to a quaternion, applying X, then Y, then Z.
    pub fn euler_to_quaternion(rotation: Vector3<f32>) -> Quaternion<f32> {
        (Quaternion::from_angle_z(Rad(rotation.z))
            * Quaternion::from_angle_y(Rad(rotation.y))
            * Quaternion::from_angle_x(Rad(rotation.x)))
        .normalize()
    }

    /// Converts a nonzero, finite quaternion to XYZ Euler angles in radians.
    pub fn quaternion_to_euler(rotation: Quaternion<f32>) -> Vector3<f32> {
        let s = f64::from(rotation.s);
        let x = f64::from(rotation.v.x);
        let y = f64::from(rotation.v.y);
        let z = f64::from(rotation.v.z);
        let length = (s * s + x * x + y * y + z * z).sqrt();
        let (s, x, y, z) = (s / length, x / length, y / length, z / length);
        let m00 = 1.0 - 2.0 * (y * y + z * z);
        let m10 = 2.0 * (x * y + s * z);
        let cos_pitch = m00.hypot(m10);
        let pitch = (2.0 * (s * y - z * x)).atan2(cos_pitch);
        if cos_pitch < 1.0e-6 {
            let yaw = (2.0 * (s * z - x * y)).atan2(1.0 - 2.0 * (x * x + z * z));
            Vector3::new(0.0, pitch as f32, yaw as f32)
        } else {
            let roll = (2.0 * (s * x + y * z)).atan2(1.0 - 2.0 * (x * x + y * y));
            Vector3::new(roll as f32, pitch as f32, m10.atan2(m00) as f32)
        }
    }

    /// Converts XYZ Euler angles from degrees to radians.
    pub fn euler_degrees_to_radians(rotation: Vector3<f32>) -> Vector3<f32> {
        Vector3::new(
            rotation.x.to_radians(),
            rotation.y.to_radians(),
            rotation.z.to_radians(),
        )
    }

    /// Converts XYZ Euler angles from radians to degrees.
    pub fn euler_radians_to_degrees(rotation: Vector3<f32>) -> Vector3<f32> {
        Vector3::new(
            rotation.x.to_degrees(),
            rotation.y.to_degrees(),
            rotation.z.to_degrees(),
        )
    }

    pub fn scale(&self) -> Vector3<f32> {
        self.scale
    }

    pub fn add_scale(&mut self, addition: Vector3<f32>) {
        self.scale += addition;
    }

    pub fn override_scale(&mut self, scale: Vector3<f32>) {
        self.scale = scale;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_same_rotation(expected: Quaternion<f32>, actual: Quaternion<f32>) {
        let difference = (expected - actual)
            .magnitude()
            .min((expected + actual).magnitude());
        assert!(difference < 1.0e-5, "rotation difference: {difference}");
    }

    #[test]
    fn euler_rotations_use_xyz_order_and_compose_in_local_space() {
        let angles = Vector3::new(0.35, -0.7, 1.2);
        let expected = Quaternion::from_angle_z(Rad(angles.z))
            * Quaternion::from_angle_y(Rad(angles.y))
            * Quaternion::from_angle_x(Rad(angles.x));
        let mut transform = Transform3D::new();
        transform.override_rotation(angles);
        assert_same_rotation(expected, transform.rotation());
        assert!((transform.rotation_euler() - angles).magnitude() < 1.0e-5);

        let delta = Vector3::new(-0.2, 0.1, 0.3);
        let expected_delta = Quaternion::from_angle_z(Rad(delta.z))
            * Quaternion::from_angle_y(Rad(delta.y))
            * Quaternion::from_angle_x(Rad(delta.x));
        transform.add_rotation(delta);
        assert_same_rotation(
            (expected * expected_delta).normalize(),
            transform.rotation(),
        );

        transform.override_rotation(expected);
        transform.add_rotation(expected_delta);
        assert_same_rotation(
            (expected * expected_delta).normalize(),
            transform.rotation(),
        );
    }

    #[test]
    fn euler_conversions_preserve_orientation_at_and_near_gimbal_lock() {
        for pitch in [-90.0_f32, -89.99, 0.0, 89.99, 90.0] {
            let degrees = Vector3::new(35.0, pitch, 117.0);
            let radians = Transform3D::euler_degrees_to_radians(degrees);
            assert!(
                (Transform3D::euler_radians_to_degrees(radians) - degrees).magnitude() < 1.0e-4
            );
            let original = Transform3D::euler_to_quaternion(radians);
            let recovered = Transform3D::quaternion_to_euler(original * 2.0);
            assert_same_rotation(original, Transform3D::euler_to_quaternion(recovered));
        }
    }

    #[test]
    fn transform2d_wraps_positions_across_positive_and_negative_chunk_boundaries() {
        let mut transform = Transform2D::new();
        transform.chunk_size = 10.0;

        transform.override_position(Vector2::new(5.0, -5.0));
        assert_eq!(transform.position(), Vector2::new(-5.0, -5.0));
        assert_eq!(transform.chunk(), Vector2::new(1, 0));

        transform.translate_position(Vector2::new(-1.0, 16.0));
        assert_eq!(transform.position(), Vector2::new(4.0, 1.0));
        assert_eq!(transform.chunk(), Vector2::new(0, 1));
    }

    #[test]
    fn transform3d_wraps_each_axis_and_keeps_unconfigured_positions_unchanged() {
        let mut transform = Transform3D::new();
        transform.chunk_size = 8.0;
        transform.translate_position(Vector3::new(13.0, -9.0, 4.0));

        assert_eq!(transform.position(), Vector3::new(-3.0, -1.0, -4.0));
        assert_eq!(transform.chunk(), Vector3::new(2, -1, 1));

        let mut unchunked = Transform3D::new();
        unchunked.override_position(Vector3::new(13.0, -9.0, 4.0));
        assert_eq!(unchunked.position(), Vector3::new(13.0, -9.0, 4.0));
        assert_eq!(unchunked.chunk(), Vector3::zero());
    }

    #[test]
    fn fractional_chunk_sizes_keep_local_positions_wrapped() {
        let mut transform = Transform2D::new();
        transform.chunk_size = 2.5;

        transform.override_position(Vector2::new(2.75, -2.75));

        assert_eq!(transform.position(), Vector2::new(0.25, -0.25));
        assert_eq!(transform.chunk(), Vector2::new(1, -1));
    }

    #[test]
    fn changing_chunk_size_preserves_world_positions_in_2d_and_3d() {
        let mut transform_2d = Transform2D::new();
        transform_2d.set_chunk_size(100.0);
        transform_2d.override_chunked_position(Vector2::new(2, -2), Vector2::new(20.0, 10.0));
        let world_2d = (
            transform_2d.chunk().x as f64 * f64::from(transform_2d.chunk_size())
                + f64::from(transform_2d.position().x),
            transform_2d.chunk().y as f64 * f64::from(transform_2d.chunk_size())
                + f64::from(transform_2d.position().y),
        );

        transform_2d.set_chunk_size(50.0);
        assert_eq!(transform_2d.chunk(), Vector2::new(4, -4));
        assert_eq!(transform_2d.position(), Vector2::new(20.0, 10.0));

        transform_2d.set_chunk_size(0.0);
        assert_eq!(transform_2d.chunk(), Vector2::zero());
        assert_eq!(
            transform_2d.position(),
            Vector2::new(world_2d.0 as f32, world_2d.1 as f32)
        );

        let mut transform_3d = Transform3D::new();
        transform_3d.set_chunk_size(80.0);
        transform_3d
            .override_chunked_position(Vector3::new(-1, 2, 1), Vector3::new(5.0, -10.0, 20.0));
        transform_3d.set_chunk_size(40.0);
        assert_eq!(transform_3d.chunk(), Vector3::new(-2, 4, 3));
        assert_eq!(transform_3d.position(), Vector3::new(5.0, -10.0, -20.0));
    }

    #[test]
    fn camera_relative_positions_subtract_large_chunks_before_float_conversion() {
        let camera = ChunkPosition3D {
            chunk: Vector3::new(9_000_000_000_000_000_000, 0, 0),
            offset: Vector3::new(2.0, 0.0, 0.0),
            chunk_size: 100.0,
        };
        let object = ChunkPosition3D {
            chunk: Vector3::new(9_000_000_000_000_000_001, 0, 0),
            offset: Vector3::new(3.0, 0.0, 0.0),
            chunk_size: 100.0,
        };

        assert_eq!(object.relative_to(camera), Vector3::new(101.0, 0.0, 0.0));
    }

    #[test]
    fn identity_parent_differences_keep_chunk_coordinates_as_integers() {
        let object = ChunkPosition3D {
            chunk: Vector3::new(9_000_000_000_000_000_001, -7, 2),
            offset: Vector3::new(3.0, 1.0, -4.0),
            chunk_size: 100.0,
        };
        let local = object.relative_position(ChunkPosition3D::origin(0.0), Matrix3::identity());

        assert_eq!(local.chunk(), object.chunk());
        assert_eq!(local.local_offset(), Vector3::new(3.0, 1.0, -4.0));
    }

    #[test]
    fn identity_hierarchy_composes_chunks_before_camera_relative_conversion() {
        let parent = ChunkPosition3D {
            chunk: Vector3::new(9_000_000_000_000_000_000, 0, 0),
            offset: Vector3::new(2.0, 0.0, 0.0),
            chunk_size: 100.0,
        };
        let child = ChunkPosition3D {
            chunk: Vector3::new(1, 0, 0),
            offset: Vector3::new(3.0, 0.0, 0.0),
            chunk_size: 100.0,
        };
        let world = parent.translated(child, Matrix3::identity());

        assert_eq!(world.chunk().x, 9_000_000_000_000_000_001);
        assert_eq!(world.relative_to(parent), Vector3::new(103.0, 0.0, 0.0));
    }

    #[test]
    fn chunk_render_distance_uses_chunk_offsets_and_disables_for_zero_chunk_size() {
        let camera = ChunkPosition3D {
            chunk: Vector3::new(4, -2, 8),
            offset: Vector3::new(1.0, 0.0, 0.0),
            chunk_size: 10.0,
        };
        let adjacent_diagonal = ChunkPosition3D {
            chunk: Vector3::new(5, -1, 9),
            ..camera
        };
        let too_far = ChunkPosition3D {
            chunk: Vector3::new(6, -2, 8),
            ..camera
        };

        assert!(camera.is_within_chunk_render_distance(camera, 0));
        assert!(adjacent_diagonal.is_within_chunk_render_distance(camera, 1));
        assert!(!too_far.is_within_chunk_render_distance(camera, 1));
        assert!(
            ChunkPosition3D {
                chunk_size: 0.0,
                ..too_far
            }
            .is_within_chunk_render_distance(camera, 0)
        );
    }

    #[test]
    fn chunk_translation_saturates_instead_of_overflowing() {
        let mut transform = Transform3D::new();
        transform.chunk_size = 1.0;
        transform.override_chunk(Vector3::new(i64::MAX, 0, i64::MIN));

        transform.translate_chunk(Vector3::new(1, 0, -1));

        assert_eq!(transform.chunk(), Vector3::new(i64::MAX, 0, i64::MIN));
    }

    #[test]
    fn deserialized_positions_are_normalized_into_their_chunks() {
        let transform_2d = Transform2DData {
            chunk: Vector2::new(2, -3),
            chunk_size: 10.0,
            position: Vector2::new(6.0, -6.0),
            rotation: 0.0,
            scale: Vector2::new(1.0, 1.0),
        };
        let encoded_2d = ron::ser::to_string(&transform_2d).unwrap();
        let decoded_2d: Transform2D = ron::de::from_str(&encoded_2d).unwrap();
        assert_eq!(decoded_2d.position(), Vector2::new(-4.0, 4.0));
        assert_eq!(decoded_2d.chunk(), Vector2::new(3, -4));

        let transform_3d = Transform3DData {
            chunk: Vector3::zero(),
            chunk_size: 8.0,
            position: Vector3::new(5.0, -5.0, 0.0),
            rotation: Quaternion::one(),
            scale: Vector3::new(1.0, 1.0, 1.0),
        };
        let encoded_3d = ron::ser::to_string(&transform_3d).unwrap();
        let decoded_3d: Transform3D = ron::de::from_str(&encoded_3d).unwrap();
        assert_eq!(decoded_3d.position(), Vector3::new(-3.0, 3.0, 0.0));
        assert_eq!(decoded_3d.chunk(), Vector3::new(1, -1, 0));
    }
}
