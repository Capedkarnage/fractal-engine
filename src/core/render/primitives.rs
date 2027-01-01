// SPDX-License-Identifier: MPL-2.0
use cgmath::{Vector3, prelude::*};

use crate::core::components::mesh3d::{PrimitiveKind, PrimitiveShape};

use super::model::ModelVertex;

pub(crate) struct PrimitiveGeometry {
    pub vertices: Vec<ModelVertex>,
    pub indices: Vec<u32>,
}

pub(crate) fn generate(shape: PrimitiveShape) -> PrimitiveGeometry {
    let dimensions = shape.dimensions();
    match shape.kind() {
        PrimitiveKind::Cube => cube(dimensions),
        PrimitiveKind::Plane => plane(dimensions[0], dimensions[2]),
        PrimitiveKind::Sphere => sphere(dimensions[0]),
        PrimitiveKind::Cylinder => cylinder(dimensions[0], dimensions[1]),
        PrimitiveKind::Cone => cone(dimensions[0], dimensions[1]),
        PrimitiveKind::Capsule => capsule(dimensions[0], dimensions[1]),
    }
}

fn empty_geometry() -> PrimitiveGeometry {
    PrimitiveGeometry {
        vertices: Vec::new(),
        indices: Vec::new(),
    }
}

fn add_vertex(
    geometry: &mut PrimitiveGeometry,
    position: Vector3<f32>,
    normal: Vector3<f32>,
    tangent: Vector3<f32>,
    bitangent: Vector3<f32>,
    tex_coords: [f32; 2],
) -> u32 {
    let index = geometry.vertices.len() as u32;
    geometry.vertices.push(ModelVertex {
        position: position.into(),
        tex_coords,
        normal: normal.into(),
        tangent: tangent.into(),
        bitangent: bitangent.into(),
    });
    index
}

fn cube(size: [f32; 3]) -> PrimitiveGeometry {
    let mut geometry = empty_geometry();
    let half = Vector3::new(size[0], size[1], size[2]) * 0.5;
    let faces = [
        (Vector3::unit_z(), Vector3::unit_x(), Vector3::unit_y()),
        (-Vector3::unit_z(), -Vector3::unit_x(), Vector3::unit_y()),
        (Vector3::unit_x(), -Vector3::unit_z(), Vector3::unit_y()),
        (-Vector3::unit_x(), Vector3::unit_z(), Vector3::unit_y()),
        (Vector3::unit_y(), Vector3::unit_x(), -Vector3::unit_z()),
        (-Vector3::unit_y(), Vector3::unit_x(), Vector3::unit_z()),
    ];
    let uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

    for (normal, tangent, bitangent) in faces {
        let face_center = normal.mul_element_wise(half);
        let face_right = tangent.mul_element_wise(half);
        let face_up = bitangent.mul_element_wise(half);
        let corners = [
            (-face_right - face_up),
            face_right - face_up,
            face_right + face_up,
            -face_right + face_up,
        ];
        let base = geometry.vertices.len() as u32;

        for (corner, tex_coords) in corners.into_iter().zip(uv) {
            add_vertex(
                &mut geometry,
                face_center + corner,
                normal,
                tangent,
                bitangent,
                tex_coords,
            );
        }

        geometry
            .indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    geometry
}

fn plane(width: f32, depth: f32) -> PrimitiveGeometry {
    let mut geometry = empty_geometry();
    let half_width = width * 0.5;
    let half_depth = depth * 0.5;
    let normal = Vector3::unit_y();
    let tangent = Vector3::unit_x();
    let bitangent = Vector3::unit_z();
    let positions = [
        Vector3::new(-half_width, 0.0, -half_depth),
        Vector3::new(-half_width, 0.0, half_depth),
        Vector3::new(half_width, 0.0, half_depth),
        Vector3::new(half_width, 0.0, -half_depth),
    ];

    for (position, tex_coords) in
        positions
            .into_iter()
            .zip([[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]])
    {
        add_vertex(
            &mut geometry,
            position,
            normal,
            tangent,
            bitangent,
            tex_coords,
        );
    }
    geometry.indices.extend([0, 1, 2, 0, 2, 3]);
    geometry
}

fn sphere(radius: f32) -> PrimitiveGeometry {
    let sectors = 24;
    let stacks = 16;
    let mut geometry = empty_geometry();

    for stack in 0..=stacks {
        let theta = std::f32::consts::PI * stack as f32 / stacks as f32;
        let sin_theta = theta.sin();
        let cos_theta = theta.cos();
        for sector in 0..=sectors {
            let phi = std::f32::consts::TAU * sector as f32 / sectors as f32;
            let sin_phi = phi.sin();
            let cos_phi = phi.cos();
            let normal = Vector3::new(sin_theta * cos_phi, cos_theta, sin_theta * sin_phi);
            add_vertex(
                &mut geometry,
                normal * radius,
                normal,
                Vector3::new(-sin_phi, 0.0, cos_phi),
                normal.cross(Vector3::new(-sin_phi, 0.0, cos_phi)),
                [
                    sector as f32 / sectors as f32,
                    1.0 - stack as f32 / stacks as f32,
                ],
            );
        }
    }

    append_top_to_bottom_grid(&mut geometry, sectors);
    geometry
}

fn cylinder(radius: f32, height: f32) -> PrimitiveGeometry {
    let sectors = 24;
    let mut geometry = empty_geometry();
    let half_height = height * 0.5;

    for (ring, y) in [-half_height, half_height].into_iter().enumerate() {
        for sector in 0..=sectors {
            let phi = std::f32::consts::TAU * sector as f32 / sectors as f32;
            let (sin_phi, cos_phi) = phi.sin_cos();
            let normal = Vector3::new(cos_phi, 0.0, sin_phi);
            add_vertex(
                &mut geometry,
                Vector3::new(radius * cos_phi, y, radius * sin_phi),
                normal,
                Vector3::new(-sin_phi, 0.0, cos_phi),
                Vector3::unit_y(),
                [sector as f32 / sectors as f32, ring as f32],
            );
        }
    }

    for sector in 0..sectors {
        let lower = sector;
        let next_lower = sector + 1;
        let upper = sectors + 1 + sector;
        let next_upper = upper + 1;
        geometry
            .indices
            .extend([lower, upper, next_lower, next_lower, upper, next_upper]);
    }

    append_cylinder_cap(&mut geometry, radius, -half_height, sectors, false);
    append_cylinder_cap(&mut geometry, radius, half_height, sectors, true);
    geometry
}

fn append_cylinder_cap(
    geometry: &mut PrimitiveGeometry,
    radius: f32,
    y: f32,
    sectors: u32,
    top: bool,
) {
    let normal = if top {
        Vector3::unit_y()
    } else {
        -Vector3::unit_y()
    };
    let center = add_vertex(
        geometry,
        Vector3::new(0.0, y, 0.0),
        normal,
        Vector3::unit_x(),
        Vector3::unit_z(),
        [0.5, 0.5],
    );
    let first_ring = geometry.vertices.len() as u32;

    for sector in 0..sectors {
        let phi = std::f32::consts::TAU * sector as f32 / sectors as f32;
        let (sin_phi, cos_phi) = phi.sin_cos();
        add_vertex(
            geometry,
            Vector3::new(radius * cos_phi, y, radius * sin_phi),
            normal,
            Vector3::unit_x(),
            Vector3::unit_z(),
            [0.5 + cos_phi * 0.5, 0.5 + sin_phi * 0.5],
        );
    }

    for sector in 0..sectors {
        let current = first_ring + sector;
        let next = first_ring + (sector + 1) % sectors;
        if top {
            geometry.indices.extend([center, next, current]);
        } else {
            geometry.indices.extend([center, current, next]);
        }
    }
}

fn cone(radius: f32, height: f32) -> PrimitiveGeometry {
    let sectors = 24;
    let mut geometry = empty_geometry();
    let base_y = -height * 0.5;
    let apex_y = height * 0.5;

    for sector in 0..sectors {
        let phi0 = std::f32::consts::TAU * sector as f32 / sectors as f32;
        let phi1 = std::f32::consts::TAU * (sector + 1) as f32 / sectors as f32;
        let phi_mid = (phi0 + phi1) * 0.5;
        let (sin0, cos0) = phi0.sin_cos();
        let (sin1, cos1) = phi1.sin_cos();
        let (sin_mid, cos_mid) = phi_mid.sin_cos();
        let normal = Vector3::new(height * cos_mid, radius, height * sin_mid).normalize();
        let tangent = Vector3::new(-sin_mid, 0.0, cos_mid);
        let bitangent = normal.cross(tangent);
        let base0 = add_vertex(
            &mut geometry,
            Vector3::new(radius * cos0, base_y, radius * sin0),
            normal,
            tangent,
            bitangent,
            [sector as f32 / sectors as f32, 1.0],
        );
        let apex = add_vertex(
            &mut geometry,
            Vector3::new(0.0, apex_y, 0.0),
            normal,
            tangent,
            bitangent,
            [(sector as f32 + 0.5) / sectors as f32, 0.0],
        );
        let base1 = add_vertex(
            &mut geometry,
            Vector3::new(radius * cos1, base_y, radius * sin1),
            normal,
            tangent,
            bitangent,
            [(sector + 1) as f32 / sectors as f32, 1.0],
        );
        geometry.indices.extend([base0, apex, base1]);
    }

    append_cone_cap(&mut geometry, radius, base_y, sectors);
    geometry
}

fn append_cone_cap(geometry: &mut PrimitiveGeometry, radius: f32, y: f32, sectors: u32) {
    let center = add_vertex(
        geometry,
        Vector3::new(0.0, y, 0.0),
        -Vector3::unit_y(),
        Vector3::unit_x(),
        Vector3::unit_z(),
        [0.5, 0.5],
    );
    let first_ring = geometry.vertices.len() as u32;

    for sector in 0..sectors {
        let phi = std::f32::consts::TAU * sector as f32 / sectors as f32;
        let (sin_phi, cos_phi) = phi.sin_cos();
        add_vertex(
            geometry,
            Vector3::new(radius * cos_phi, y, radius * sin_phi),
            -Vector3::unit_y(),
            Vector3::unit_x(),
            Vector3::unit_z(),
            [0.5 + cos_phi * 0.5, 0.5 + sin_phi * 0.5],
        );
    }

    for sector in 0..sectors {
        let current = first_ring + sector;
        let next = first_ring + (sector + 1) % sectors;
        geometry.indices.extend([center, current, next]);
    }
}

fn capsule(radius: f32, height: f32) -> PrimitiveGeometry {
    let body_half_height = (height * 0.5 - radius).max(0.0);
    if body_half_height <= f32::EPSILON {
        return sphere(radius);
    }

    let sectors = 24;
    let hemisphere_segments = 8;
    let mut geometry = empty_geometry();
    let mut rings = Vec::new();

    for segment in 0..=hemisphere_segments {
        let theta = std::f32::consts::FRAC_PI_2 * segment as f32 / hemisphere_segments as f32;
        rings.push((theta, body_half_height + radius * theta.cos()));
    }
    rings.push((std::f32::consts::FRAC_PI_2, -body_half_height));
    for segment in 1..=hemisphere_segments {
        let theta = std::f32::consts::FRAC_PI_2
            + std::f32::consts::FRAC_PI_2 * segment as f32 / hemisphere_segments as f32;
        rings.push((theta, -body_half_height + radius * theta.cos()));
    }

    for (stack, (theta, y)) in rings.iter().copied().enumerate() {
        let sin_theta = theta.sin();
        let cos_theta = theta.cos();
        for sector in 0..=sectors {
            let phi = std::f32::consts::TAU * sector as f32 / sectors as f32;
            let (sin_phi, cos_phi) = phi.sin_cos();
            let normal = Vector3::new(sin_theta * cos_phi, cos_theta, sin_theta * sin_phi);
            add_vertex(
                &mut geometry,
                Vector3::new(radius * normal.x, y, radius * normal.z),
                normal,
                Vector3::new(-sin_phi, 0.0, cos_phi),
                normal.cross(Vector3::new(-sin_phi, 0.0, cos_phi)),
                [
                    sector as f32 / sectors as f32,
                    1.0 - stack as f32 / (rings.len() - 1) as f32,
                ],
            );
        }
    }

    append_top_to_bottom_grid(&mut geometry, sectors);
    geometry
}

fn append_top_to_bottom_grid(geometry: &mut PrimitiveGeometry, sectors: u32) {
    let vertices_per_ring = sectors + 1;
    let ring_count = geometry.vertices.len() as u32 / vertices_per_ring;
    for ring in 0..ring_count.saturating_sub(1) {
        for sector in 0..sectors {
            let current = ring * vertices_per_ring + sector;
            let next_ring = current + vertices_per_ring;
            geometry.indices.extend([
                current,
                current + 1,
                next_ring,
                current + 1,
                next_ring + 1,
                next_ring,
            ]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(geometry: &PrimitiveGeometry) -> (Vector3<f32>, Vector3<f32>) {
        geometry.vertices.iter().fold(
            (
                Vector3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY),
                Vector3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY),
            ),
            |(minimum, maximum), vertex| {
                let position = Vector3::from(vertex.position);
                (
                    Vector3::new(
                        minimum.x.min(position.x),
                        minimum.y.min(position.y),
                        minimum.z.min(position.z),
                    ),
                    Vector3::new(
                        maximum.x.max(position.x),
                        maximum.y.max(position.y),
                        maximum.z.max(position.z),
                    ),
                )
            },
        )
    }

    #[test]
    fn primitives_use_the_configured_dimensions() {
        let cube = generate(PrimitiveShape::new(PrimitiveKind::Cube, [2.0, 4.0, 6.0]));
        let (minimum, maximum) = bounds(&cube);
        assert_eq!(minimum, Vector3::new(-1.0, -2.0, -3.0));
        assert_eq!(maximum, Vector3::new(1.0, 2.0, 3.0));

        let plane = generate(PrimitiveShape::new(PrimitiveKind::Plane, [8.0, 1.0, 4.0]));
        let (minimum, maximum) = bounds(&plane);
        assert_eq!(minimum, Vector3::new(-4.0, 0.0, -2.0));
        assert_eq!(maximum, Vector3::new(4.0, 0.0, 2.0));

        let pill = generate(PrimitiveShape::new(PrimitiveKind::Capsule, [1.0, 5.0, 1.0]));
        let (minimum, maximum) = bounds(&pill);
        assert!((minimum.y + 2.5).abs() < 0.0001);
        assert!((maximum.y - 2.5).abs() < 0.0001);
    }

    #[test]
    fn every_primitive_has_valid_indexed_geometry() {
        let shapes = [
            PrimitiveShape::new(PrimitiveKind::Cube, [1.0, 1.0, 1.0]),
            PrimitiveShape::new(PrimitiveKind::Plane, [1.0, 1.0, 1.0]),
            PrimitiveShape::new(PrimitiveKind::Sphere, [1.0, 1.0, 1.0]),
            PrimitiveShape::new(PrimitiveKind::Cylinder, [1.0, 2.0, 1.0]),
            PrimitiveShape::new(PrimitiveKind::Cone, [1.0, 2.0, 1.0]),
            PrimitiveShape::new(PrimitiveKind::Capsule, [0.5, 2.0, 0.5]),
        ];

        for shape in shapes {
            let geometry = generate(shape);
            assert!(!geometry.vertices.is_empty());
            assert!(!geometry.indices.is_empty());
            assert!(
                geometry
                    .indices
                    .iter()
                    .all(|index| (*index as usize) < geometry.vertices.len())
            );
        }
    }

    #[test]
    fn triangle_winding_faces_outward() {
        let shapes = [
            PrimitiveShape::new(PrimitiveKind::Cube, [1.0, 1.0, 1.0]),
            PrimitiveShape::new(PrimitiveKind::Plane, [1.0, 1.0, 1.0]),
            PrimitiveShape::new(PrimitiveKind::Sphere, [1.0, 1.0, 1.0]),
            PrimitiveShape::new(PrimitiveKind::Cylinder, [1.0, 2.0, 1.0]),
            PrimitiveShape::new(PrimitiveKind::Cone, [1.0, 2.0, 1.0]),
            PrimitiveShape::new(PrimitiveKind::Capsule, [0.5, 2.0, 0.5]),
        ];

        for shape in shapes {
            let geometry = generate(shape);
            for triangle in geometry.indices.chunks_exact(3) {
                let a = Vector3::from(geometry.vertices[triangle[0] as usize].position);
                let b = Vector3::from(geometry.vertices[triangle[1] as usize].position);
                let c = Vector3::from(geometry.vertices[triangle[2] as usize].position);
                let face_normal = (b - a).cross(c - a);
                if face_normal.magnitude2() <= 1.0e-8 {
                    continue;
                }

                let vertex_normal = triangle
                    .iter()
                    .map(|index| Vector3::from(geometry.vertices[*index as usize].normal))
                    .fold(Vector3::new(0.0, 0.0, 0.0), |sum, normal| sum + normal);
                assert!(
                    face_normal.dot(vertex_normal) > 0.0,
                    "inward-facing triangle in {:?}",
                    shape.kind()
                );
            }
        }
    }
}
