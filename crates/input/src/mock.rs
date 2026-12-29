use remote_assist_protocol::{MouseButton, PhysicalKey};

use crate::{InputError, InputInjector};

/// Recorded action from [`MockInjector`].
#[derive(Debug, Clone, PartialEq)]
pub enum RecordedAction {
    MouseMove(i32, i32),
    MouseButton(MouseButton, bool),
    MouseWheel(f32, f32),
    Key(PhysicalKey, bool),
    Text(String),
}

/// Deterministic in-memory input injector used for automated tests and headless runs.
#[derive(Debug, Default)]
pub struct MockInjector {
    actions: Vec<RecordedAction>,
}

impl MockInjector {
    #[must_use]
    pub fn actions(&self) -> &[RecordedAction] {
        &self.actions
    }

    pub fn clear(&mut self) {
        self.actions.clear();
    }
}

impl InputInjector for MockInjector {
    fn move_mouse_abs(&mut self, x: i32, y: i32) -> Result<(), InputError> {
        self.actions.push(RecordedAction::MouseMove(x, y));
        Ok(())
    }

    fn mouse_button(&mut self, button: MouseButton, pressed: bool) -> Result<(), InputError> {
        self.actions
            .push(RecordedAction::MouseButton(button, pressed));
        Ok(())
    }

    fn mouse_wheel(&mut self, delta_x: f32, delta_y: f32) -> Result<(), InputError> {
        self.actions
            .push(RecordedAction::MouseWheel(delta_x, delta_y));
        Ok(())
    }

    fn key(&mut self, code: PhysicalKey, pressed: bool) -> Result<(), InputError> {
        self.actions.push(RecordedAction::Key(code, pressed));
        Ok(())
    }

    fn text(&mut self, text: &str) -> Result<(), InputError> {
        self.actions.push(RecordedAction::Text(text.to_string()));
        Ok(())
    }
}
