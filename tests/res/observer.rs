// SPDX-License-Identifier: MIT
use std::{any::Any, time::Duration};

use serde::{Deserialize, Serialize};

use crate::{
    core::{
        components::script_runtime::{ScriptComponent, register_script_component},
        scene::Object,
    },
    user_scripts::script_movement::Movement,
};

#[derive(Default, Deserialize, Serialize)]
pub struct Observer {
    updated: bool,
}

pub const COMPONENT_NAME: &str = "Test Observer";

impl ScriptComponent for Observer {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn update(&mut self, object: &Object, _delta: Duration) {
        if self.updated {
            return;
        }
        if object.name() == "Addition test" {
            assert!(
                object
                    .add_script_component(Movement::default())
                    .unwrap()
                    .is_active()
            );
            assert!(object.get_component::<Movement>().is_some());
            self.updated = true;
            return;
        }
        assert!(object.component_status::<Movement>().is_some());
        if object.name() == "Removal test" {
            assert!(object.remove_component::<Movement>());
            self.updated = true;
            return;
        }
        assert_eq!(object.get_component::<Movement>().unwrap().speed, 1.0);
        object.get_component_mut::<Movement>().unwrap().speed = 2.0;
        self.updated = true;
    }
}

register_script_component!(Observer);
