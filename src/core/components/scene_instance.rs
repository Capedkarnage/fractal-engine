use std::any::Any;

use serde::{Deserialize, Serialize};

use crate::core::scene::Component;

#[derive(Serialize, Deserialize)]
/// A linked scene resource instantiated as this object's children.
///
/// Relative paths are resolved from the scene containing this component.
pub struct SceneInstance {
    scene_path: String,
    #[serde(skip)]
    loaded: bool,
}

impl SceneInstance {
    pub fn new(scene_path: impl Into<String>) -> Self {
        Self {
            scene_path: scene_path.into(),
            loaded: false,
        }
    }

    pub fn scene_path(&self) -> &str {
        &self.scene_path
    }

    pub(crate) fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub(crate) fn set_loaded(&mut self, loaded: bool) {
        self.loaded = loaded;
    }
}

#[typetag::serde(name = "engine.scene_instance")]
impl Component for SceneInstance {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
