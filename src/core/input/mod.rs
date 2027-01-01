// SPDX-License-Identifier: MPL-2.0
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
};

use cgmath::Vector2;
pub use winit::event::MouseButton;
pub use winit::keyboard::KeyCode;
use winit::{
    event::{ElementState, MouseScrollDelta, WindowEvent},
    keyboard::{ModifiersState, PhysicalKey},
};

thread_local! {
    static CURRENT_INPUT: RefCell<Option<Input>> = const { RefCell::new(None) };
    static CURSOR_LOCK_REQUEST: Cell<Option<bool>> = const { Cell::new(None) };
}

#[derive(Clone)]
pub struct Input {
    pressed_keys: HashSet<KeyCode>,
    just_pressed_keys: HashSet<KeyCode>,
    just_released_keys: HashSet<KeyCode>,
    pressed_mouse_buttons: HashSet<MouseButton>,
    just_pressed_mouse_buttons: HashSet<MouseButton>,
    just_released_mouse_buttons: HashSet<MouseButton>,
    cursor_position: Option<Vector2<f64>>,
    cursor_delta: Vector2<f32>,
    scroll_delta: Vector2<f32>,
    modifiers: ModifiersState,
    cursor_locked: bool,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            pressed_keys: HashSet::new(),
            just_pressed_keys: HashSet::new(),
            just_released_keys: HashSet::new(),
            pressed_mouse_buttons: HashSet::new(),
            just_pressed_mouse_buttons: HashSet::new(),
            just_released_mouse_buttons: HashSet::new(),
            cursor_position: None,
            cursor_delta: Vector2::new(0.0, 0.0),
            scroll_delta: Vector2::new(0.0, 0.0),
            modifiers: ModifiersState::empty(),
            cursor_locked: false,
        }
    }
}

impl Input {
    /// Returns the current input snapshot during component updates.
    pub fn current() -> Option<Self> {
        CURRENT_INPUT.with(|input| input.borrow().clone())
    }

    /// Requests cursor capture or release during a component update.
    pub fn set_cursor_locked(locked: bool) -> Result<(), &'static str> {
        if CURRENT_INPUT.with(|input| input.borrow().is_none()) {
            return Err("Cursor capture can only be requested during a component update");
        }
        CURSOR_LOCK_REQUEST.with(|request| request.set(Some(locked)));
        Ok(())
    }

    pub fn cursor_locked(&self) -> bool {
        self.cursor_locked
    }

    pub fn is_key_pressed(&self, key: KeyCode) -> bool {
        self.pressed_keys.contains(&key)
    }

    pub fn was_key_just_pressed(&self, key: KeyCode) -> bool {
        self.just_pressed_keys.contains(&key)
    }

    pub fn was_key_just_released(&self, key: KeyCode) -> bool {
        self.just_released_keys.contains(&key)
    }

    pub fn is_mouse_button_pressed(&self, button: MouseButton) -> bool {
        self.pressed_mouse_buttons.contains(&button)
    }

    pub fn was_mouse_button_just_pressed(&self, button: MouseButton) -> bool {
        self.just_pressed_mouse_buttons.contains(&button)
    }

    pub fn was_mouse_button_just_released(&self, button: MouseButton) -> bool {
        self.just_released_mouse_buttons.contains(&button)
    }

    pub fn cursor_position(&self) -> Option<Vector2<f64>> {
        self.cursor_position
    }

    pub fn cursor_delta(&self) -> Vector2<f32> {
        self.cursor_delta
    }

    pub fn scroll_delta(&self) -> Vector2<f32> {
        self.scroll_delta
    }

    pub fn modifiers(&self) -> ModifiersState {
        self.modifiers
    }

    pub fn process_window_event(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(key) = event.physical_key {
                    self.set_key_state(key, event.state);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.set_mouse_button_state(*button, *state);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let position = Vector2::new(position.x, position.y);
                if !self.cursor_locked
                    && let Some(previous) = self.cursor_position
                {
                    self.cursor_delta += Vector2::new(
                        (position.x - previous.x) as f32,
                        (position.y - previous.y) as f32,
                    );
                }
                self.cursor_position = Some(position);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let delta = match delta {
                    MouseScrollDelta::LineDelta(x, y) => Vector2::new(*x, *y),
                    MouseScrollDelta::PixelDelta(position) => {
                        Vector2::new(position.x as f32 / 120.0, position.y as f32 / 120.0)
                    }
                };
                self.scroll_delta += delta;
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
            }
            WindowEvent::Focused(false) => self.release_all(),
            _ => {}
        }
    }

    pub fn clear_frame_state(&mut self) {
        self.just_pressed_keys.clear();
        self.just_released_keys.clear();
        self.just_pressed_mouse_buttons.clear();
        self.just_released_mouse_buttons.clear();
        self.cursor_delta = Vector2::new(0.0, 0.0);
        self.scroll_delta = Vector2::new(0.0, 0.0);
    }

    pub(crate) fn set_cursor_capture(&mut self, locked: bool) {
        self.cursor_locked = locked;
        self.cursor_position = None;
        self.cursor_delta = Vector2::new(0.0, 0.0);
    }

    pub(crate) fn process_raw_mouse_motion(&mut self, delta: (f64, f64)) {
        if self.cursor_locked {
            self.cursor_delta += Vector2::new(delta.0 as f32, delta.1 as f32);
        }
    }

    fn set_key_state(&mut self, key: KeyCode, state: ElementState) {
        match state {
            ElementState::Pressed => {
                if self.pressed_keys.insert(key) {
                    self.just_pressed_keys.insert(key);
                }
            }
            ElementState::Released => {
                if self.pressed_keys.remove(&key) {
                    self.just_released_keys.insert(key);
                }
            }
        }
    }

    fn set_mouse_button_state(&mut self, button: MouseButton, state: ElementState) {
        match state {
            ElementState::Pressed => {
                if self.pressed_mouse_buttons.insert(button) {
                    self.just_pressed_mouse_buttons.insert(button);
                }
            }
            ElementState::Released => {
                if self.pressed_mouse_buttons.remove(&button) {
                    self.just_released_mouse_buttons.insert(button);
                }
            }
        }
    }

    fn release_all(&mut self) {
        self.just_released_keys.extend(self.pressed_keys.drain());
        self.just_released_mouse_buttons
            .extend(self.pressed_mouse_buttons.drain());
        self.cursor_position = None;
    }
}

pub(crate) fn take_cursor_lock_request() -> Option<bool> {
    CURSOR_LOCK_REQUEST.with(Cell::take)
}

pub(crate) fn with_current_input<R>(input: &Input, update: impl FnOnce() -> R) -> R {
    struct RestoreInput(Option<Input>);
    impl Drop for RestoreInput {
        fn drop(&mut self) {
            CURRENT_INPUT.with(|input| *input.borrow_mut() = self.0.take());
        }
    }
    let previous = CURRENT_INPUT.with(|current| current.replace(Some(input.clone())));
    let _restore = RestoreInput(previous);
    update()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_transitions_are_reported_once_and_cleared_per_frame() {
        let mut input = Input::default();
        input.set_key_state(KeyCode::KeyW, ElementState::Pressed);
        input.set_key_state(KeyCode::KeyW, ElementState::Pressed);

        assert!(input.is_key_pressed(KeyCode::KeyW));
        assert!(input.was_key_just_pressed(KeyCode::KeyW));

        input.clear_frame_state();
        assert!(!input.was_key_just_pressed(KeyCode::KeyW));
        assert!(input.is_key_pressed(KeyCode::KeyW));

        input.set_key_state(KeyCode::KeyW, ElementState::Released);
        assert!(!input.is_key_pressed(KeyCode::KeyW));
        assert!(input.was_key_just_released(KeyCode::KeyW));
    }

    #[test]
    fn current_input_is_scoped_and_restored_after_nested_updates() {
        let mut outer = Input::default();
        outer.set_key_state(KeyCode::KeyW, ElementState::Pressed);
        let inner = Input::default();
        assert!(Input::current().is_none());
        with_current_input(&outer, || {
            assert!(Input::current().unwrap().is_key_pressed(KeyCode::KeyW));
            with_current_input(&inner, || {
                assert!(!Input::current().unwrap().is_key_pressed(KeyCode::KeyW));
            });
            assert!(Input::current().unwrap().is_key_pressed(KeyCode::KeyW));
        });
        assert!(Input::current().is_none());
    }

    #[test]
    fn cursor_requests_are_scoped_and_raw_motion_requires_capture() {
        assert!(Input::set_cursor_locked(true).is_err());
        let mut input = Input::default();
        with_current_input(&input, || Input::set_cursor_locked(true).unwrap());
        assert_eq!(take_cursor_lock_request(), Some(true));
        assert_eq!(take_cursor_lock_request(), None);
        input.process_raw_mouse_motion((7.0, -3.0));
        assert_eq!(input.cursor_delta(), Vector2::new(0.0, 0.0));
        input.set_cursor_capture(true);
        input.process_raw_mouse_motion((7.0, -3.0));
        assert_eq!(input.cursor_delta(), Vector2::new(7.0, -3.0));
        input.set_cursor_capture(false);
        assert_eq!(input.cursor_delta(), Vector2::new(0.0, 0.0));
    }
}
