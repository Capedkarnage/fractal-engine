use crate::core::scene::{Component, ComponentType};
use cgmath::{InnerSpace, One, Quaternion, Vector2, Vector3, Zero};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicI32, Ordering};

fn wrap_axis(position: f64, chunk: &mut i64, chunk_size: i32) -> f32 {
    if chunk_size <= 0 || !position.is_finite() {
        return position as f32;
    }

    let size = f64::from(chunk_size);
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

fn translate_axis(position: f32, offset: f32, chunk: &mut i64, chunk_size: i32) -> f32 {
    wrap_axis(f64::from(position) + f64::from(offset), chunk, chunk_size)
}

static CHUNK_SIZE_2D: AtomicI32 = AtomicI32::new(0);
static CHUNK_SIZE_3D: AtomicI32 = AtomicI32::new(0);

pub(crate) fn set_chunk_sizes(chunk_size_2d: i32, chunk_size_3d: i32) {
    CHUNK_SIZE_2D.store(chunk_size_2d.max(0), Ordering::Relaxed);
    CHUNK_SIZE_3D.store(chunk_size_3d.max(0), Ordering::Relaxed);
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(from = "Transform2DData")]
pub struct Transform2D {
    chunk: Vector2<i64>,
    chunk_size: i32,
    position: Vector2<f32>,
    rotation: f32,
    scale: Vector2<f32>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(from = "Transform3DData")]
pub struct Transform3D {
    chunk: Vector3<i64>,
    chunk_size: i32,
    position: Vector3<f32>,
    rotation: Quaternion<f32>,
    scale: Vector3<f32>,
}

#[derive(Serialize, Deserialize)]
struct Transform2DData {
    chunk: Vector2<i64>,
    chunk_size: i32,
    position: Vector2<f32>,
    rotation: f32,
    scale: Vector2<f32>,
}

#[derive(Serialize, Deserialize)]
struct Transform3DData {
    chunk: Vector3<i64>,
    chunk_size: i32,
    position: Vector3<f32>,
    rotation: Quaternion<f32>,
    scale: Vector3<f32>,
}

impl From<Transform2DData> for Transform2D {
    fn from(data: Transform2DData) -> Self {
        let mut transform = Self {
            chunk: data.chunk,
            chunk_size: data.chunk_size,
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
            chunk_size: data.chunk_size,
            position: data.position,
            rotation: data.rotation,
            scale: data.scale,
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
}

impl Transform2D {
    pub fn new() -> Self {
        Self {
            chunk: Vector2::zero(),
            chunk_size: CHUNK_SIZE_2D.load(Ordering::Relaxed),
            position: Vector2::zero(),
            rotation: 0.0,
            scale: Vector2::new(1.0, 1.0),
        }
    }

    pub fn chunk(&self) -> Vector2<i64> {
        self.chunk
    }

    pub(crate) fn position_with_chunk(&self) -> Vector2<f32> {
        let chunk_size = f64::from(self.chunk_size.max(0));
        Vector2::new(
            (self.position.x as f64 + self.chunk.x as f64 * chunk_size) as f32,
            (self.position.y as f64 + self.chunk.y as f64 * chunk_size) as f32,
        )
    }

    pub fn translate_chunk(&mut self, offset: Vector2<i64>) {
        if self.chunk_size > 0 {
            self.chunk.x = self.chunk.x.saturating_add(offset.x);
            self.chunk.y = self.chunk.y.saturating_add(offset.y);
        }
    }

    pub fn override_chunk(&mut self, chunk: Vector2<i64>) {
        if self.chunk_size > 0 {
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

    pub(crate) fn override_position_with_chunk(&mut self, position: Vector2<f32>) {
        self.chunk = Vector2::zero();
        self.override_position(position);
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

impl Transform3D {
    pub fn new() -> Self {
        Self {
            chunk: Vector3::zero(),
            chunk_size: CHUNK_SIZE_3D.load(Ordering::Relaxed),
            position: Vector3::zero(),
            rotation: Quaternion::one(),
            scale: Vector3::new(1.0, 1.0, 1.0),
        }
    }

    pub fn chunk(&self) -> Vector3<i64> {
        self.chunk
    }

    pub(crate) fn position_with_chunk(&self) -> Vector3<f32> {
        let chunk_size = f64::from(self.chunk_size.max(0));
        Vector3::new(
            (self.position.x as f64 + self.chunk.x as f64 * chunk_size) as f32,
            (self.position.y as f64 + self.chunk.y as f64 * chunk_size) as f32,
            (self.position.z as f64 + self.chunk.z as f64 * chunk_size) as f32,
        )
    }

    pub fn translate_chunk(&mut self, offset: Vector3<i64>) {
        if self.chunk_size > 0 {
            self.chunk.x = self.chunk.x.saturating_add(offset.x);
            self.chunk.y = self.chunk.y.saturating_add(offset.y);
            self.chunk.z = self.chunk.z.saturating_add(offset.z);
        }
    }

    pub fn override_chunk(&mut self, chunk: Vector3<i64>) {
        if self.chunk_size > 0 {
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

    pub(crate) fn override_position_with_chunk(&mut self, position: Vector3<f32>) {
        self.chunk = Vector3::zero();
        self.override_position(position);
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

    pub fn add_rotation(&mut self, delta: Quaternion<f32>) {
        self.rotation = (self.rotation * delta).normalize();
    }

    pub fn override_rotation(&mut self, rotation: Quaternion<f32>) {
        self.rotation = rotation;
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

    #[test]
    fn transform2d_wraps_positions_across_positive_and_negative_chunk_boundaries() {
        let mut transform = Transform2D::new();
        transform.chunk_size = 10;

        transform.override_position(Vector2::new(5.0, -5.0));
        assert_eq!(transform.position(), Vector2::new(-5.0, -5.0));
        assert_eq!(transform.chunk(), Vector2::new(1, 0));
        assert_eq!(transform.position_with_chunk(), Vector2::new(5.0, -5.0));

        transform.translate_position(Vector2::new(-1.0, 16.0));
        assert_eq!(transform.position(), Vector2::new(4.0, 1.0));
        assert_eq!(transform.chunk(), Vector2::new(0, 1));
        assert_eq!(transform.position_with_chunk(), Vector2::new(4.0, 11.0));
    }

    #[test]
    fn transform3d_wraps_each_axis_and_keeps_unconfigured_positions_unchanged() {
        let mut transform = Transform3D::new();
        transform.chunk_size = 8;
        transform.translate_position(Vector3::new(13.0, -9.0, 4.0));

        assert_eq!(transform.position(), Vector3::new(-3.0, -1.0, -4.0));
        assert_eq!(transform.chunk(), Vector3::new(2, -1, 1));
        assert_eq!(
            transform.position_with_chunk(),
            Vector3::new(13.0, -9.0, 4.0)
        );

        let mut unchunked = Transform3D::new();
        unchunked.override_position(Vector3::new(13.0, -9.0, 4.0));
        assert_eq!(unchunked.position(), Vector3::new(13.0, -9.0, 4.0));
        assert_eq!(unchunked.chunk(), Vector3::zero());
    }

    #[test]
    fn chunk_translation_saturates_instead_of_overflowing() {
        let mut transform = Transform3D::new();
        transform.chunk_size = 1;
        transform.override_chunk(Vector3::new(i64::MAX, 0, i64::MIN));

        transform.translate_chunk(Vector3::new(1, 0, -1));

        assert_eq!(transform.chunk(), Vector3::new(i64::MAX, 0, i64::MIN));
    }

    #[test]
    fn deserialized_positions_are_normalized_into_their_chunks() {
        let transform_2d = Transform2DData {
            chunk: Vector2::new(2, -3),
            chunk_size: 10,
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
            chunk_size: 8,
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
