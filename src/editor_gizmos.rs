// SPDX-License-Identifier: GPL-3.0-only
use cgmath::{
    InnerSpace, Matrix3, Matrix4, Quaternion, Rad, Rotation3, SquareMatrix, Vector2, Vector3,
    Vector4,
};
use fractal_engine_runtime::{
    core::{
        components::camera::Camera,
        render::editor_gizmo_transforms,
        scene::Object,
        transform::{Transform2D, Transform3D},
    },
    egui,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
enum Tool {
    #[default]
    Move,
    Rotate,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
enum Space {
    #[default]
    World,
    Local,
}

#[derive(Clone, Copy)]
enum Initial {
    TwoD(Transform2D),
    ThreeD(Transform3D),
}

struct Drag {
    object: Object,
    tool: Tool,
    space: Space,
    scale_axis: usize,
    start: egui::Pos2,
    origin: egui::Pos2,
    screen_axis: egui::Vec2,
    ring_basis: [egui::Vec2; 2],
    world_axis: Vector3<f32>,
    parent_inverse: Matrix3<f32>,
    rotation_sign: f32,
    distance: f32,
    initial: Initial,
    last_angle: Option<f32>,
    total_angle: f32,
}

pub struct TransformGizmos {
    tool: Tool,
    space: Space,
    preferred_space: Space,
    snap: bool,
    move_snap: f32,
    rotate_snap: f32,
    scale_snap: f32,
    drag: Option<Drag>,
}

impl Default for TransformGizmos {
    fn default() -> Self {
        Self {
            tool: Tool::Move,
            space: Space::World,
            preferred_space: Space::World,
            snap: false,
            move_snap: 1.0,
            rotate_snap: 15.0,
            scale_snap: 0.1,
            drag: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GizmoSettings {
    tool: Tool,
    space: Space,
    snap: bool,
    move_snap: f32,
    rotate_snap: f32,
    scale_snap: f32,
}

impl Default for GizmoSettings {
    fn default() -> Self {
        TransformGizmos::default().settings()
    }
}

impl GizmoSettings {
    pub fn is_valid(&self) -> bool {
        [self.move_snap, self.rotate_snap, self.scale_snap]
            .into_iter()
            .all(|step| step.is_finite() && step > 0.0)
    }
}

fn project(point: Vector3<f32>, projection: Matrix4<f32>, rect: egui::Rect) -> Option<egui::Pos2> {
    let clip = projection * Vector4::new(point.x, point.y, point.z, 1.0);
    if !clip.w.is_finite() || clip.w <= 0.001 {
        return None;
    }
    let x = clip.x / clip.w;
    let y = clip.y / clip.w;
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    Some(egui::pos2(
        rect.center().x + x * rect.width() * 0.5,
        rect.center().y - y * rect.height() * 0.5,
    ))
}

fn segment_distance(point: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let line = b - a;
    let t = if line.length_sq() > 0.0 {
        ((point - a).dot(line) / line.length_sq()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    point.distance(a + line * t)
}

fn ring_angle(point: egui::Pos2, origin: egui::Pos2, basis: [egui::Vec2; 2]) -> Option<f32> {
    let determinant = basis[0].x * basis[1].y - basis[0].y * basis[1].x;
    if determinant.abs() < 10.0 {
        return None;
    }
    let p = point - origin;
    Some(
        ((basis[0].x * p.y - basis[0].y * p.x) / determinant)
            .atan2((p.x * basis[1].y - p.y * basis[1].x) / determinant),
    )
}

fn snap(value: f32, enabled: bool, step: f32) -> f32 {
    if enabled && step.is_finite() && step > 0.0 {
        (value / step).round() * step
    } else {
        value
    }
}

impl TransformGizmos {
    pub fn settings(&self) -> GizmoSettings {
        GizmoSettings {
            tool: self.tool,
            space: self.preferred_space,
            snap: self.snap,
            move_snap: self.move_snap,
            rotate_snap: self.rotate_snap,
            scale_snap: self.scale_snap,
        }
    }

    pub fn apply_settings(&mut self, settings: &GizmoSettings) {
        self.tool = settings.tool;
        self.space = settings.space;
        self.preferred_space = settings.space;
        self.snap = settings.snap;
        self.move_snap = settings.move_snap;
        self.rotate_snap = settings.rotate_snap;
        self.scale_snap = settings.scale_snap;
        self.drag = None;
    }

    pub fn overlay_frame(style: &egui::Style) -> egui::Frame {
        egui::Frame::popup(style).shadow(egui::epaint::Shadow::NONE)
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        rect: egui::Rect,
        selected: Option<&Object>,
        camera: &Object,
    ) {
        egui::Area::new(egui::Id::unique("editor_transform_toolbar"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min + egui::vec2(8.0, 8.0))
            .show(ctx, |ui| {
                Self::overlay_frame(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut self.tool, Tool::Move, "Move");
                        ui.selectable_value(&mut self.tool, Tool::Rotate, "Rotate");
                        ui.selectable_value(&mut self.tool, Tool::Scale, "Scale");
                        ui.separator();
                        if ui
                            .selectable_label(self.space == Space::World, "World")
                            .clicked()
                        {
                            self.preferred_space = Space::World;
                        }
                        if ui
                            .selectable_label(self.space == Space::Local, "Local")
                            .clicked()
                        {
                            self.preferred_space = Space::Local;
                        }
                        ui.checkbox(&mut self.snap, "Snap");
                        ui.menu_button("Snap settings", |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Move");
                                ui.add(
                                    egui::DragValue::new(&mut self.move_snap)
                                        .range(0.001..=10000.0)
                                        .speed(0.1),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("Rotate (degrees)");
                                ui.add(
                                    egui::DragValue::new(&mut self.rotate_snap)
                                        .range(0.1..=360.0)
                                        .speed(1.0),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.label("Scale");
                                ui.add(
                                    egui::DragValue::new(&mut self.scale_snap)
                                        .range(0.001..=100.0)
                                        .speed(0.01),
                                );
                            });
                        });
                    });
                });
            });

        let Some(object) = selected else {
            self.space = self.preferred_space;
            self.drag = None;
            return;
        };
        let initial = if object
            .component_status::<Transform3D>()
            .is_some_and(|s| s.is_active())
        {
            object
                .get_component::<Transform3D>()
                .map(|t| Initial::ThreeD(*t))
        } else if object
            .component_status::<Transform2D>()
            .is_some_and(|s| s.is_active())
        {
            object
                .get_component::<Transform2D>()
                .map(|t| Initial::TwoD(*t))
        } else {
            None
        };
        let Some(initial) = initial else {
            self.drag = None;
            return;
        };
        let is_2d = matches!(initial, Initial::TwoD(_));
        let Some((world, parent, camera_linear)) = editor_gizmo_transforms(object, camera, is_2d)
        else {
            self.drag = None;
            return;
        };
        let Some(parent_inverse) = parent.invert() else {
            self.drag = None;
            return;
        };
        let Some(camera_inverse) = camera_linear.invert() else {
            return;
        };
        let Some(camera_component) = camera.get_component::<Camera>() else {
            return;
        };
        let projection = cgmath::perspective(
            cgmath::Deg(camera_component.fov_y_degrees()),
            rect.width() / rect.height(),
            camera_component.near(),
            camera_component.far(),
        ) * Matrix4::from(camera_inverse);
        let center = world.w.truncate();
        let Some(origin) = project(center, projection, rect) else {
            self.drag = None;
            return;
        };
        if !rect.contains(origin) {
            self.drag = None;
            return;
        }
        let distance = (camera_inverse * center).z.abs()
            * (camera_component.fov_y_degrees().to_radians() * 0.5).tan()
            * 0.35;
        if !distance.is_finite() || distance <= 0.0001 {
            return;
        }
        let rotation = match initial {
            Initial::ThreeD(t) => Matrix3::from(t.rotation()),
            Initial::TwoD(t) => Matrix3::from_angle_z(Rad(t.rotation())),
        };
        let local = parent * rotation;
        let parent_lengths = [
            parent.x.magnitude(),
            parent.y.magnitude(),
            parent.z.magnitude(),
        ];
        let parent_uniform = (parent_lengths[0] - parent_lengths[1]).abs() < 1.0e-4
            && (is_2d || (parent_lengths[1] - parent_lengths[2]).abs() < 1.0e-4)
            && parent.x.dot(parent.y).abs() < 1.0e-4
            && parent.x.dot(parent.z).abs() < 1.0e-4
            && parent.y.dot(parent.z).abs() < 1.0e-4;
        let world_axes = [Vector3::unit_x(), Vector3::unit_y(), Vector3::unit_z()];
        let local_columns = [local.x, local.y, local.z];
        let world_scale_representable =
            world_axes
                .iter()
                .take(if is_2d { 2 } else { 3 })
                .all(|axis| {
                    local_columns
                        .iter()
                        .take(if is_2d { 2 } else { 3 })
                        .any(|column| {
                            column.magnitude2() > 1.0e-8
                                && column.normalize().dot(*axis).abs() > 0.9999
                        })
                });
        let next_space = if self.preferred_space == Space::World
            && ((self.tool == Tool::Rotate && !parent_uniform)
                || (self.tool == Tool::Scale && !world_scale_representable))
        {
            Space::Local
        } else {
            self.preferred_space
        };
        if self.space != next_space {
            self.space = next_space;
            self.drag = None;
        }
        let axes = if self.space == Space::World {
            world_axes
        } else {
            [
                local.x.normalize(),
                local.y.normalize(),
                local.z.normalize(),
            ]
        };
        let colors = [
            egui::Color32::from_rgb(240, 70, 70),
            egui::Color32::from_rgb(90, 220, 100),
            egui::Color32::from_rgb(80, 140, 255),
        ];
        let painter = ctx
            .layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::unique("editor_transform_gizmo"),
            ))
            .with_clip_rect(rect);
        let pointer = ctx
            .pointer_interact_pos()
            .or_else(|| ctx.pointer_hover_pos());
        let mut closest: Option<(f32, usize, usize, egui::Vec2, [egui::Vec2; 2])> = None;
        for axis in 0..3 {
            if is_2d
                && ((self.tool == Tool::Rotate && axis != 2)
                    || (self.tool != Tool::Rotate && axis == 2))
            {
                continue;
            }
            let scale_axis = if self.tool == Tool::Scale && self.space == Space::World {
                match local_columns.iter().position(|column| {
                    column.magnitude2() > 1.0e-8
                        && column.normalize().dot(axes[axis]).abs() > 0.9999
                }) {
                    Some(index) if !is_2d || index < 2 => index,
                    _ => continue,
                }
            } else {
                axis
            };

            if self.tool == Tool::Rotate {
                let a = axes[(axis + 1) % 3];
                let b = axes[(axis + 2) % 3];
                let (Some(pa), Some(pb)) = (
                    project(center + a * distance, projection, rect),
                    project(center + b * distance, projection, rect),
                ) else {
                    continue;
                };
                let basis = [pa - origin, pb - origin];
                if ring_angle(origin + basis[0], origin, basis).is_none() {
                    continue;
                }
                let mut previous = None;
                for step in 0..=48 {
                    let angle = std::f32::consts::TAU * step as f32 / 48.0;
                    let Some(point) = project(
                        center + (a * angle.cos() + b * angle.sin()) * distance,
                        projection,
                        rect,
                    ) else {
                        continue;
                    };
                    if let Some(last) = previous {
                        painter.line_segment([last, point], egui::Stroke::new(2.0, colors[axis]));
                        if let Some(pointer) = pointer {
                            let d = segment_distance(pointer, last, point);
                            if d < 8.0 && closest.as_ref().is_none_or(|current| d < current.0) {
                                closest = Some((d, axis, scale_axis, egui::Vec2::ZERO, basis));
                            }
                        }
                    }
                    previous = Some(point);
                }
            } else if let Some(end) = project(center + axes[axis] * distance, projection, rect) {
                let direction = end - origin;
                if direction.length() < 5.0 {
                    continue;
                }
                painter.line_segment([origin, end], egui::Stroke::new(3.0, colors[axis]));
                if self.tool == Tool::Scale {
                    painter.rect_filled(
                        egui::Rect::from_center_size(end, egui::vec2(9.0, 9.0)),
                        0.0,
                        colors[axis],
                    );
                } else if let Some(end) = project(center + axes[axis] * distance, projection, rect)
                {
                    let direction = end - origin;
                    if direction.length() < 5.0 {
                        continue;
                    }
                    painter.line_segment([origin, end], egui::Stroke::new(3.0, colors[axis]));
                    if self.tool == Tool::Scale {
                        painter.rect_filled(
                            egui::Rect::from_center_size(end, egui::vec2(9.0, 9.0)),
                            0.0,
                            colors[axis],
                        );
                    } else {
                        let dir = direction.normalized();
                        let perp = egui::vec2(-dir.y, dir.x);
                        let tip = end + dir * 4.0;
                        let base = end - dir * 8.0;
                        let half_width = 5.5;
                        painter.add(egui::Shape::convex_polygon(
                            vec![tip, base + perp * half_width, base - perp * half_width],
                            colors[axis],
                            egui::Stroke::NONE,
                        ));
                    }
                    if let Some(pointer) = pointer {
                        let d = segment_distance(pointer, origin + direction * 0.18, end);
                        if d < 8.0 && closest.as_ref().is_none_or(|current| d < current.0) {
                            closest = Some((d, axis, scale_axis, direction, [egui::Vec2::ZERO; 2]));
                        }
                    }
                }
                if let Some(pointer) = pointer {
                    let d = segment_distance(pointer, origin + direction * 0.18, end);
                    if d < 8.0 && closest.as_ref().is_none_or(|current| d < current.0) {
                        closest = Some((d, axis, scale_axis, direction, [egui::Vec2::ZERO; 2]));
                    }
                }
            }
        }
        if self.drag.as_ref().is_some_and(|drag| {
            !drag.object.is_same_object(object)
                || drag.tool != self.tool
                || drag.space != self.space
        }) {
            self.drag = None;
        }
        let handle_point = self
            .drag
            .as_ref()
            .map(|drag| drag.start)
            .or(pointer)
            .unwrap_or(origin);
        let response = egui::Area::new(egui::Id::unique("editor_transform_handle"))
            .order(egui::Order::Foreground)
            .movable(false)
            .interactable(closest.is_some() || self.drag.is_some())
            .constrain(false)
            .fixed_pos(handle_point - egui::vec2(10.0, 10.0))
            .show(ctx, |ui| {
                ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::drag())
                    .1
            })
            .inner;
        if response.is_pointer_button_down_on()
            && ctx.input(|input| input.pointer.button_pressed(egui::PointerButton::Primary))
            && let Some((_, axis, scale_axis, screen_axis, ring_basis)) = closest
            && let Some(start) = response.interact_pointer_pos()
        {
            self.drag = Some(Drag {
                object: object.clone_handle(),
                tool: self.tool,
                space: self.space,
                scale_axis,
                start,
                origin,
                screen_axis,
                ring_basis,
                world_axis: axes[axis],
                parent_inverse,
                distance,
                initial,
                rotation_sign: if self.space == Space::World {
                    parent.determinant().signum()
                } else {
                    1.0
                },
                last_angle: ring_angle(start, origin, ring_basis),
                total_angle: 0.0,
            });
        }
        if let Some(drag) = &mut self.drag
            && let Some(position) = ctx.pointer_interact_pos()
            && (ctx.input(|input| input.pointer.primary_down()) || response.drag_stopped())
        {
            let amount = if drag.tool == Tool::Rotate {
                if let Some(angle) = ring_angle(position, drag.origin, drag.ring_basis) {
                    if let Some(previous) = drag.last_angle {
                        drag.total_angle += (angle - previous + std::f32::consts::PI)
                            .rem_euclid(std::f32::consts::TAU)
                            - std::f32::consts::PI;
                    }
                    drag.last_angle = Some(angle);
                }
                drag.total_angle
            } else {
                (position - drag.start).dot(drag.screen_axis) / drag.screen_axis.length_sq()
            };
            match drag.initial {
                Initial::ThreeD(initial) => {
                    if let Some(mut transform) = object.get_component_mut::<Transform3D>() {
                        *transform = initial;
                        match drag.tool {
                            Tool::Move => transform.translate_position(
                                drag.parent_inverse
                                    * drag.world_axis
                                    * snap(amount * drag.distance, self.snap, self.move_snap),
                            ),
                            Tool::Rotate => {
                                let axis =
                                    (drag.parent_inverse * drag.world_axis * drag.rotation_sign)
                                        .normalize();
                                let angle = snap(amount.to_degrees(), self.snap, self.rotate_snap)
                                    .to_radians();
                                transform.override_rotation(
                                    Quaternion::from_axis_angle(axis, Rad(angle))
                                        * initial.rotation(),
                                );
                            }
                            Tool::Scale => {
                                let mut scale = initial.scale();
                                scale[drag.scale_axis] += snap(amount, self.snap, self.scale_snap);
                                transform.override_scale(scale);
                            }
                        }
                    }
                }
                Initial::TwoD(initial) => {
                    if let Some(mut transform) = object.get_component_mut::<Transform2D>() {
                        *transform = initial;
                        match drag.tool {
                            Tool::Move => {
                                let delta = drag.parent_inverse
                                    * drag.world_axis
                                    * snap(amount * drag.distance, self.snap, self.move_snap);
                                transform.translate_position(Vector2::new(delta.x, delta.y));
                            }
                            Tool::Rotate => transform.override_rotation(
                                initial.rotation()
                                    + snap(amount.to_degrees(), self.snap, self.rotate_snap)
                                        .to_radians()
                                        * drag.rotation_sign,
                            ),
                            Tool::Scale => {
                                let mut scale = initial.scale();
                                scale[drag.scale_axis] += snap(amount, self.snap, self.scale_snap);
                                transform.override_scale(scale);
                            }
                        }
                    }
                }
            }
        }
        if response.drag_stopped() || !ctx.input(|input| input.pointer.primary_down()) {
            self.drag = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fractal_engine_runtime::core::scene::Scene;

    fn drag(
        gizmos: &mut TransformGizmos,
        object: &Object,
        camera: &Object,
        start: egui::Pos2,
        end: egui::Pos2,
    ) {
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |_| {
                    gizmos.show(&ctx, rect, Some(object), camera);
                },
            );
            output.textures_delta.clear();
        };
        frame(vec![]);
        frame(vec![egui::Event::PointerMoved(start)]);
        frame(vec![
            egui::Event::PointerMoved(start),
            egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        frame(vec![egui::Event::PointerMoved(end)]);
        frame(vec![egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
    }

    fn camera(scene: &mut Scene) -> Object {
        let camera = scene.create_object("Camera");
        let mut transform = Transform3D::new();
        transform.override_position(Vector3::new(0.0, 0.0, 3.0));
        camera.add_component(transform);
        camera.add_component(Camera::new_3d(4.0 / 3.0));
        camera
    }

    #[test]
    fn dragging_world_move_snaps_and_respects_rotated_parent() {
        let mut scene = Scene::new();
        let mut parent = scene.create_object("Parent");
        let mut parent_transform = Transform3D::new();
        parent_transform
            .override_rotation(Quaternion::from_angle_z(Rad(std::f32::consts::FRAC_PI_2)));
        parent.add_component(parent_transform);
        let object = parent.create_object("Object");
        object.add_component(Transform3D::new());
        let camera = camera(&mut scene);
        let mut gizmos = TransformGizmos {
            snap: true,
            move_snap: 0.1,
            ..Default::default()
        };
        drag(
            &mut gizmos,
            &object,
            &camera,
            egui::pos2(470.0, 300.0),
            egui::pos2(500.0, 300.0),
        );
        let position = object.get_component::<Transform3D>().unwrap().position();
        assert!(
            position.x.abs() < 0.001 && (position.y + 0.1).abs() < 0.001,
            "{position:?}"
        );
    }

    #[test]
    fn dragging_rotation_and_scale_handles_snaps_in_2d() {
        let mut scene = Scene::new();
        let object = scene.create_object("Object");
        object.add_component(Transform2D::new());
        let camera = camera(&mut scene);
        let mut gizmos = TransformGizmos {
            tool: Tool::Rotate,
            snap: true,
            ..Default::default()
        };
        drag(
            &mut gizmos,
            &object,
            &camera,
            egui::pos2(505.0, 300.0),
            egui::pos2(400.0, 195.0),
        );
        let rotation = object.get_component::<Transform2D>().unwrap().rotation();
        assert!(
            (rotation - std::f32::consts::FRAC_PI_2).abs() < 0.01,
            "{rotation}"
        );
        gizmos.tool = Tool::Scale;
        gizmos.space = Space::Local;
        gizmos.preferred_space = Space::Local;
        drag(
            &mut gizmos,
            &object,
            &camera,
            egui::pos2(400.0, 230.0),
            egui::pos2(400.0, 200.0),
        );
        let scale = object.get_component::<Transform2D>().unwrap().scale();
        assert!(
            (scale.x - 1.3).abs() < 0.01 && (scale.y - 1.0).abs() < 0.01,
            "{scale:?}"
        );
    }

    #[test]
    fn world_scale_uses_the_matching_rotated_local_axis() {
        let mut scene = Scene::new();
        let object = scene.create_object("Object");
        let mut transform = Transform3D::new();
        transform.override_rotation(Quaternion::from_angle_z(Rad(std::f32::consts::FRAC_PI_2)));
        object.add_component(transform);
        let camera = camera(&mut scene);
        let mut gizmos = TransformGizmos {
            tool: Tool::Scale,
            snap: true,
            ..Default::default()
        };
        drag(
            &mut gizmos,
            &object,
            &camera,
            egui::pos2(470.0, 300.0),
            egui::pos2(500.0, 300.0),
        );
        let scale = object.get_component::<Transform3D>().unwrap().scale();
        assert!(
            (scale.x - 1.0).abs() < 0.01 && (scale.y - 1.3).abs() < 0.01,
            "{scale:?}"
        );
    }

    #[test]
    fn dragging_a_3d_rotation_ring_changes_the_object() {
        let mut scene = Scene::new();
        let object = scene.create_object("Object");
        object.add_component(Transform3D::new());
        let camera = camera(&mut scene);
        let mut gizmos = TransformGizmos {
            tool: Tool::Rotate,
            snap: true,
            ..Default::default()
        };
        drag(
            &mut gizmos,
            &object,
            &camera,
            egui::pos2(505.0, 300.0),
            egui::pos2(400.0, 195.0),
        );
        let rotation = object.get_component::<Transform3D>().unwrap().rotation();
        let rotated = cgmath::Rotation::rotate_vector(&rotation, Vector3::unit_x());
        assert!(
            (rotated - Vector3::unit_y()).magnitude() < 0.01,
            "{rotated:?}"
        );
    }

    #[test]
    fn world_scaling_automatically_switches_to_local_when_shear_is_required() {
        let mut scene = Scene::new();
        let object = scene.create_object("Object");
        let mut transform = Transform3D::new();
        transform.override_rotation(Quaternion::from_angle_z(Rad(std::f32::consts::FRAC_PI_4)));
        object.add_component(transform);
        let camera = camera(&mut scene);
        let mut gizmos = TransformGizmos {
            tool: Tool::Scale,
            ..Default::default()
        };
        drag(
            &mut gizmos,
            &object,
            &camera,
            egui::pos2(449.0, 251.0),
            egui::pos2(470.0, 230.0),
        );
        assert!(matches!(gizmos.space, Space::Local));
        assert!(object.get_component::<Transform3D>().unwrap().scale().x > 1.1);
    }

    #[test]
    fn world_rotation_switches_to_local_under_nonuniform_parent() {
        let mut scene = Scene::new();
        let mut parent = scene.create_object("Parent");
        let mut parent_transform = Transform3D::new();
        parent_transform.override_scale(Vector3::new(2.0, 1.0, 1.0));
        parent.add_component(parent_transform);
        let object = parent.create_object("Object");
        object.add_component(Transform3D::new());
        let camera = camera(&mut scene);
        let mut gizmos = TransformGizmos {
            tool: Tool::Rotate,
            ..Default::default()
        };
        drag(
            &mut gizmos,
            &object,
            &camera,
            egui::pos2(505.0, 300.0),
            egui::pos2(400.0, 195.0),
        );
        assert!(matches!(gizmos.space, Space::Local));
        assert!(
            object
                .get_component::<Transform3D>()
                .unwrap()
                .rotation()
                .v
                .z
                .abs()
                > 0.1
        );
    }

    #[test]
    fn preferred_world_returns_when_shear_is_no_longer_required() {
        let mut scene = Scene::new();
        let object = scene.create_object("Object");
        let mut transform = Transform3D::new();
        transform.override_rotation(Quaternion::from_angle_z(Rad(std::f32::consts::FRAC_PI_4)));
        object.add_component(transform);
        let camera = camera(&mut scene);
        let mut gizmos = TransformGizmos {
            tool: Tool::Scale,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let frame = |gizmos: &mut TransformGizmos| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |_| {
                    gizmos.show(&ctx, rect, Some(&object), &camera);
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut gizmos);
        assert!(gizmos.space == Space::Local && gizmos.settings().space == Space::World);
        gizmos.tool = Tool::Move;
        frame(&mut gizmos);
        assert!(gizmos.space == Space::World);
        gizmos.tool = Tool::Scale;
        frame(&mut gizmos);
        gizmos.preferred_space = Space::Local;
        gizmos.tool = Tool::Move;
        frame(&mut gizmos);
        assert!(gizmos.space == Space::Local);
        gizmos.preferred_space = Space::World;
        gizmos.tool = Tool::Scale;
        object
            .get_component_mut::<Transform3D>()
            .unwrap()
            .override_rotation(Quaternion::from_angle_z(Rad(0.0)));
        frame(&mut gizmos);
        assert!(gizmos.space == Space::World);
    }

    #[test]
    fn explicitly_selecting_local_while_forced_keeps_it_selected() {
        let mut scene = Scene::new();
        let object = scene.create_object("Object");
        let mut transform = Transform3D::new();
        transform.override_rotation(Quaternion::from_angle_z(Rad(std::f32::consts::FRAC_PI_4)));
        object.add_component(transform);
        let camera = camera(&mut scene);
        let mut gizmos = TransformGizmos {
            tool: Tool::Scale,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let frame = |gizmos: &mut TransformGizmos, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |_| {
                    gizmos.show(&ctx, rect, Some(&object), &camera);
                },
            );
            output.textures_delta.clear();
            output
        };
        frame(&mut gizmos, vec![]);
        let output = frame(&mut gizmos, vec![]);
        let local = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "Local" => {
                    Some(text.pos + egui::vec2(4.0, 6.0))
                }
                _ => None,
            })
            .expect("Local button is visible");
        for pressed in [true, false] {
            frame(
                &mut gizmos,
                vec![
                    egui::Event::PointerMoved(local),
                    egui::Event::PointerButton {
                        pos: local,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(gizmos.settings().space == Space::Local);
        gizmos.tool = Tool::Move;
        frame(&mut gizmos, vec![]);
        assert!(gizmos.space == Space::Local);
    }
}
