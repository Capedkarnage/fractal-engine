use std::collections::HashSet;

use cgmath::Vector2;
use winit::{
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
};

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
        }
    }
}

impl Input {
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
                if let Some(previous) = self.cursor_position {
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
}
