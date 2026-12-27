use serde::{Deserialize, Serialize};
use std::any::Any;

use crate::core::scene::Component;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Viewport;

impl Viewport {
    pub fn new() -> Self {
        Self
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
