# Rust scripts

Put Rust scripts anywhere under your project's `res/`. The editor loads its most
recently built scripts at startup. Use **Build** on the top bar to compile the
project and reload scripts, press **Play** to build before starting
simulation, or open a scene to build before loading it. A failed build prevents
Play or scene loading. Save scripts in your external editor
first. Build and Play require Cargo and access to the engine source directory;
set `FRACTAL_ENGINE_DIR` if it cannot be discovered automatically.
Play is also blocked if a script attached to the scene is missing from the new
build or its saved state cannot be restored.

Script build caches are kept under the project's `.fractal/` folder. If the
engine changes, rebuild the project. If a startup scene cannot load because its
scripts need rebuilding, the editor opens an empty scene and reports the error;
build, then open the scene from the asset browser.

Scripts receive the same `Object` used by engine components. For example:

```rust
use std::{any::Any, time::Duration};
use serde::{Deserialize, Serialize};
use crate::core::{
    components::script_runtime::{register_script_component, ScriptComponent},
    scene::Object,
    transform::Transform3D,
};

#[derive(Default, Deserialize, Serialize)]
pub struct Movement;

pub const COMPONENT_NAME: &str = "Movement";

impl ScriptComponent for Movement {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn update(&mut self, object: &Object, delta: Duration) {
        if let Some(mut transform) = object.get_component_mut::<Transform3D>() {
            transform.add_rotation(cgmath::Vector3::new(delta.as_secs_f32(), 0.0, 0.0));
        }
    }
}

register_script_component!(Movement);
```

Use the object's regular methods, including `get_component`, `get_component_mut`,
and signals. `start`, `update`, and `fixed_update` have the same object and
duration arguments as engine components. A script can declare component requirements
and inspector fields through `ScriptComponent`.

Scripts can also access other registered scripts by their concrete type with
`object.get_component::<OtherScript>()` and
`object.get_component_mut::<OtherScript>()`. Types must be public and imported
from their generated module; for `res/scripts/PlayerController.rs` this is
`crate::user_scripts::script_scripts_PlayerController::ScriptPlayerControler`.
`component_status::<OtherScript>()`, `remove_component::<OtherScript>()`, and
`ComponentType::of::<OtherScript>()` also work. To add a script instance, use
`object.add_script_component(OtherScript::default())` and handle its `Result`.
As with engine components, an executing component is temporarily unavailable
through its own object's component lookup.

For example, another script can set the example player's manual ground state:

```rust
use crate::user_scripts::script_scripts_PlayerController::ScriptPlayerControler;

if let Some(mut player) = object.get_component_mut::<ScriptPlayerControler>() {
    player.grounded = true;
}
```

During component lifecycle updates, `Input::current()` returns the current
keyboard and mouse snapshot. For example, import
`crate::core::input::{Input, KeyCode}` and check
`Input::current().is_some_and(|input| input.is_key_pressed(KeyCode::KeyW))`.
Outside component updates it returns `None`.
Use `Input::set_cursor_locked(true)` during an update or `start` to request
mouse capture, and `Input::set_cursor_locked(false)` to release it. Capture
is suspended while the editor is paused, stopped, or unfocused; captured
mouse movement is available through `cursor_delta()`. Capture is cleared
when the simulation stops. In the editor, press F5 to play or pause and F8 to stop.
Closing the editor while playing pauses the simulation and releases the cursor;
stop it before saving or quitting.

To expose values in the inspector, store them in the script struct, derive
`Serialize` and `Deserialize`, and return editable fields from `editor_fields`.
For example:

```rust
use std::any::Any;
use serde::{Deserialize, Serialize};
use crate::core::{
    components::script_runtime::{register_script_component, ScriptComponent},
    scene::{ComponentField, Object, ObjectReference},
};

#[derive(Default, Deserialize, Serialize)]
pub struct Follow {
    speed: f32,
    target: Option<ObjectReference>,
}

pub const COMPONENT_NAME: &str = "Follow";

impl ScriptComponent for Follow {
    fn as_any(&self) -> &dyn Any { self }

    fn editor_fields(&mut self) -> Vec<ComponentField<'_>> {
        vec![
            ComponentField::float("Speed", &mut self.speed),
            ComponentField::object("Target", &mut self.target),
        ]
    }

    fn start(&mut self, object: &Object) {
        if let Some(target) = self.target.as_ref().and_then(|target| target.resolve(object)) {
            println!("Following {}", target.name());
        }
    }
}

register_script_component!(Follow);
```

Select the script's object to edit these fields in the inspector. Click an
object picker to select or clear it, or drag an object from the scene tree onto
the picker. A deleted object resolves to `None`. Save the script and
use **Build** (or **Play**) to compile and reload it. Exposed values are saved
with the scene. Script fields support the same editor controls as engine
components, including text, choices, object references, and custom controls.

Drag a scene asset onto a scene-tree object to instantiate it as a child. Linked
scenes appear as blue, collapsed items: double-click to open the source scene,
or right-click and choose **Make Local** to replace the instance with its roots.
Remove components from the instance wrapper first; references to the removed
wrapper must be reassigned. Drag an object from the tree into the asset browser
to save its hierarchy as a `.fscn` file; existing files require confirmation.
The scene-tree header shows the current scene and offers Back to the previous
scene. Before switching scenes or closing the editor, choose **Save and
continue**, **Discard and continue**, or **Cancel**. Saving on exit also applies
pending Game Settings changes.

`Transform3D::add_rotation` and `override_rotation` accept either a quaternion
or a `Vector3<f32>` of Euler angles in radians. Euler rotations apply X, then Y,
then Z; `add_rotation` applies the resulting rotation in local space. Use
`rotation_euler` to read Euler angles, `euler_to_quaternion` and
`quaternion_to_euler` to convert rotations, and `euler_degrees_to_radians` or
`euler_radians_to_degrees` to convert units. The inspector displays degrees.
Euler angles are not unique, especially at gimbal lock.

The editor and scripts share the engine library. Rebuilding the engine itself
requires restarting the editor before loading scripts built against the new engine.
On reload, signal connections made by the script's lifecycle methods or their
callbacks are disconnected, and `start` runs again to register the new callbacks.
Removing the script also disconnects those connections.
When a signal callback refers back to its object, capture `object.downgrade()`
and call `upgrade()` inside the callback instead of capturing an `Object` clone;
otherwise the callback and object can keep each other alive.
Old script libraries stay loaded until the editor exits because engine objects,
callbacks, or threads may still reference their code.
