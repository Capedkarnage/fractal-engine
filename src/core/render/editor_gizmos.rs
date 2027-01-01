// SPDX-License-Identifier: GPL-3.0-only
use std::rc::Rc;

use bytemuck::Zeroable;
use cgmath::{Matrix3, Matrix4, SquareMatrix, Vector3};
use wgpu::util::DeviceExt;

use crate::{
    core::components::viewport::EditorGizmoViewport,
    theme::{CAMERAGIZMO, LIGHTGIZMO},
};

use super::*;

#[derive(Clone)]
pub(super) struct GizmoModels {
    perspective: Rc<Model>,
    orthographic: Rc<Model>,
    light: Rc<Model>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GizmoKind {
    PerspectiveCamera,
    OrthographicCamera,
    Light,
}

pub(super) struct SceneGizmo {
    pub(super) kind: GizmoKind,
    pub(super) transform: Matrix4<f32>,
}

/// Returns editor manipulation transforms relative to the camera without flattening chunk positions.
pub fn editor_gizmo_transforms(
    object: &Object,
    camera: &Object,
    is_2d: bool,
) -> Option<(Matrix4<f32>, Matrix3<f32>, Matrix3<f32>)> {
    fn hierarchy(object: &Object, is_2d: bool, include_object: bool) -> ChunkAwareTransform {
        let mut objects = Vec::new();
        let mut current = if include_object {
            Some(object.clone_handle())
        } else {
            object.parent()
        };
        while let Some(object) = current {
            current = object.parent();
            objects.push(object);
        }
        objects
            .into_iter()
            .rev()
            .fold(ChunkAwareTransform::identity(), |parent, object| {
                if is_2d {
                    world_transform_2d(parent, &object)
                } else {
                    world_transform_3d(parent, &object)
                }
            })
    }

    let parent = hierarchy(object, is_2d, false);
    let world = if is_2d {
        world_transform_2d(parent, object)
    } else {
        world_transform_3d(parent, object)
    };
    let camera = hierarchy(camera, false, true);
    camera.linear.invert()?;
    Some((
        world.matrix_relative_to(camera.position),
        parent.linear,
        camera.linear,
    ))
}

pub(super) fn is_editor_gizmo_viewport(object: &Object) -> bool {
    object
        .component_status::<EditorGizmoViewport>()
        .is_some_and(|status| status.is_active())
}

pub(super) fn collider_modes<'a>(
    editor_gizmo_viewport: bool,
    camera_mode: &'a CameraMode,
) -> &'a [CameraMode] {
    const EDITOR_COLLIDER_MODES: &[CameraMode] = &[CameraMode::TwoD, CameraMode::ThreeD];
    if editor_gizmo_viewport {
        EDITOR_COLLIDER_MODES
    } else {
        std::slice::from_ref(camera_mode)
    }
}

pub(super) fn append_draw_items(
    roots: &[(Object, ChunkAwareTransform, ChunkAwareTransform)],
    camera_position: ChunkPosition3D,
    chunk_render_distance: u32,
    skip_nested_viewports: bool,
    frustum: &Frustum,
    models: &GizmoModels,
    draw_items: &mut Vec<DrawItem>,
) {
    for (root, parent_transform, parent_transform_2d) in roots {
        let mut gizmos = Vec::new();
        collect_scene_gizmos(
            root,
            *parent_transform,
            *parent_transform_2d,
            camera_position,
            chunk_render_distance,
            true,
            skip_nested_viewports,
            &mut gizmos,
        );
        for gizmo in gizmos {
            let (model, color) = match gizmo.kind {
                GizmoKind::PerspectiveCamera => (&models.perspective, CAMERAGIZMO),
                GizmoKind::OrthographicCamera => (&models.orthographic, CAMERAGIZMO),
                GizmoKind::Light => (&models.light, LIGHTGIZMO),
            };
            if is_visible(&model.bounds, gizmo.transform, frustum) {
                draw_items.push(DrawItem {
                    model: Rc::clone(model),
                    instance: InstanceRaw::from_world_transform(gizmo.transform, color),
                    material_keys: Vec::new(),
                    sort_position: transform_position(gizmo.transform, model.bounds.center),
                });
            }
        }
    }
}

pub(super) fn collect_scene_gizmos(
    object: &Object,
    parent_3d: ChunkAwareTransform,
    parent_2d: ChunkAwareTransform,
    camera_position: ChunkPosition3D,
    chunk_render_distance: u32,
    root: bool,
    skip_nested_viewports: bool,
    gizmos: &mut Vec<SceneGizmo>,
) {
    if is_editor_gizmo_viewport(object)
        || (skip_nested_viewports && !root && has_active_viewport(object))
    {
        return;
    }

    let world_3d = world_transform_3d(parent_3d, object);
    let world_2d = world_transform_2d(parent_2d, object);
    if object
        .component_status::<Camera>()
        .is_some_and(|status| status.is_active())
        && let Some(camera) = object.get_component::<Camera>()
    {
        let (world, kind, half_height) = match camera.mode() {
            CameraMode::TwoD => (
                world_2d,
                GizmoKind::OrthographicCamera,
                camera.orthographic_size() * 0.5,
            ),
            CameraMode::ThreeD => (
                world_3d,
                GizmoKind::PerspectiveCamera,
                (camera.fov_y_degrees().to_radians() * 0.5).tan(),
            ),
        };
        if world
            .position
            .is_within_chunk_render_distance(camera_position, chunk_render_distance)
        {
            gizmos.push(SceneGizmo {
                kind,
                transform: world.matrix_relative_to(camera_position)
                    * Matrix4::from_nonuniform_scale(
                        half_height * camera.aspect_ratio(),
                        half_height,
                        1.0,
                    ),
            });
        }
    }
    if object
        .component_status::<Light>()
        .is_some_and(|status| status.is_active())
        && let Some(light) = object.get_component::<Light>()
        && light.light_type() != LightType::Ambient
        && world_3d
            .position
            .is_within_chunk_render_distance(camera_position, chunk_render_distance)
    {
        gizmos.push(SceneGizmo {
            kind: GizmoKind::Light,
            transform: world_3d.matrix_relative_to(camera_position),
        });
    }
    for child in object.children() {
        collect_scene_gizmos(
            &child,
            world_3d,
            world_2d,
            camera_position,
            chunk_render_distance,
            false,
            skip_nested_viewports,
            gizmos,
        );
    }
}

pub(super) fn create_gizmo_models(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
) -> Result<GizmoModels> {
    fn line_model(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        positions: &[[f32; 3]],
        indices: &[u32],
    ) -> Result<Rc<Model>> {
        let mut model = resources::create_primitive_model(
            PrimitiveShape::new(PrimitiveKind::Cube, [1.0; 3]),
            device,
            queue,
            layout,
        )?;
        let vertices: Vec<ModelVertex> = positions
            .iter()
            .map(|&position| ModelVertex {
                position,
                ..ModelVertex::zeroed()
            })
            .collect();
        let mesh = &mut model.meshes[0];
        mesh.vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Gizmo vertices"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        mesh.wireframe_index_buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Gizmo line indices"),
                contents: bytemuck::cast_slice(indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        mesh.num_wireframe_elements = indices.len() as u32;
        model.bounds = BoundingSphere::from_positions(positions.iter().copied().map(Vector3::from));
        Ok(Rc::new(model))
    }

    let push_neg_z_arrow = |positions: &mut Vec<[f32; 3]>,
                            indices: &mut Vec<u32>,
                            shaft_len: f32,
                            tip_len: f32,
                            head_radius: f32| {
        let base = positions.len() as u32;
        positions.extend_from_slice(&[
            [0.0, 0.0, 0.0],
            [0.0, 0.0, -(shaft_len + tip_len)],
            [head_radius, 0.0, -shaft_len],
            [-head_radius, 0.0, -shaft_len],
            [0.0, head_radius, -shaft_len],
            [0.0, -head_radius, -shaft_len],
        ]);
        indices.extend_from_slice(&[
            base,
            base + 1,
            base + 1,
            base + 2,
            base + 1,
            base + 3,
            base + 1,
            base + 4,
            base + 1,
            base + 5,
        ]);
    };

    let mut persp_positions = vec![
        [-1.0, -1.0, -1.0],
        [1.0, -1.0, -1.0],
        [1.0, 1.0, -1.0],
        [-1.0, 1.0, -1.0],
        [0.0, 0.0, 0.0],
    ];
    let mut persp_indices = vec![0, 1, 1, 2, 2, 3, 3, 0, 4, 0, 4, 1, 4, 2, 4, 3];
    push_neg_z_arrow(&mut persp_positions, &mut persp_indices, 0.75, 0.18, 0.08);
    let perspective = line_model(device, queue, layout, &persp_positions, &persp_indices)?;

    let mut ortho_positions = vec![
        [-1.0, -1.0, 0.0],
        [1.0, -1.0, 0.0],
        [1.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0],
    ];
    let mut ortho_indices = vec![0, 1, 1, 2, 2, 3, 3, 0];
    push_neg_z_arrow(&mut ortho_positions, &mut ortho_indices, 0.75, 0.18, 0.08);
    let orthographic = line_model(device, queue, layout, &ortho_positions, &ortho_indices)?;

    let mut light_positions = vec![
        [-0.3, 0.0, 0.0],
        [0.3, 0.0, 0.0],
        [0.0, -0.3, 0.0],
        [0.0, 0.3, 0.0],
        [0.0, 0.0, -0.3],
        [0.0, 0.0, 0.3],
    ];
    let mut light_indices = vec![0, 1, 2, 3, 4, 5];
    push_neg_z_arrow(&mut light_positions, &mut light_indices, 1.32, 0.28, 0.14);
    let light = line_model(device, queue, layout, &light_positions, &light_indices)?;

    Ok(GizmoModels {
        perspective,
        orthographic,
        light,
    })
}
