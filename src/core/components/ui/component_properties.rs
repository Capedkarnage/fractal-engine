// SPDX-License-Identifier: GPL-3.0-only
use cgmath::{InnerSpace, Vector2, Vector3};
use egui::{ComboBox, DragValue, Ui};

use crate::core::{
    components::{
        camera::{Camera, CameraMode},
        light::{Light, LightType},
        material::{BlendMode, CullMode, Material, MaterialShader},
        mesh3d::{Mesh3D, PrimitiveKind, PrimitiveShape},
        script_runtime,
        sprite2d::Sprite2D,
        ui::{DockPanelKind, EguiAnchor, EguiPosition, EguiWidget, EguiWidgetKind},
        world_environment::{FogSettings, ToneMapping, WorldEnvironment},
    },
    physics::{Collider2D, Collider3D, ColliderShape2D, ColliderShape3D, RigidBody2D, RigidBody3D},
    scene::{Component, ComponentField, ComponentFieldKind, Object, ObjectReference, Scene},
    transform::{Transform2D, Transform3D},
};

pub(crate) fn draw_components(
    ui: &mut Ui,
    object: &Object,
    scene: &Scene,
    shared_widget: Option<&mut EguiWidget>,
) -> bool {
    let owner = ObjectReference::from_object(object);
    let options = object_picker_options(scene);
    let mut shared_widget = shared_widget;
    let mut mesh_changed = false;
    object.for_each_component_mut(|component| {
        if shared_widget.is_some() && component.as_any().is::<EguiWidget>() {
            return;
        }
        let changed = draw_component_fields(ui, component, &owner, &options);
        if component.as_any().is::<Mesh3D>() {
            mesh_changed |= changed;
        }
    });
    if let Some(widget) = shared_widget.as_deref_mut() {
        draw_component_fields(ui, widget, &owner, &options);
    }
    mesh_changed
}

fn draw_component_fields(
    ui: &mut Ui,
    component: &mut dyn Component,
    owner: &ObjectReference,
    options: &[ObjectPickerOption],
) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(script) = script_runtime::runtime_component_mut(component) {
        let name = script.display_name().to_owned();
        property_header(ui, &name, |ui| {
            let unsupported = script.draw_fields(ui, owner, options);
            if unsupported > 0 {
                ui.weak(format!(
                    "{unsupported} script field(s) use unsupported custom editor controls."
                ));
            }
        });
        return false;
    }

    let name = component
        .component_type()
        .name()
        .rsplit("::")
        .next()
        .unwrap_or(component.component_type().name())
        .to_owned();
    let fields = component.editor_fields();
    let mut changed = false;
    property_header(ui, &name, |ui| {
        if fields.is_empty() {
            ui.weak("No editable fields.");
            return;
        }
        for (index, field) in fields.into_iter().enumerate() {
            ui.push_id(index, |ui| {
                changed |= draw_component_field(ui, field, owner, options)
            });
        }
    });
    changed
}

pub(crate) fn draw_component_field(
    ui: &mut Ui,
    field: ComponentField<'_>,
    owner: &ObjectReference,
    options: &[ObjectPickerOption],
) -> bool {
    let label = field.name;
    match field.kind {
        ComponentFieldKind::Bool(value) => ui.checkbox(value, label).changed(),
        ComponentFieldKind::Float { value, range } => {
            ui.horizontal(|ui| {
                ui.label(label);
                let drag = DragValue::new(value);
                if let Some((min, max)) = range {
                    ui.add(drag.range(min..=max)).changed()
                } else {
                    ui.add(drag).changed()
                }
            })
            .inner
        }
        ComponentFieldKind::Integer32(value) => {
            ui.horizontal(|ui| {
                ui.label(label);
                ui.add(DragValue::new(value)).changed()
            })
            .inner
        }
        ComponentFieldKind::Integer64(value) => {
            ui.horizontal(|ui| {
                ui.label(label);
                ui.add(DragValue::new(value)).changed()
            })
            .inner
        }
        ComponentFieldKind::Text(value) => {
            ui.horizontal(|ui| {
                ui.label(label);
                ui.text_edit_singleline(value).changed()
            })
            .inner
        }
        ComponentFieldKind::OptionalText(value) => {
            ui.horizontal(|ui| {
                ui.label(label);
                let mut enabled = value.is_some();
                let mut changed = ui.checkbox(&mut enabled, "").changed();
                if changed {
                    *value = enabled.then(String::new);
                }
                if let Some(path) = value {
                    changed |= ui.text_edit_singleline(path).changed();
                }
                changed
            })
            .inner
        }
        ComponentFieldKind::Vector2(value) => draw_vector2(ui, &label, value),
        ComponentFieldKind::Vector3(value) => draw_vector3(ui, &label, value),
        ComponentFieldKind::IntegerVector2(value) => draw_i64_vector2(ui, &label, value),
        ComponentFieldKind::IntegerVector3(value) => draw_i64_vector3(ui, &label, value),
        ComponentFieldKind::FloatArray { values, range } => {
            ui.horizontal(|ui| {
                ui.label(label);
                let mut changed = false;
                for (index, value) in values.iter_mut().enumerate() {
                    let prefix = ["X ", "Y ", "Z ", "W "].get(index).copied().unwrap_or("");
                    let drag = DragValue::new(value).prefix(prefix);
                    if let Some((min, max)) = range {
                        changed |= ui.add(drag.range(min..=max)).changed();
                    } else {
                        changed |= ui.add(drag).changed();
                    }
                }
                changed
            })
            .inner
        }
        ComponentFieldKind::Object {
            value,
            viewport_widget_only,
        } => draw_object_picker(ui, &label, value, viewport_widget_only, owner, options),
        ComponentFieldKind::Choice {
            selected,
            options,
            mut on_change,
        } => {
            let mut next = selected;
            ui.horizontal(|ui| {
                ui.label(&label);
                egui::ComboBox::from_id_salt(&label)
                    .selected_text(options.get(selected).map_or("Invalid", String::as_str))
                    .show_ui(ui, |ui| {
                        for (index, option) in options.iter().enumerate() {
                            ui.selectable_value(&mut next, index, option);
                        }
                    });
            });
            let changed = next != selected;
            if changed {
                on_change(next);
            }
            changed
        }
        ComponentFieldKind::Custom(mut draw) => {
            draw(ui);
            false
        }
        ComponentFieldKind::CustomWithChange(mut draw) => draw(ui),
    }
}

pub(crate) struct ObjectPickerOption {
    identity: usize,
    reference: ObjectReference,
    label: String,
    viewport_widget: bool,
}

fn object_picker_options(scene: &Scene) -> Vec<ObjectPickerOption> {
    scene
        .descendants()
        .filter_map(|object| {
            let mut current = Some(object.clone());
            let mut path = Vec::new();
            while let Some(node) = current {
                if node
                    .get_component::<EguiWidget>()
                    .is_some_and(|widget| matches!(widget.kind(), EguiWidgetKind::EditorRoot))
                    || node
                        .get_component::<crate::core::components::viewport::EditorGizmoViewport>()
                        .is_some()
                {
                    return None;
                }
                path.push(node.name());
                current = node.parent();
            }
            path.reverse();
            let viewport_widget = object
                .get_component::<EguiWidget>()
                .is_some_and(|widget| matches!(widget.kind(), EguiWidgetKind::Viewport { .. }));
            Some(ObjectPickerOption {
                identity: object.identity(),
                reference: ObjectReference::from_object(&object),
                label: path.join(" / "),
                viewport_widget,
            })
        })
        .collect()
}

pub(crate) fn draw_object_picker(
    ui: &mut Ui,
    label: &str,
    value: &mut Option<ObjectReference>,
    viewport_widget_only: bool,
    owner: &ObjectReference,
    options: &[ObjectPickerOption],
) -> bool {
    let selected = value.as_ref().and_then(|value| {
        options.iter().find(|option| {
            (!viewport_widget_only || option.viewport_widget)
                && value.matches_in_context(&option.reference, owner)
        })
    });
    let mut next = value.clone();
    ui.horizontal(|ui| {
        ui.label(label);
        let response = ComboBox::from_id_salt(label)
            .selected_text(selected.map_or(
                if value.is_some() {
                    "Missing object"
                } else {
                    "None"
                },
                |option| option.label.as_str(),
            ))
            .show_ui(ui, |ui| {
                if ui.selectable_label(value.is_none(), "None").clicked() {
                    next = None;
                }
                for option in options
                    .iter()
                    .filter(|option| !viewport_widget_only || option.viewport_widget)
                {
                    if ui
                        .selectable_label(
                            selected.is_some_and(|selected| std::ptr::eq(selected, option)),
                            &option.label,
                        )
                        .clicked()
                    {
                        next = Some(option.reference.clone());
                    }
                }
            })
            .response;
        if response.dnd_hover_payload::<usize>().is_some()
            && let Some(identity) = response.dnd_release_payload::<usize>()
            && let Some(option) = options.iter().find(|option| {
                option.identity == *identity && (!viewport_widget_only || option.viewport_widget)
            })
        {
            next = Some(option.reference.clone());
        }
    });
    let changed = *value != next;
    *value = next;
    changed
}

fn property_header(ui: &mut Ui, label: &str, content: impl FnOnce(&mut Ui)) {
    egui::CollapsingHeader::new(label)
        .default_open(true)
        .show(ui, content);
}

pub(crate) fn draw_transform_2d(ui: &mut Ui, transform: &mut Transform2D) {
    let mut chunk = transform.chunk();
    let mut position = transform.position();
    let mut position_changed = false;
    if transform.chunk_size() > 0.0 {
        position_changed |= draw_i64_vector2(ui, "Chunk", &mut chunk);
    }
    position_changed |= draw_vector2(ui, "Position", &mut position);
    if position_changed {
        if transform.chunk_size() > 0.0 {
            transform.override_chunked_position(chunk, position);
        } else {
            transform.override_position(position);
        }
    }

    let mut rotation = transform.rotation().to_degrees();
    if draw_angle(ui, "Rotation", &mut rotation) {
        transform.override_rotation(rotation.to_radians());
    }
    let mut scale = transform.scale();
    if draw_vector2(ui, "Scale", &mut scale) {
        transform.override_scale(scale);
    }
    ui.weak(format!("Chunk size: {}", transform.chunk_size()));
}

pub(crate) fn draw_transform_3d(ui: &mut Ui, transform: &mut Transform3D) {
    let mut chunk = transform.chunk();
    let mut position = transform.position();
    let mut position_changed = false;
    if transform.chunk_size() > 0.0 {
        position_changed |= draw_i64_vector3(ui, "Chunk", &mut chunk);
    }
    position_changed |= draw_vector3(ui, "Position", &mut position);
    if position_changed {
        if transform.chunk_size() > 0.0 {
            transform.override_chunked_position(chunk, position);
        } else {
            transform.override_position(position);
        }
    }

    let quaternion = transform.rotation();
    let length = quaternion.magnitude();
    let mut rotation = if length.is_finite() && length > f32::EPSILON {
        Transform3D::euler_radians_to_degrees(transform.rotation_euler())
    } else {
        Vector3::new(0.0, 0.0, 0.0)
    };
    if draw_vector3(ui, "Rotation (°)", &mut rotation) {
        transform.override_rotation(Transform3D::euler_degrees_to_radians(rotation));
    }
    let mut scale = transform.scale();
    if draw_vector3(ui, "Scale", &mut scale) {
        transform.override_scale(scale);
    }
    ui.weak(format!("Chunk size: {}", transform.chunk_size()));
}

pub(crate) fn draw_camera(ui: &mut Ui, camera: &mut Camera, id: usize) {
    let mut active = camera.is_active();
    if ui.checkbox(&mut active, "Active").changed() {
        camera.set_active(active);
    }
    let mut mode = camera.mode();
    ComboBox::from_id_salt(("camera mode", id))
        .selected_text(match mode {
            CameraMode::TwoD => "2D",
            CameraMode::ThreeD => "3D",
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut mode, CameraMode::TwoD, "2D");
            ui.selectable_value(&mut mode, CameraMode::ThreeD, "3D");
        });
    camera.set_mode(mode);

    let mut aspect = camera.aspect_ratio();
    if draw_scalar(ui, "Aspect ratio", &mut aspect, Some(0.001..=1000.0)) {
        camera.set_aspect_ratio(aspect);
    }
    if mode == CameraMode::ThreeD {
        let mut fov = camera.fov_x_degrees();
        if draw_scalar(ui, "Horizontal FOV (°)", &mut fov, Some(1.0..=179.0)) {
            camera.set_fov_x_degrees(fov);
        }
        let mut fov = camera.fov_y_degrees();
        if draw_scalar(ui, "Vertical FOV (°)", &mut fov, Some(1.0..=179.0)) {
            camera.set_fov_y_degrees(fov);
        }
    } else {
        let mut size = camera.orthographic_size();
        if draw_scalar(ui, "Orthographic size", &mut size, Some(0.001..=f32::MAX)) {
            camera.set_orthographic_size(size);
        }
    }
    let mut near = camera.near();
    if draw_scalar(ui, "Near clip", &mut near, Some(0.001..=f32::MAX)) {
        camera.set_near(near);
    }
    let mut far = camera.far();
    if draw_scalar(ui, "Far clip", &mut far, Some(0.002..=f32::MAX)) {
        camera.set_far(far);
    }
}

pub(crate) fn draw_light(ui: &mut Ui, light: &mut Light, id: usize) {
    let mut kind = match light.light_type() {
        LightType::Ambient => 0,
        LightType::Directional => 1,
        LightType::Point { .. } => 2,
        LightType::Spot { .. } => 3,
    };
    ComboBox::from_id_salt(("light kind", id))
        .selected_text(["Ambient", "Directional", "Point", "Spot"][kind])
        .show_ui(ui, |ui| {
            for (index, name) in ["Ambient", "Directional", "Point", "Spot"]
                .into_iter()
                .enumerate()
            {
                ui.selectable_value(&mut kind, index, name);
            }
        });
    let old_type = light.light_type();
    let light_type = match (kind, old_type) {
        (0, _) => LightType::Ambient,
        (1, _) => LightType::Directional,
        (2, LightType::Point { range }) => LightType::Point { range },
        (2, _) => LightType::Point { range: 10.0 },
        (
            3,
            LightType::Spot {
                range,
                inner_angle_degrees,
                outer_angle_degrees,
            },
        ) => LightType::Spot {
            range,
            inner_angle_degrees,
            outer_angle_degrees,
        },
        (3, _) => LightType::Spot {
            range: 10.0,
            inner_angle_degrees: 20.0,
            outer_angle_degrees: 35.0,
        },
        _ => LightType::Ambient,
    };
    light.set_light_type(light_type);

    let mut color = light.color();
    if draw_vector3(ui, "Color (RGB)", &mut color) {
        light.set_color(color);
    }
    let mut intensity = light.intensity();
    if draw_scalar(ui, "Intensity", &mut intensity, Some(0.0..=f32::MAX)) {
        light.set_intensity(intensity.max(0.0));
    }
    match light.light_type() {
        LightType::Point { range } => {
            let mut range = range;
            if draw_scalar(ui, "Range", &mut range, Some(0.001..=f32::MAX)) {
                light.set_light_type(LightType::Point { range });
            }
        }
        LightType::Spot {
            range,
            inner_angle_degrees,
            outer_angle_degrees,
        } => {
            let mut range = range;
            let mut inner = inner_angle_degrees;
            let mut outer = outer_angle_degrees;
            let mut changed = draw_scalar(ui, "Range", &mut range, Some(0.001..=f32::MAX));
            changed |= draw_scalar(ui, "Inner angle (°)", &mut inner, Some(0.0..=179.0));
            changed |= draw_scalar(ui, "Outer angle (°)", &mut outer, Some(0.0..=179.0));
            if changed {
                inner = inner.clamp(0.0, 179.0);
                outer = outer.clamp(inner, 179.0);
                light.set_light_type(LightType::Spot {
                    range,
                    inner_angle_degrees: inner,
                    outer_angle_degrees: outer,
                });
            }
        }
        _ => {}
    }
}

pub(crate) fn draw_collider_2d(ui: &mut Ui, collider: &mut Collider2D, id: usize) {
    let mut shape = collider.shape();
    let mut kind = match shape {
        ColliderShape2D::Ball { .. } => 0,
        ColliderShape2D::Cuboid { .. } => 1,
        ColliderShape2D::Capsule { .. } => 2,
    };
    ComboBox::from_id_salt(("collider2d shape", id))
        .selected_text(["Ball", "Cuboid", "Capsule"][kind])
        .show_ui(ui, |ui| {
            for (index, name) in ["Ball", "Cuboid", "Capsule"].into_iter().enumerate() {
                ui.selectable_value(&mut kind, index, name);
            }
        });
    shape = match (kind, shape) {
        (0, ColliderShape2D::Ball { radius }) => ColliderShape2D::Ball { radius },
        (0, _) => ColliderShape2D::Ball { radius: 0.5 },
        (1, ColliderShape2D::Cuboid { half_extents }) => ColliderShape2D::Cuboid { half_extents },
        (1, _) => ColliderShape2D::Cuboid {
            half_extents: [0.5; 2],
        },
        (
            2,
            ColliderShape2D::Capsule {
                half_height,
                radius,
            },
        ) => ColliderShape2D::Capsule {
            half_height,
            radius,
        },
        (2, _) => ColliderShape2D::Capsule {
            half_height: 0.5,
            radius: 0.25,
        },
        _ => ColliderShape2D::Ball { radius: 0.5 },
    };
    match &mut shape {
        ColliderShape2D::Ball { radius } => {
            draw_scalar(ui, "Radius", radius, Some(0.001..=f32::MAX));
        }
        ColliderShape2D::Cuboid { half_extents } => {
            draw_f32_array(ui, "Half extents", half_extents, Some(0.001..=f32::MAX));
        }
        ColliderShape2D::Capsule {
            half_height,
            radius,
        } => {
            draw_scalar(ui, "Half height", half_height, Some(0.001..=f32::MAX));
            draw_scalar(ui, "Radius", radius, Some(0.001..=f32::MAX));
        }
    }
    collider.set_shape(shape);
    let mut offset = collider.offset_position();
    if draw_f32_array(ui, "Offset position", &mut offset, None) {
        collider.set_offset_position(offset);
    }
    let mut rotation = collider.offset_rotation().to_degrees();
    if draw_angle(ui, "Offset rotation", &mut rotation) {
        collider.set_offset_rotation(rotation.to_radians());
    }
    let mut friction = collider.friction();
    if draw_scalar(ui, "Friction", &mut friction, Some(0.0..=f32::MAX)) {
        collider.set_friction(friction);
    }
    let mut restitution = collider.restitution();
    if draw_scalar(ui, "Restitution", &mut restitution, Some(0.0..=1.0)) {
        collider.set_restitution(restitution);
    }
}

pub(crate) fn draw_collider_3d(ui: &mut Ui, collider: &mut Collider3D, id: usize) {
    let mut shape = collider.shape();
    let mut kind = match shape {
        ColliderShape3D::Ball { .. } => 0,
        ColliderShape3D::Cuboid { .. } => 1,
        ColliderShape3D::CapsuleY { .. } => 2,
        ColliderShape3D::Cylinder { .. } => 3,
        ColliderShape3D::Cone { .. } => 4,
    };
    ComboBox::from_id_salt(("collider3d shape", id))
        .selected_text(["Ball", "Cuboid", "Capsule Y", "Cylinder", "Cone"][kind])
        .show_ui(ui, |ui| {
            for (index, name) in ["Ball", "Cuboid", "Capsule Y", "Cylinder", "Cone"]
                .into_iter()
                .enumerate()
            {
                ui.selectable_value(&mut kind, index, name);
            }
        });
    shape = match (kind, shape) {
        (0, ColliderShape3D::Ball { radius }) => ColliderShape3D::Ball { radius },
        (0, _) => ColliderShape3D::Ball { radius: 0.5 },
        (1, ColliderShape3D::Cuboid { half_extents }) => ColliderShape3D::Cuboid { half_extents },
        (1, _) => ColliderShape3D::Cuboid {
            half_extents: [0.5; 3],
        },
        (
            2,
            ColliderShape3D::CapsuleY {
                half_height,
                radius,
            },
        ) => ColliderShape3D::CapsuleY {
            half_height,
            radius,
        },
        (2, _) => ColliderShape3D::CapsuleY {
            half_height: 0.5,
            radius: 0.25,
        },
        (
            3,
            ColliderShape3D::Cylinder {
                half_height,
                radius,
            },
        ) => ColliderShape3D::Cylinder {
            half_height,
            radius,
        },
        (3, _) => ColliderShape3D::Cylinder {
            half_height: 0.5,
            radius: 0.5,
        },
        (
            4,
            ColliderShape3D::Cone {
                half_height,
                radius,
            },
        ) => ColliderShape3D::Cone {
            half_height,
            radius,
        },
        (4, _) => ColliderShape3D::Cone {
            half_height: 0.5,
            radius: 0.5,
        },
        _ => ColliderShape3D::Ball { radius: 0.5 },
    };
    match &mut shape {
        ColliderShape3D::Ball { radius } => {
            draw_scalar(ui, "Radius", radius, Some(0.001..=f32::MAX));
        }
        ColliderShape3D::Cuboid { half_extents } => {
            draw_f32_array(ui, "Half extents", half_extents, Some(0.001..=f32::MAX));
        }
        ColliderShape3D::CapsuleY {
            half_height,
            radius,
        }
        | ColliderShape3D::Cylinder {
            half_height,
            radius,
        }
        | ColliderShape3D::Cone {
            half_height,
            radius,
        } => {
            draw_scalar(ui, "Half height", half_height, Some(0.001..=f32::MAX));
            draw_scalar(ui, "Radius", radius, Some(0.001..=f32::MAX));
        }
    }
    collider.set_shape(shape);
    let mut offset = collider.offset_position();
    if draw_f32_array(ui, "Offset position", &mut offset, None) {
        collider.set_offset_position(offset);
    }
    let mut rotation = collider.offset_rotation().map(f32::to_degrees);
    if draw_f32_array(ui, "Offset rotation (°)", &mut rotation, None) {
        collider.set_offset_rotation(rotation.map(f32::to_radians));
    }
    let mut friction = collider.friction();
    if draw_scalar(ui, "Friction", &mut friction, Some(0.0..=f32::MAX)) {
        collider.set_friction(friction);
    }
    let mut restitution = collider.restitution();
    if draw_scalar(ui, "Restitution", &mut restitution, Some(0.0..=1.0)) {
        collider.set_restitution(restitution);
    }
}

pub(crate) fn draw_rigid_body_2d(ui: &mut Ui, body: &mut RigidBody2D) {
    let mut velocity = body.linear_velocity();
    if draw_f32_array(ui, "Linear velocity", &mut velocity, None) {
        body.set_linear_velocity(velocity);
    }
    let mut angular_velocity = body.angular_velocity().to_degrees();
    if draw_angle(ui, "Angular velocity (°/s)", &mut angular_velocity) {
        body.set_angular_velocity(angular_velocity.to_radians());
    }
    let mut gravity = body.gravity_scale();
    if draw_scalar(ui, "Gravity scale", &mut gravity, None) {
        body.set_gravity_scale(gravity);
    }
    let mut mass = body.mass();
    if draw_scalar(ui, "Mass", &mut mass, Some(0.001..=f32::MAX)) {
        body.set_mass(mass);
    }
}

pub(crate) fn draw_rigid_body_3d(ui: &mut Ui, body: &mut RigidBody3D) {
    let mut velocity = body.linear_velocity();
    if draw_f32_array(ui, "Linear velocity", &mut velocity, None) {
        body.set_linear_velocity(velocity);
    }
    let mut angular_velocity = body.angular_velocity();
    if draw_f32_array(ui, "Angular velocity", &mut angular_velocity, None) {
        body.set_angular_velocity(angular_velocity);
    }
    let mut gravity = body.gravity_scale();
    if draw_scalar(ui, "Gravity scale", &mut gravity, None) {
        body.set_gravity_scale(gravity);
    }
    let mut mass = body.mass();
    if draw_scalar(ui, "Mass", &mut mass, Some(0.001..=f32::MAX)) {
        body.set_mass(mass);
    }
}

pub(crate) fn draw_mesh(ui: &mut Ui, mesh: &mut Mesh3D, id: usize) -> bool {
    let mut primitive = mesh.primitive_shape();
    let mut is_primitive = primitive.is_some();
    let mut changed = ui.checkbox(&mut is_primitive, "Primitive mesh").changed();
    if is_primitive != primitive.is_some() {
        if is_primitive {
            let shape = PrimitiveShape::new(PrimitiveKind::Cube, [1.0; 3]);
            mesh.set_primitive_shape(Some(shape));
        } else {
            mesh.set_model_path(None);
        }
        primitive = mesh.primitive_shape();
        changed = true;
    }
    if let Some(mut shape) = primitive {
        let mut kind = shape.kind();
        ComboBox::from_id_salt(("mesh primitive", id))
            .selected_text(format!("{kind:?}"))
            .show_ui(ui, |ui| {
                for option in [
                    PrimitiveKind::Cube,
                    PrimitiveKind::Plane,
                    PrimitiveKind::Sphere,
                    PrimitiveKind::Cylinder,
                    PrimitiveKind::Cone,
                    PrimitiveKind::Capsule,
                ] {
                    ui.selectable_value(&mut kind, option, format!("{option:?}"));
                }
            });
        let mut dimensions = shape.dimensions();
        let mut shape_changed = kind != shape.kind();
        if kind == PrimitiveKind::Plane {
            shape_changed |= draw_plane_dimensions(ui, &mut dimensions);
        } else {
            shape_changed |=
                draw_f32_array(ui, "Dimensions", &mut dimensions, Some(0.001..=f32::MAX));
        }
        if shape_changed {
            shape = PrimitiveShape::new(kind, dimensions);
            mesh.set_primitive_shape(Some(shape));
            changed = true;
        }
    } else {
        ui.label("Model asset path");
        let mut path = mesh.model_path().unwrap_or_default().to_owned();
        if ui.text_edit_singleline(&mut path).changed() {
            mesh.set_model_path((!path.trim().is_empty()).then_some(path));
            changed = true;
        }
        ui.weak("Model assets load when the path is set.");
    }

    if ui.button("Add material override").clicked() {
        let slot = mesh.material_slots().len();
        mesh.set_material(slot, Material::default());
        changed = true;
    }
    let slot_count = mesh.material_slots().len();
    for slot in 0..slot_count {
        let mut remove = false;
        let mut add_override = false;
        ui.horizontal(|ui| {
            ui.label(format!("Material slot {slot}"));
            if mesh.material(slot).is_some() {
                remove = ui.small_button("Clear").clicked();
            } else {
                add_override = ui.small_button("Add override").clicked();
            }
        });
        if remove {
            mesh.clear_material(slot);
            changed = true;
        } else if add_override {
            mesh.set_material(slot, Material::default());
            changed = true;
        } else if let Some(material) = mesh.material_mut(slot) {
            ui.indent(("material", slot), |ui| {
                changed |= draw_material(ui, material, (id, slot));
            });
        }
    }
    changed
}

fn draw_plane_dimensions(ui: &mut Ui, dimensions: &mut [f32; 3]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Size");
        changed |= ui
            .add(
                DragValue::new(&mut dimensions[0])
                    .prefix("X ")
                    .range(0.001..=f32::MAX),
            )
            .changed();
        changed |= ui
            .add(
                DragValue::new(&mut dimensions[2])
                    .prefix("Z ")
                    .range(0.001..=f32::MAX),
            )
            .changed();
    });
    changed
}

fn draw_material(ui: &mut Ui, material: &mut Material, id: (usize, usize)) -> bool {
    let mut changed = false;
    let mut name = material.name().to_owned();
    if ui.text_edit_singleline(&mut name).changed() {
        material.set_name(name);
        changed = true;
    }
    let mut shader = material.shader().clone();
    let shader_kind = match &shader {
        MaterialShader::StandardPbr => 0,
        MaterialShader::Outline => 1,
        MaterialShader::Custom(_) => 2,
    };
    let mut selected_shader = shader_kind;
    ComboBox::from_id_salt(("material shader", id))
        .selected_text(["Standard PBR", "Outline", "Custom"][shader_kind])
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut selected_shader, 0, "Standard PBR");
            ui.selectable_value(&mut selected_shader, 1, "Outline");
            ui.selectable_value(&mut selected_shader, 2, "Custom");
        });
    shader = match (selected_shader, shader) {
        (0, _) => MaterialShader::StandardPbr,
        (1, _) => MaterialShader::Outline,
        (2, MaterialShader::Custom(path)) => MaterialShader::Custom(path),
        (2, _) => MaterialShader::Custom(String::new()),
        _ => MaterialShader::StandardPbr,
    };
    let shader_kind_changed = shader_kind != selected_shader;
    if let MaterialShader::Custom(path) = &mut shader {
        ui.label("Shader asset path");
        let path_changed = ui.text_edit_singleline(path).changed();
        if shader_kind_changed || path_changed {
            material.set_shader(shader.clone());
        }
        changed |= path_changed;
    } else if shader_kind_changed {
        material.set_shader(shader.clone());
    }
    changed |= shader_kind_changed;

    let mut base_color = material.base_color();
    if draw_f32_array(ui, "Base color (RGBA)", &mut base_color, Some(0.0..=1.0)) {
        material.set_base_color(base_color);
        changed = true;
    }
    let mut outline_color = material.outline_color();
    if draw_f32_array(
        ui,
        "Outline color (RGBA)",
        &mut outline_color,
        Some(0.0..=1.0),
    ) {
        material.set_outline_color(outline_color);
        changed = true;
    }
    let mut metallic = material.metallic();
    if draw_scalar(ui, "Metallic", &mut metallic, Some(0.0..=1.0)) {
        material.set_metallic(metallic);
        changed = true;
    }
    let mut roughness = material.roughness();
    if draw_scalar(ui, "Roughness", &mut roughness, Some(0.04..=1.0)) {
        material.set_roughness(roughness);
        changed = true;
    }

    changed |= draw_optional_path(
        ui,
        "Base color texture",
        material.base_color_texture().map(str::to_owned),
        |path| {
            if let Some(path) = path {
                material.set_base_color_texture(path);
            } else {
                material.clear_base_color_texture();
            }
        },
    );
    changed |= draw_optional_path(
        ui,
        "Normal texture",
        material.normal_texture().map(str::to_owned),
        |path| {
            if let Some(path) = path {
                material.set_normal_texture(path);
            } else {
                material.clear_normal_texture();
            }
        },
    );
    changed |= draw_optional_path(
        ui,
        "Metallic/roughness texture",
        material.metallic_roughness_texture().map(str::to_owned),
        |path| {
            if let Some(path) = path {
                material.set_metallic_roughness_texture(path);
            } else {
                material.clear_metallic_roughness_texture();
            }
        },
    );

    let mut cull_mode = material.cull_mode();
    let original_cull_mode = cull_mode;
    ComboBox::from_id_salt(("material cull", id))
        .selected_text(format!("{cull_mode:?}"))
        .show_ui(ui, |ui| {
            for option in [CullMode::Back, CullMode::Front, CullMode::Disabled] {
                ui.selectable_value(&mut cull_mode, option, format!("{option:?}"));
            }
        });
    changed |= cull_mode != original_cull_mode;
    material.set_cull_mode(cull_mode);
    let mut blend_mode = material.blend_mode();
    let original_blend_mode = blend_mode;
    ComboBox::from_id_salt(("material blend", id))
        .selected_text(format!("{blend_mode:?}"))
        .show_ui(ui, |ui| {
            for option in [
                BlendMode::Opaque,
                BlendMode::Alpha,
                BlendMode::Additive,
                BlendMode::Multiply,
            ] {
                ui.selectable_value(&mut blend_mode, option, format!("{option:?}"));
            }
        });
    changed |= blend_mode != original_blend_mode;
    material.set_blend_mode(blend_mode);
    let mut depth_test = material.depth_test_enabled();
    if ui.checkbox(&mut depth_test, "Depth test").changed() {
        material.set_depth_test_enabled(depth_test);
        changed = true;
    }
    let mut depth_write = material.depth_write_enabled();
    if ui.checkbox(&mut depth_write, "Depth write").changed() {
        material.set_depth_write_enabled(depth_write);
        changed = true;
    }
    let mut wireframe = material.wireframe();
    if ui.checkbox(&mut wireframe, "Wireframe").changed() {
        material.set_wireframe(wireframe);
        changed = true;
    }
    changed |= draw_shader_params(ui, material);
    changed
}

fn draw_shader_params(ui: &mut Ui, material: &mut Material) -> bool {
    let mut changed_any = false;
    ui.label("Shader parameters");
    let keys = material.shader_params().keys().cloned().collect::<Vec<_>>();
    for key in keys {
        let mut edited_key = key.clone();
        let mut value = material.shader_param(&key).unwrap_or_default();
        let mut remove = false;
        let mut changed = false;
        ui.horizontal(|ui| {
            changed |= ui.text_edit_singleline(&mut edited_key).changed();
            changed |= ui
                .add(DragValue::new(&mut value).speed(0.01).prefix("Value "))
                .changed();
            remove = ui.small_button("×").clicked();
        });
        if remove {
            material.clear_shader_param(&key);
            changed_any = true;
        } else if changed {
            if edited_key != key {
                material.clear_shader_param(&key);
            }
            if !edited_key.trim().is_empty() {
                material.set_shader_param(edited_key, value);
            }
            changed_any = true;
        }
    }
    if ui.small_button("Add parameter").clicked() {
        let mut name = "parameter".to_owned();
        let mut suffix = 1;
        while material.shader_params().contains_key(&name) {
            name = format!("parameter_{suffix}");
            suffix += 1;
        }
        material.set_shader_param(name, 0.0);
        changed_any = true;
    }
    changed_any
}

pub(crate) fn draw_sprite(ui: &mut Ui, sprite: &mut Sprite2D) {
    let mut size = sprite.size();
    if draw_vector2(ui, "Size", &mut size) {
        sprite.set_size(size);
    }
    let mut color = sprite.color();
    if draw_f32_array(ui, "Color (RGBA)", &mut color, Some(0.0..=1.0)) {
        sprite.set_color(color);
    }
    let mut z_index = sprite.z_index();
    if ui
        .horizontal(|ui| {
            ui.label("Z index");
            ui.add(DragValue::new(&mut z_index))
        })
        .inner
        .changed()
    {
        sprite.set_z_index(z_index);
    }
    ui.label("Image asset path");
    let mut path = sprite.image_path().unwrap_or_default().to_owned();
    if ui.text_edit_singleline(&mut path).changed() {
        sprite.set_image_path((!path.trim().is_empty()).then_some(path));
    }
    ui.weak("Image assets are resolved when the scene is loaded.");
}

pub(crate) fn draw_world_environment(ui: &mut Ui, environment: &mut WorldEnvironment, id: usize) {
    let mut background = environment.background_color();
    if draw_vector3(ui, "Background (RGB)", &mut background) {
        environment.set_background_color(background);
    }
    let mut ambient = environment.ambient_color();
    if draw_vector3(ui, "Ambient color (RGB)", &mut ambient) {
        environment.set_ambient_color(ambient);
    }
    let mut ambient_energy = environment.ambient_energy();
    if draw_scalar(
        ui,
        "Ambient energy",
        &mut ambient_energy,
        Some(0.0..=f32::MAX),
    ) {
        environment.set_ambient_energy(ambient_energy);
    }
    let mut tone_mapping = environment.tone_mapping();
    ComboBox::from_id_salt(("tone mapping", id))
        .selected_text(format!("{tone_mapping:?}"))
        .show_ui(ui, |ui| {
            for option in [
                ToneMapping::Linear,
                ToneMapping::Reinhard,
                ToneMapping::Aces,
            ] {
                ui.selectable_value(&mut tone_mapping, option, format!("{option:?}"));
            }
        });
    environment.set_tone_mapping(tone_mapping);
    let mut exposure = environment.exposure();
    if draw_scalar(ui, "Exposure", &mut exposure, None) {
        environment.set_exposure(exposure);
    }
    let (mut brightness, mut contrast, mut saturation) = environment.color_adjustments();
    let mut adjustments_changed =
        draw_scalar(ui, "Brightness", &mut brightness, Some(0.0..=f32::MAX));
    adjustments_changed |= draw_scalar(ui, "Contrast", &mut contrast, Some(0.0..=f32::MAX));
    adjustments_changed |= draw_scalar(ui, "Saturation", &mut saturation, Some(0.0..=f32::MAX));
    if adjustments_changed {
        environment.set_color_adjustments(brightness, contrast, saturation);
    }

    let mut fog_enabled = environment.fog().is_some();
    if ui.checkbox(&mut fog_enabled, "Fog").changed() {
        environment.set_fog(
            fog_enabled.then(|| FogSettings::new(Vector3::new(0.5, 0.5, 0.5), 0.0, 100.0)),
        );
    }
    if let Some(fog) = environment.fog() {
        let mut color = fog.color();
        let mut start = fog.start();
        let mut end = fog.end();
        let mut changed = draw_vector3(ui, "Fog color (RGB)", &mut color);
        changed |= draw_scalar(ui, "Fog start", &mut start, Some(0.0..=f32::MAX));
        changed |= draw_scalar(ui, "Fog end", &mut end, Some(0.001..=f32::MAX));
        if changed {
            environment.set_fog(Some(FogSettings::new(color, start, end)));
        }
    }
}

pub(crate) fn draw_egui_widget(ui: &mut Ui, widget: &mut EguiWidget, id: usize) {
    let current_kind = widget_kind_name(widget.kind()).to_owned();
    let mut selected_kind = current_kind.clone();
    ComboBox::from_id_salt(("egui widget kind", id))
        .selected_text(&current_kind)
        .show_ui(ui, |ui| {
            for kind in [
                "Panel",
                "Vertical",
                "Horizontal",
                "Scroll Area",
                "Grid",
                "Label",
                "Button",
                "Toggle Button",
                "Menu Button",
                "Text Input",
                "Separator",
                "Editor Root",
                "Dock Panel",
                "Viewport",
                "Toolbar",
                "Scene Tree",
                "File Explorer",
                "Inspector",
                "Console",
                "Component Picker",
            ] {
                ui.selectable_value(&mut selected_kind, kind.to_owned(), kind);
            }
        });
    if selected_kind != current_kind {
        *widget.kind_mut() = default_widget_kind(&selected_kind);
    }

    let mut positioned = widget.position.is_some();
    if ui.checkbox(&mut positioned, "Position manually").changed() {
        widget.position = positioned.then_some(EguiPosition::default());
    }
    if let Some(position) = &mut widget.position {
        ComboBox::from_id_salt(("egui widget anchor", id))
            .selected_text(format!("{:?}", position.anchor))
            .show_ui(ui, |ui| {
                for anchor in [
                    EguiAnchor::TopLeft,
                    EguiAnchor::TopCenter,
                    EguiAnchor::TopRight,
                    EguiAnchor::CenterLeft,
                    EguiAnchor::Center,
                    EguiAnchor::CenterRight,
                    EguiAnchor::BottomLeft,
                    EguiAnchor::BottomCenter,
                    EguiAnchor::BottomRight,
                ] {
                    ui.selectable_value(&mut position.anchor, anchor, format!("{anchor:?}"));
                }
            });
        draw_f32_array(ui, "Offset (points)", &mut position.offset, None);
    }

    let mut sized = widget.size.is_some();
    if ui.checkbox(&mut sized, "Custom size").changed() {
        widget.size = sized.then_some([0.0, 0.0]);
    }
    if let Some(size) = &mut widget.size {
        ui.weak("Size in points (0 uses the automatic size).");
        draw_f32_array(ui, "Size", size, Some(0.0..=f32::MAX));
    }

    if matches!(widget.kind(), EguiWidgetKind::Inspector) {
        ui.label("Component options (one per line)");
        let mut option_text = widget.component_options.join("\n");
        if ui.text_edit_multiline(&mut option_text).changed() {
            widget.set_component_options(option_text.lines().map(str::to_owned).collect());
        }
    }

    match &mut widget.kind {
        EguiWidgetKind::Panel { title } => {
            ui.label("Title");
            ui.text_edit_singleline(title);
        }
        EguiWidgetKind::Grid { columns } => {
            ui.add(DragValue::new(columns).range(1..=32).prefix("Columns "));
        }
        EguiWidgetKind::Label { text }
        | EguiWidgetKind::Button { text }
        | EguiWidgetKind::ToggleButton { text, .. }
        | EguiWidgetKind::MenuButton { text } => {
            ui.label("Text");
            ui.text_edit_singleline(text);
        }
        EguiWidgetKind::TextInput { text, hint } => {
            ui.label("Initial text");
            ui.text_edit_singleline(text);
            ui.label("Hint");
            ui.text_edit_singleline(hint);
        }
        EguiWidgetKind::DockPanel { position } => {
            ComboBox::from_id_salt(("dock position", id))
                .selected_text(format!("{position:?}"))
                .show_ui(ui, |ui| {
                    for option in [
                        DockPanelKind::Top,
                        DockPanelKind::Left,
                        DockPanelKind::Right,
                        DockPanelKind::Bottom,
                        DockPanelKind::Central,
                    ] {
                        ui.selectable_value(position, option, format!("{option:?}"));
                    }
                });
        }
        EguiWidgetKind::Viewport { width, height } => {
            ui.weak("Requires a Viewport component on this object.");
            ui.label("Size in points (0 fills available space)");
            ui.add(DragValue::new(width).range(0.0..=f32::MAX).prefix("Width "));
            ui.add(
                DragValue::new(height)
                    .range(0.0..=f32::MAX)
                    .prefix("Height "),
            );
        }
        EguiWidgetKind::SceneTree { .. } => {
            ui.label("Excluded root names");
            let mut remove = None;
            for index in 0..widget.excluded_root_names.len() {
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut widget.excluded_root_names[index]);
                    if ui.small_button("×").clicked() {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = remove {
                widget.excluded_root_names.remove(index);
            }
            if ui.small_button("Add excluded root").clicked() {
                widget.excluded_root_names.push(String::new());
            }
        }
        EguiWidgetKind::FileExplorer { current_directory } => {
            ui.label("Current directory under res/");
            ui.text_edit_singleline(current_directory);
        }
        EguiWidgetKind::ComponentPicker {
            options, search, ..
        } => {
            ui.label("Search");
            ui.text_edit_singleline(search);
            ui.label("Options (one per line)");
            let mut option_text = options.join("\n");
            if ui.text_edit_multiline(&mut option_text).changed() {
                *options = option_text.lines().map(str::to_owned).collect();
            }
        }
        EguiWidgetKind::Inspector => {}
        EguiWidgetKind::Console { fps, .. } => {
            ui.label(format!("Current editor FPS: {fps:.1}"));
        }
        EguiWidgetKind::Vertical
        | EguiWidgetKind::Horizontal
        | EguiWidgetKind::ScrollArea
        | EguiWidgetKind::Separator
        | EguiWidgetKind::EditorRoot
        | EguiWidgetKind::Toolbar => {}
    }
}

fn widget_kind_name(kind: &EguiWidgetKind) -> &'static str {
    match kind {
        EguiWidgetKind::Panel { .. } => "Panel",
        EguiWidgetKind::Vertical => "Vertical",
        EguiWidgetKind::Horizontal => "Horizontal",
        EguiWidgetKind::ScrollArea => "Scroll Area",
        EguiWidgetKind::Grid { .. } => "Grid",
        EguiWidgetKind::Label { .. } => "Label",
        EguiWidgetKind::Button { .. } => "Button",
        EguiWidgetKind::ToggleButton { .. } => "Toggle Button",
        EguiWidgetKind::MenuButton { .. } => "Menu Button",
        EguiWidgetKind::TextInput { .. } => "Text Input",
        EguiWidgetKind::Separator => "Separator",
        EguiWidgetKind::EditorRoot => "Editor Root",
        EguiWidgetKind::DockPanel { .. } => "Dock Panel",
        EguiWidgetKind::Viewport { .. } => "Viewport",
        EguiWidgetKind::Toolbar => "Toolbar",
        EguiWidgetKind::SceneTree { .. } => "Scene Tree",
        EguiWidgetKind::FileExplorer { .. } => "File Explorer",
        EguiWidgetKind::Inspector => "Inspector",
        EguiWidgetKind::Console { .. } => "Console",
        EguiWidgetKind::ComponentPicker { .. } => "Component Picker",
    }
}

fn default_widget_kind(name: &str) -> EguiWidgetKind {
    match name {
        "Panel" => EguiWidgetKind::Panel {
            title: "Panel".to_owned(),
        },
        "Vertical" => EguiWidgetKind::Vertical,
        "Horizontal" => EguiWidgetKind::Horizontal,
        "Scroll Area" => EguiWidgetKind::ScrollArea,
        "Grid" => EguiWidgetKind::Grid { columns: 2 },
        "Label" => EguiWidgetKind::Label {
            text: "Label".to_owned(),
        },
        "Button" => EguiWidgetKind::Button {
            text: "Button".to_owned(),
        },
        "Toggle Button" => EguiWidgetKind::ToggleButton {
            text: "Toggle Button".to_owned(),
            selected: false,
        },
        "Menu Button" => EguiWidgetKind::MenuButton {
            text: "Menu".to_owned(),
        },
        "Text Input" => EguiWidgetKind::TextInput {
            text: String::new(),
            hint: "Enter text".to_owned(),
        },
        "Separator" => EguiWidgetKind::Separator,
        "Editor Root" => EguiWidgetKind::EditorRoot,
        "Dock Panel" => EguiWidgetKind::DockPanel {
            position: DockPanelKind::Central,
        },
        "Viewport" => EguiWidgetKind::Viewport {
            width: 0.0,
            height: 0.0,
        },
        "Toolbar" => EguiWidgetKind::Toolbar,
        "Scene Tree" => EguiWidgetKind::SceneTree {
            create_child_for: None,
            delete_object: None,
        },
        "File Explorer" => EguiWidgetKind::FileExplorer {
            current_directory: String::new(),
        },
        "Inspector" => EguiWidgetKind::Inspector,
        "Console" => EguiWidgetKind::Console {
            lines: Vec::new(),
            fps: 0.0,
            min_fps: 0.0,
            max_fps: 0.0,
            average_fps: 0.0,
            frame_time_ms: 0.0,
            min_frame_time_ms: 0.0,
            max_frame_time_ms: 0.0,
            average_frame_time_ms: 0.0,
        },
        "Component Picker" => EguiWidgetKind::ComponentPicker {
            options: Vec::new(),
            search: String::new(),
            selected_component: None,
        },
        _ => EguiWidgetKind::Vertical,
    }
}

fn draw_scalar(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: Option<std::ops::RangeInclusive<f32>>,
) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        let drag = DragValue::new(value).speed(0.1);
        if let Some(range) = range {
            ui.add(drag.range(range)).changed()
        } else {
            ui.add(drag).changed()
        }
    })
    .inner
}

fn draw_angle(ui: &mut Ui, label: &str, degrees: &mut f32) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(DragValue::new(degrees).speed(1.0).suffix("°"))
            .changed()
    })
    .inner
}

fn draw_vector2(ui: &mut Ui, label: &str, value: &mut Vector2<f32>) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut changed = ui
            .add(DragValue::new(&mut value.x).speed(0.1).prefix("X "))
            .changed();
        changed |= ui
            .add(DragValue::new(&mut value.y).speed(0.1).prefix("Y "))
            .changed();
        changed
    })
    .inner
}

fn draw_vector3(ui: &mut Ui, label: &str, value: &mut Vector3<f32>) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut changed = ui
            .add(DragValue::new(&mut value.x).speed(0.1).prefix("X "))
            .changed();
        changed |= ui
            .add(DragValue::new(&mut value.y).speed(0.1).prefix("Y "))
            .changed();
        changed |= ui
            .add(DragValue::new(&mut value.z).speed(0.1).prefix("Z "))
            .changed();
        changed
    })
    .inner
}

fn draw_i64_vector2(ui: &mut Ui, label: &str, value: &mut Vector2<i64>) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut changed = ui.add(DragValue::new(&mut value.x).prefix("X ")).changed();
        changed |= ui.add(DragValue::new(&mut value.y).prefix("Y ")).changed();
        changed
    })
    .inner
}

fn draw_i64_vector3(ui: &mut Ui, label: &str, value: &mut Vector3<i64>) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut changed = ui.add(DragValue::new(&mut value.x).prefix("X ")).changed();
        changed |= ui.add(DragValue::new(&mut value.y).prefix("Y ")).changed();
        changed |= ui.add(DragValue::new(&mut value.z).prefix("Z ")).changed();
        changed
    })
    .inner
}

fn draw_f32_array<const N: usize>(
    ui: &mut Ui,
    label: &str,
    value: &mut [f32; N],
    range: Option<std::ops::RangeInclusive<f32>>,
) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut changed = false;
        for (index, component) in value.iter_mut().enumerate() {
            let drag = DragValue::new(component)
                .speed(0.1)
                .prefix(["X ", "Y ", "Z ", "W "].get(index).copied().unwrap_or(""));
            changed |= if let Some(range) = range.clone() {
                ui.add(drag.range(range)).changed()
            } else {
                ui.add(drag).changed()
            };
        }
        changed
    })
    .inner
}

fn draw_optional_path(
    ui: &mut Ui,
    label: &str,
    current: Option<String>,
    mut set_path: impl FnMut(Option<String>),
) -> bool {
    let mut path = current.clone().unwrap_or_default();
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        if ui.text_edit_singleline(&mut path).changed() {
            set_path((!path.trim().is_empty()).then_some(path.clone()));
            changed = true;
        }
        if current.is_some() && ui.small_button("Clear").clicked() {
            set_path(None);
            changed = true;
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::scene::Scene;

    #[derive(serde::Serialize, serde::Deserialize)]
    struct InspectorFixture {
        health: f32,
    }

    #[typetag::serde(name = "test.inspector_fixture")]
    impl Component for InspectorFixture {
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }

        fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
            vec![ComponentField::float("Health", &mut self.health)]
        }
    }

    #[test]
    fn rotation_editor_conversion_round_trips_euler_angles() {
        let degrees = Vector3::new(35.0, -42.0, 117.0);
        let expected =
            Transform3D::euler_to_quaternion(Transform3D::euler_degrees_to_radians(degrees));
        let displayed =
            Transform3D::euler_radians_to_degrees(Transform3D::quaternion_to_euler(expected));
        let actual =
            Transform3D::euler_to_quaternion(Transform3D::euler_degrees_to_radians(displayed));
        assert!(expected.dot(actual).abs() > 0.9999);
    }

    #[test]
    fn component_property_editors_render_for_supported_components() {
        let mut scene = Scene::new();
        let object = scene.create_object("Properties");
        object.add_component(Transform2D::new());
        object.add_component(Transform3D::new());
        object.add_component(Camera::new_3d(16.0 / 9.0));
        object.add_component(Light::spot(
            Vector3::new(1.0, 1.0, 1.0),
            1.0,
            10.0,
            20.0,
            35.0,
        ));
        object.add_component(Collider2D::ball(0.5));
        object.add_component(Collider3D::ball(0.5));
        object.add_component(RigidBody2D::new());
        object.add_component(RigidBody3D::new());
        let mut mesh = Mesh3D::cube(Vector3::new(1.0, 1.0, 1.0));
        mesh.set_material(0, Material::default());
        object.add_component(mesh);
        object.add_component(Sprite2D::new(Vector2::new(32.0, 32.0)));
        object.add_component(WorldEnvironment::new());
        object.add_component(EguiWidget::button("Test"));

        let mut shared_widget = object
            .get_component::<EguiWidget>()
            .expect("test object has an egui widget")
            .clone();
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            draw_components(ui, &object, &scene, Some(&mut shared_widget));
        });
        output.textures_delta.clear();
    }

    #[test]
    fn custom_component_fields_render_without_builtin_dispatch() {
        let mut scene = Scene::new();
        let object = scene.create_object("Custom Component");
        object.add_component(InspectorFixture { health: 100.0 });
        let context = egui::Context::default();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            draw_components(ui, &object, &scene, None);
        });
        let rendered_text = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>();

        assert!(rendered_text.iter().any(|text| text == "Health"));
        output.textures_delta.clear();
    }

    #[test]
    fn object_picker_filters_selects_clears_and_displays_missing_targets() {
        let mut scene = Scene::new();
        let owner = scene.create_object("Owner");
        let display = scene.create_object("Display");
        display.add_component(EguiWidget::viewport());
        let other = scene.create_object("Not a viewport");
        let owner_ref = ObjectReference::from_object(&owner);
        let mut value = None;
        let context = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 500.0));

        let mut frame = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    draw_object_picker(
                        ui,
                        "Target",
                        &mut value,
                        true,
                        &owner_ref,
                        &object_picker_options(&scene),
                    );
                },
            );
            output.textures_delta.clear();
            output
        };
        let find = |output: &egui::FullOutput, name: &str| {
            output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == name => {
                    Some(text.pos + egui::vec2(4.0, 5.0))
                }
                _ => None,
            })
        };
        let click = |position, pressed| {
            vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                },
            ]
        };

        let output = frame(Vec::new());
        let none = find(&output, "None").unwrap();
        frame(click(none, true));
        frame(click(none, false));
        let output = frame(Vec::new());
        assert!(find(&output, "Not a viewport").is_none());
        let choice = find(&output, "Display").expect("viewport widget is selectable");
        frame(click(choice, true));
        frame(click(choice, false));
        let output = frame(Vec::new());
        assert!(find(&output, "Display").is_some());

        let selected = find(&output, "Display").unwrap();
        frame(click(selected, true));
        frame(click(selected, false));
        let output = frame(Vec::new());
        let clear = find(&output, "None").unwrap();
        frame(click(clear, true));
        frame(click(clear, false));
        let output = frame(Vec::new());
        assert!(find(&output, "None").is_some());
        drop(frame);

        value = Some(ObjectReference::from_object(&other));
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            draw_object_picker(
                ui,
                "Target",
                &mut value,
                true,
                &owner_ref,
                &object_picker_options(&scene),
            );
        });
        output.textures_delta.clear();
        assert!(find(&output, "Missing object").is_some());
    }

    #[test]
    fn object_picker_accepts_only_matching_dragged_objects() {
        let mut scene = Scene::new();
        let owner = scene.create_object("Owner");
        let display = scene.create_object("Display");
        display.add_component(EguiWidget::viewport());
        let other = scene.create_object("Other");
        let owner_ref = ObjectReference::from_object(&owner);
        let mut value = None;
        let context = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 500.0));
        let mut frame = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.add(egui::Button::new("Drag Display").sense(egui::Sense::drag()))
                        .dnd_set_drag_payload(display.identity());
                    ui.add(egui::Button::new("Drag Other").sense(egui::Sense::drag()))
                        .dnd_set_drag_payload(other.identity());
                    draw_object_picker(
                        ui,
                        "Target",
                        &mut value,
                        true,
                        &owner_ref,
                        &object_picker_options(&scene),
                    );
                },
            );
            output.textures_delta.clear();
            output
        };
        let find = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + egui::vec2(4.0, 5.0))
                    }
                    _ => None,
                })
                .unwrap()
        };
        let output = frame(Vec::new());
        let display_pos = find(&output, "Drag Display");
        let other_pos = find(&output, "Drag Other");
        let target_pos = find(&output, "None");
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for source in [other_pos, display_pos] {
            frame(vec![
                egui::Event::PointerMoved(source),
                button(source, true),
            ]);
            frame(vec![egui::Event::PointerMoved(target_pos)]);
            let output = frame(vec![button(target_pos, false)]);
            if source == other_pos {
                assert!(output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "None")));
            }
        }
        drop(frame);
        assert_eq!(value, Some(ObjectReference::from_object(&display)));
    }
}
