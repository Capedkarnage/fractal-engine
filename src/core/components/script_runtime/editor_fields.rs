// SPDX-License-Identifier: GPL-3.0-only
use std::ffi::c_void;

use super::{RuntimeScriptComponent, ScriptEditorField, copy_descriptor_text};
use crate::core::{
    components::ui::component_properties,
    scene::{ComponentField, ObjectReference},
};

impl RuntimeScriptComponent {
    pub(crate) fn draw_fields(
        &mut self,
        ui: &mut egui::Ui,
        owner: &ObjectReference,
        options: &[component_properties::ObjectPickerOption],
    ) -> usize {
        let mut field_context = ScriptFieldUiContext {
            ui: ui as *mut egui::Ui,
            owner,
            options,
            unsupported: 0,
        };
        let unsupported = unsafe {
            (self.registry.api.draw_fields)(
                self.script_index,
                self.handle,
                (&mut field_context as *mut ScriptFieldUiContext).cast(),
                draw_script_field,
            )
        };
        unsupported.max(field_context.unsupported)
    }
}

struct ScriptFieldUiContext<'a> {
    ui: *mut egui::Ui,
    owner: &'a ObjectReference,
    options: &'a [component_properties::ObjectPickerOption],
    unsupported: usize,
}

unsafe extern "C" fn draw_script_field(context: *mut c_void, field: ScriptEditorField) -> bool {
    let Some(context) = (unsafe { context.cast::<ScriptFieldUiContext>().as_mut() }) else {
        return false;
    };
    let Some(ui) = (unsafe { context.ui.as_mut() }) else {
        return false;
    };
    let name = match copy_descriptor_text(field.name, field.name_len, "inspector field name") {
        Ok(name) => name,
        Err(error) => {
            log::error!("{error}");
            context.unsupported += 1;
            return false;
        }
    };
    let changed = match field.kind {
        0 => {
            let Some(value) = (unsafe { field.value.cast::<bool>().as_mut() }) else {
                return false;
            };
            ui.checkbox(value, name).changed()
        }
        1 => {
            let Some(value) = (unsafe { field.value.cast::<f32>().as_mut() }) else {
                return false;
            };
            ui.horizontal(|ui| {
                ui.label(name);
                let drag = egui::DragValue::new(value);
                if field.has_range {
                    ui.add(drag.range(field.range_min as f32..=field.range_max as f32))
                        .changed()
                } else {
                    ui.add(drag).changed()
                }
            })
            .inner
        }
        2 => {
            let Some(value) = (unsafe { field.value.cast::<i32>().as_mut() }) else {
                return false;
            };
            ui.horizontal(|ui| {
                ui.label(name);
                ui.add(egui::DragValue::new(value)).changed()
            })
            .inner
        }
        3 => {
            let Some(value) = (unsafe { field.value.cast::<i64>().as_mut() }) else {
                return false;
            };
            ui.horizontal(|ui| {
                ui.label(name);
                ui.add(egui::DragValue::new(value)).changed()
            })
            .inner
        }
        4..=7 => draw_script_vector_field(ui, &name, field),
        8 => draw_script_float_array(ui, &name, field),
        9 => {
            let Some(value) = (unsafe { field.value.cast::<Option<ObjectReference>>().as_mut() })
            else {
                return false;
            };
            component_properties::draw_object_picker(
                ui,
                &name,
                value,
                field.value_count != 0,
                context.owner,
                context.options,
            )
        }
        10 => {
            let Some(field) =
                (unsafe { field.value.cast::<Option<ComponentField<'_>>>().as_mut() })
                    .and_then(Option::take)
            else {
                context.unsupported += 1;
                return false;
            };
            component_properties::draw_component_field(ui, field, context.owner, context.options)
        }
        _ => {
            context.unsupported += 1;
            false
        }
    };
    changed
}

fn draw_script_vector_field(ui: &mut egui::Ui, name: &str, field: ScriptEditorField) -> bool {
    let integer = field.kind == 6 || field.kind == 7;
    let count = if field.kind == 4 || field.kind == 6 {
        2
    } else {
        3
    };
    let pointers = [field.value, field.value2, field.value3];
    ui.horizontal(|ui| {
        ui.label(name);
        let mut changed = false;
        for pointer in pointers.into_iter().take(count) {
            if integer {
                let Some(value) = (unsafe { pointer.cast::<i64>().as_mut() }) else {
                    continue;
                };
                changed |= ui.add(egui::DragValue::new(value)).changed();
            } else {
                let Some(value) = (unsafe { pointer.cast::<f32>().as_mut() }) else {
                    continue;
                };
                changed |= ui.add(egui::DragValue::new(value)).changed();
            }
        }
        changed
    })
    .inner
}

fn draw_script_float_array(ui: &mut egui::Ui, name: &str, field: ScriptEditorField) -> bool {
    if field.value_count == 0 {
        return false;
    }
    if field.value.is_null() {
        return false;
    }
    let values =
        unsafe { std::slice::from_raw_parts_mut(field.value.cast::<f32>(), field.value_count) };
    ui.horizontal(|ui| {
        ui.label(name);
        let mut changed = false;
        for (index, value) in values.iter_mut().enumerate() {
            let drag = egui::DragValue::new(value).prefix(format!("{index}: "));
            if field.has_range {
                changed |= ui
                    .add(drag.range(field.range_min as f32..=field.range_max as f32))
                    .changed();
            } else {
                changed |= ui.add(drag).changed();
            }
        }
        changed
    })
    .inner
}
