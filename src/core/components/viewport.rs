// SPDX-License-Identifier: MPL-2.0
use serde::{Deserialize, Serialize};
use std::any::Any;

use crate::core::scene::{Component, ComponentField, Object, ObjectReference};

#[cfg(feature = "editor")]
#[path = "../editor_gizmo_viewport.rs"]
mod editor_gizmo_viewport;
#[cfg(feature = "editor")]
pub use editor_gizmo_viewport::EditorGizmoViewport;

#[derive(Debug, Serialize, Deserialize)]
pub struct Viewport {
    #[serde(default)]
    target: Option<ObjectReference>,
    #[serde(default)]
    version: u8,
    #[serde(default)]
    transparent: bool,
}

impl Default for Viewport {
    fn default() -> Self {
        Self::new()
    }
}

impl Viewport {
    pub fn new() -> Self {
        Self {
            target: None,
            version: 1,
            transparent: false,
        }
    }

    pub fn target(&self) -> Option<&ObjectReference> {
        self.target.as_ref()
    }

    pub fn for_target(target: &Object) -> Self {
        let mut viewport = Self::new();
        viewport.set_target(Some(ObjectReference::from_object(target)));
        viewport
    }

    pub fn set_target(&mut self, target: Option<ObjectReference>) {
        self.target = target;
        self.version = 1;
    }

    pub fn transparent(&self) -> bool {
        self.transparent
    }

    pub fn set_transparent(&mut self, transparent: bool) {
        self.transparent = transparent;
    }

    pub(crate) fn migrate_legacy_target(&mut self, target: Option<ObjectReference>) {
        if self.version == 0 {
            self.target = target;
            self.version = 1;
        }
    }
}

#[typetag::serde(name = "engine.viewport")]
impl Component for Viewport {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        vec![
            ComponentField::viewport_target("Display target", &mut self.target),
            ComponentField::boolean("Transparent", &mut self.transparent),
        ]
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ViewportScene;

#[typetag::serde(name = "engine.viewport_scene")]
impl Component for ViewportScene {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
