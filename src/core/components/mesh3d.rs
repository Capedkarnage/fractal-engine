// SPDX-License-Identifier: MPL-2.0
use std::rc::Rc;

use cgmath::{Vector2, Vector3};
use serde::{Deserialize, Serialize};

#[cfg(feature = "editor")]
use crate::core::scene::ComponentField;
use crate::core::{
    components::material::Material,
    render::Model,
    scene::{Component, ComponentType},
    transform::{Transform2D, Transform3D},
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub enum PrimitiveKind {
    Cube,
    Plane,
    Sphere,
    Cylinder,
    Cone,
    Capsule,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct PrimitiveShape {
    kind: PrimitiveKind,
    dimensions: [u32; 3],
}

impl PrimitiveShape {
    pub(crate) fn new(kind: PrimitiveKind, dimensions: [f32; 3]) -> Self {
        let dimensions = match kind {
            PrimitiveKind::Capsule => {
                let radius = positive_dimension(dimensions[0], 0.5);
                let height = positive_dimension(dimensions[1], radius * 2.0).max(radius * 2.0);
                [radius, height, radius]
            }
            _ => dimensions.map(|dimension| positive_dimension(dimension, 1.0)),
        };

        Self {
            kind,
            dimensions: dimensions.map(f32::to_bits),
        }
    }

    pub fn kind(self) -> PrimitiveKind {
        self.kind
    }

    pub fn dimensions(self) -> [f32; 3] {
        self.dimensions.map(f32::from_bits)
    }
}

fn positive_dimension(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

#[derive(Serialize, Deserialize)]
pub struct Mesh3D {
    #[serde(skip)]
    model: Option<Rc<Model>>,
    model_path: Option<String>,
    primitive: Option<PrimitiveShape>,
    #[serde(default)]
    materials: Vec<Option<Material>>,
}

impl Mesh3D {
    pub fn new(model: Rc<Model>) -> Self {
        Self {
            model: Some(model),
            model_path: None,
            primitive: None,
            materials: Vec::new(),
        }
    }

    pub fn from_asset(path: impl Into<String>) -> Self {
        Self {
            model: None,
            model_path: Some(path.into()),
            primitive: None,
            materials: Vec::new(),
        }
    }

    pub fn cube(size: Vector3<f32>) -> Self {
        Self::from_primitive(PrimitiveShape::new(
            PrimitiveKind::Cube,
            [size.x, size.y, size.z],
        ))
    }

    /// Creates a horizontal XZ plane with the given width and depth.
    pub fn plane(size: Vector2<f32>) -> Self {
        Self::from_primitive(PrimitiveShape::new(
            PrimitiveKind::Plane,
            [size.x, 1.0, size.y],
        ))
    }

    pub fn sphere(radius: f32) -> Self {
        Self::from_primitive(PrimitiveShape::new(
            PrimitiveKind::Sphere,
            [radius, radius, radius],
        ))
    }

    pub fn cylinder(radius: f32, height: f32) -> Self {
        Self::from_primitive(PrimitiveShape::new(
            PrimitiveKind::Cylinder,
            [radius, height, radius],
        ))
    }

    pub fn cone(radius: f32, height: f32) -> Self {
        Self::from_primitive(PrimitiveShape::new(
            PrimitiveKind::Cone,
            [radius, height, radius],
        ))
    }

    /// Creates a vertical capsule. Height includes both rounded ends.
    pub fn capsule(radius: f32, height: f32) -> Self {
        Self::from_primitive(PrimitiveShape::new(
            PrimitiveKind::Capsule,
            [radius, height, radius],
        ))
    }

    fn from_primitive(primitive: PrimitiveShape) -> Self {
        Self {
            model: None,
            model_path: None,
            primitive: Some(primitive),
            materials: Vec::new(),
        }
    }

    pub fn model(&self) -> Option<&Rc<Model>> {
        self.model.as_ref()
    }

    pub fn primitive_shape(&self) -> Option<PrimitiveShape> {
        self.primitive
    }

    pub fn set_primitive_shape(&mut self, primitive: Option<PrimitiveShape>) {
        self.model = None;
        self.model_path = None;
        self.primitive = primitive;
    }

    pub fn model_path(&self) -> Option<&str> {
        self.model_path.as_deref()
    }

    pub fn set_model_path(&mut self, path: Option<String>) {
        self.model = None;
        self.primitive = None;
        self.model_path = path;
    }

    pub fn material_slots(&self) -> &[Option<Material>] {
        &self.materials
    }

    pub fn material(&self, slot: usize) -> Option<&Material> {
        self.materials.get(slot).and_then(Option::as_ref)
    }

    pub fn material_mut(&mut self, slot: usize) -> Option<&mut Material> {
        self.materials.get_mut(slot).and_then(Option::as_mut)
    }

    /// Overrides the material slot at `slot` in this mesh's model.
    pub fn set_material(&mut self, slot: usize, material: Material) {
        self.materials.resize_with(slot + 1, || None);
        self.materials[slot] = Some(material);
    }

    pub fn clear_material(&mut self, slot: usize) {
        if let Some(material) = self.materials.get_mut(slot) {
            *material = None;
        }
    }

    pub fn set_model(&mut self, model: Rc<Model>) {
        self.model = Some(model);
    }
}

#[typetag::serde(name = "engine.mesh3d")]
impl Component for Mesh3D {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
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
        vec![ComponentField::custom_with_change("Mesh", |ui| {
            crate::core::components::ui::component_properties::draw_mesh(ui, self, 0)
        })]
    }
}
