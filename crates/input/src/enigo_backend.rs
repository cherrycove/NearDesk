use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use remote_assist_protocol::{MouseButton, PhysicalKey};

use crate::{InputError, InputInjector};

/// Cross-platform input injector backed by `enigo` (X11/x11rb & optional Wayland on Linux,
/// CGEvent on macOS, SendInput on Windows).
pub struct EnigoInjector {
    enigo: Enigo,
}

impl EnigoInjector {
    /// Creates a new platform `EnigoInjector`.
    ///
    /// On macOS this requires Accessibility permission (`System Settings -> Privacy & Security -> Accessibility`).
    /// On Linux X11 this connects using pure-Rust `x11rb` (no `libxdo` dependency).
    pub fn new() -> Result<Self, InputError> {
        let settings = Settings {
            linux_delay: 0,
            ..Default::default()
        };
        let enigo = Enigo::new(&settings).map_err(|e| InputError::InitFailed(e.to_string()))?;
        Ok(Self { enigo })
    }
}

fn map_button(button: MouseButton) -> Button {
    match button {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        MouseButton::Middle => Button::Middle,
        MouseButton::Back => Button::Back,
        MouseButton::Forward => Button::Forward,
    }
}

fn map_key(code: PhysicalKey) -> Key {
    match code {
        PhysicalKey::A => Key::Unicode('a'),
        PhysicalKey::B => Key::Unicode('b'),
        PhysicalKey::C => Key::Unicode('c'),
        PhysicalKey::D => Key::Unicode('d'),
        PhysicalKey::E => Key::Unicode('e'),
        PhysicalKey::F => Key::Unicode('f'),
        PhysicalKey::G => Key::Unicode('g'),
        PhysicalKey::H => Key::Unicode('h'),
        PhysicalKey::I => Key::Unicode('i'),
        PhysicalKey::J => Key::Unicode('j'),
        PhysicalKey::K => Key::Unicode('k'),
        PhysicalKey::L => Key::Unicode('l'),
        PhysicalKey::M => Key::Unicode('m'),
        PhysicalKey::N => Key::Unicode('n'),
        PhysicalKey::O => Key::Unicode('o'),
        PhysicalKey::P => Key::Unicode('p'),
        PhysicalKey::Q => Key::Unicode('q'),
        PhysicalKey::R => Key::Unicode('r'),
        PhysicalKey::S => Key::Unicode('s'),
        PhysicalKey::T => Key::Unicode('t'),
        PhysicalKey::U => Key::Unicode('u'),
        PhysicalKey::V => Key::Unicode('v'),
        PhysicalKey::W => Key::Unicode('w'),
        PhysicalKey::X => Key::Unicode('x'),
        PhysicalKey::Y => Key::Unicode('y'),
        PhysicalKey::Z => Key::Unicode('z'),
        PhysicalKey::Digit0 => Key::Unicode('0'),
        PhysicalKey::Digit1 => Key::Unicode('1'),
        PhysicalKey::Digit2 => Key::Unicode('2'),
        PhysicalKey::Digit3 => Key::Unicode('3'),
        PhysicalKey::Digit4 => Key::Unicode('4'),
        PhysicalKey::Digit5 => Key::Unicode('5'),
        PhysicalKey::Digit6 => Key::Unicode('6'),
        PhysicalKey::Digit7 => Key::Unicode('7'),
        PhysicalKey::Digit8 => Key::Unicode('8'),
        PhysicalKey::Digit9 => Key::Unicode('9'),
        PhysicalKey::F1 => Key::F1,
        PhysicalKey::F2 => Key::F2,
        PhysicalKey::F3 => Key::F3,
        PhysicalKey::F4 => Key::F4,
        PhysicalKey::F5 => Key::F5,
        PhysicalKey::F6 => Key::F6,
        PhysicalKey::F7 => Key::F7,
        PhysicalKey::F8 => Key::F8,
        PhysicalKey::F9 => Key::F9,
        PhysicalKey::F10 => Key::F10,
        PhysicalKey::F11 => Key::F11,
        PhysicalKey::F12 => Key::F12,
        PhysicalKey::Escape => Key::Escape,
        PhysicalKey::Tab => Key::Tab,
        PhysicalKey::Space => Key::Space,
        PhysicalKey::Enter => Key::Return,
        PhysicalKey::Backspace => Key::Backspace,
        PhysicalKey::Delete => Key::Delete,
        #[cfg(not(target_os = "macos"))]
        PhysicalKey::Insert => Key::Insert,
        #[cfg(target_os = "macos")]
        PhysicalKey::Insert => Key::Help,
        PhysicalKey::Home => Key::Home,
        PhysicalKey::End => Key::End,
        PhysicalKey::PageUp => Key::PageUp,
        PhysicalKey::PageDown => Key::PageDown,
        PhysicalKey::ArrowUp => Key::UpArrow,
        PhysicalKey::ArrowDown => Key::DownArrow,
        PhysicalKey::ArrowLeft => Key::LeftArrow,
        PhysicalKey::ArrowRight => Key::RightArrow,
        PhysicalKey::Minus => Key::Unicode('-'),
        PhysicalKey::Equal => Key::Unicode('='),
        PhysicalKey::BracketLeft => Key::Unicode('['),
        PhysicalKey::BracketRight => Key::Unicode(']'),
        PhysicalKey::Backslash => Key::Unicode('\\'),
        PhysicalKey::Semicolon => Key::Unicode(';'),
        PhysicalKey::Quote => Key::Unicode('\''),
        PhysicalKey::Backquote => Key::Unicode('`'),
        PhysicalKey::Comma => Key::Unicode(','),
        PhysicalKey::Period => Key::Unicode('.'),
        PhysicalKey::Slash => Key::Unicode('/'),
        PhysicalKey::ControlLeft => Key::LControl,
        PhysicalKey::ControlRight => Key::RControl,
        PhysicalKey::ShiftLeft => Key::LShift,
        PhysicalKey::ShiftRight => Key::RShift,
        PhysicalKey::AltLeft => Key::Alt,
        PhysicalKey::AltRight => Key::Alt,
        PhysicalKey::MetaLeft => Key::Meta,
        PhysicalKey::MetaRight => Key::Meta,
        PhysicalKey::CapsLock => Key::CapsLock,
    }
}

impl InputInjector for EnigoInjector {
    fn move_mouse_abs(&mut self, x: i32, y: i32) -> Result<(), InputError> {
        self.enigo
            .move_mouse(x, y, Coordinate::Abs)
            .map_err(|e| InputError::InjectFailed(e.to_string()))
    }

    fn mouse_button(&mut self, button: MouseButton, pressed: bool) -> Result<(), InputError> {
        let dir = if pressed {
            Direction::Press
        } else {
            Direction::Release
        };
        self.enigo
            .button(map_button(button), dir)
            .map_err(|e| InputError::InjectFailed(e.to_string()))
    }

    fn mouse_wheel(&mut self, delta_x: f32, delta_y: f32) -> Result<(), InputError> {
        if delta_y.abs() > f32::EPSILON {
            let steps = -delta_y.round().clamp(-120., 120.) as i32;
            if steps != 0 {
                self.enigo
                    .scroll(steps, Axis::Vertical)
                    .map_err(|e| InputError::InjectFailed(e.to_string()))?;
            }
        }
        if delta_x.abs() > f32::EPSILON {
            let steps = delta_x.round().clamp(-120., 120.) as i32;
            if steps != 0 {
                self.enigo
                    .scroll(steps, Axis::Horizontal)
                    .map_err(|e| InputError::InjectFailed(e.to_string()))?;
            }
        }
        Ok(())
    }

    fn key(&mut self, code: PhysicalKey, pressed: bool) -> Result<(), InputError> {
        let dir = if pressed {
            Direction::Press
        } else {
            Direction::Release
        };
        self.enigo
            .key(map_key(code), dir)
            .map_err(|e| InputError::InjectFailed(e.to_string()))
    }

    fn text(&mut self, text: &str) -> Result<(), InputError> {
        if text.is_empty() {
            return Ok(());
        }
        self.enigo
            .text(text)
            .map_err(|e| InputError::InjectFailed(e.to_string()))
    }
}
