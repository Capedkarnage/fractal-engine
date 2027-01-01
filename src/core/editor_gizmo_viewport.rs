// SPDX-License-Identifier: GPL-3.0-only
use serde::{Deserialize, Serialize};
use std::any::Any;

use crate::core::scene::Component;

#[doc(hidden)]
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct EditorGizmoViewport;

#[typetag::serde(name = "engine.editor_gizmo_viewport")]
impl Component for EditorGizmoViewport {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
