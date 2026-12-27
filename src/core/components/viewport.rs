use serde::{Deserialize, Serialize};
use std::any::Any;

use crate::core::scene::{Component, ComponentField, Object, ObjectReference};

#[derive(Debug, Serialize, Deserialize)]
pub struct Viewport {
    #[serde(default)]
    target: Option<ObjectReference>,
    #[serde(default)]
    version: u8,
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
        vec![ComponentField::viewport_target(
            "Display target",
            &mut self.target,
        )]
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
