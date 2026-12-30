use eframe::egui;
use neardesk_protocol::{MouseButton, PhysicalKey};

/// Maps an `egui::PointerButton` to our protocol [`MouseButton`].
#[must_use]
pub fn map_egui_pointer_button(btn: egui::PointerButton) -> MouseButton {
    match btn {
        egui::PointerButton::Primary => MouseButton::Left,
        egui::PointerButton::Secondary => MouseButton::Right,
        egui::PointerButton::Middle => MouseButton::Middle,
        egui::PointerButton::Extra1 => MouseButton::Back,
        egui::PointerButton::Extra2 => MouseButton::Forward,
    }
}

/// Maps an `egui::Key` to our platform-independent [`PhysicalKey`].
#[must_use]
pub fn map_egui_key(key: egui::Key) -> Option<PhysicalKey> {
    use PhysicalKey as P;
    use egui::Key as K;

    Some(match key {
        K::A => P::A,
        K::B => P::B,
        K::C => P::C,
        K::D => P::D,
        K::E => P::E,
        K::F => P::F,
        K::G => P::G,
        K::H => P::H,
        K::I => P::I,
        K::J => P::J,
        K::K => P::K,
        K::L => P::L,
        K::M => P::M,
        K::N => P::N,
        K::O => P::O,
        K::P => P::P,
        K::Q => P::Q,
        K::R => P::R,
        K::S => P::S,
        K::T => P::T,
        K::U => P::U,
        K::V => P::V,
        K::W => P::W,
        K::X => P::X,
        K::Y => P::Y,
        K::Z => P::Z,
        K::Num0 => P::Digit0,
        K::Num1 => P::Digit1,
        K::Num2 => P::Digit2,
        K::Num3 => P::Digit3,
        K::Num4 => P::Digit4,
        K::Num5 => P::Digit5,
        K::Num6 => P::Digit6,
        K::Num7 => P::Digit7,
        K::Num8 => P::Digit8,
        K::Num9 => P::Digit9,
        K::F1 => P::F1,
        K::F2 => P::F2,
        K::F3 => P::F3,
        K::F4 => P::F4,
        K::F5 => P::F5,
        K::F6 => P::F6,
        K::F7 => P::F7,
        K::F8 => P::F8,
        K::F9 => P::F9,
        K::F10 => P::F10,
        K::F11 => P::F11,
        K::F12 => P::F12,
        K::Escape => P::Escape,
        K::Tab => P::Tab,
        K::Space => P::Space,
        K::Enter => P::Enter,
        K::Backspace => P::Backspace,
        K::Delete => P::Delete,
        K::Insert => P::Insert,
        K::Home => P::Home,
        K::End => P::End,
        K::PageUp => P::PageUp,
        K::PageDown => P::PageDown,
        K::ArrowUp => P::ArrowUp,
        K::ArrowDown => P::ArrowDown,
        K::ArrowLeft => P::ArrowLeft,
        K::ArrowRight => P::ArrowRight,
        K::Minus => P::Minus,
        K::Equals => P::Equal,
        K::OpenBracket => P::BracketLeft,
        K::CloseBracket => P::BracketRight,
        K::Backslash => P::Backslash,
        K::Semicolon => P::Semicolon,
        K::Quote => P::Quote,
        K::Backtick => P::Backquote,
        K::Comma => P::Comma,
        K::Period => P::Period,
        K::Slash => P::Slash,
        _ => return None,
    })
}

/// Computes the aspect-ratio-preserving video rectangle inside the available viewport rect.
#[must_use]
pub fn fit_video_rect(available: egui::Rect, video_w: u32, video_h: u32) -> egui::Rect {
    if video_w == 0 || video_h == 0 || available.width() <= 0.0 || available.height() <= 0.0 {
        return available;
    }
    let video_aspect = video_w as f32 / video_h as f32;
    let avail_aspect = available.width() / available.height();
    let (w, h) = if avail_aspect > video_aspect {
        let h = available.height();
        (h * video_aspect, h)
    } else {
        let w = available.width();
        (w, w / video_aspect)
    };
    egui::Rect::from_center_size(available.center(), egui::vec2(w, h))
}

use crate::session::ActiveSession;
use neardesk_protocol::InputEvent;

#[derive(Default)]
pub struct RemoteInput {
    focused: bool,
    modifiers: egui::Modifiers,
    buttons: std::collections::HashSet<MouseButton>,
    wheel: egui::Vec2,
}

impl RemoteInput {
    pub fn forward(
        &mut self,
        i: &egui::InputState,
        rect: egui::Rect,
        session: &ActiveSession,
        overlay: Option<egui::Rect>,
    ) {
        use egui::Event;
        let send = |event| session.send_input(event);
        let in_video = |pos| rect.contains(pos) && !overlay.is_some_and(|r| r.contains(pos));
        if !i.focused {
            if !self.focused {
                return;
            }
            self.focused = false;
            for button in self.buttons.drain() {
                send(InputEvent::MouseButton {
                    button,
                    pressed: false,
                });
            }
            send(InputEvent::ReleaseAllModifiers);
            self.modifiers = Default::default();
            return;
        }
        self.focused = true;
        let mut m = i.modifiers;
        if let Some(down) = super_down() {
            m.mac_cmd = down;
        }
        let old = self.modifiers;
        for (code, was, pressed) in [
            (PhysicalKey::ControlLeft, old.ctrl, m.ctrl),
            (PhysicalKey::ShiftLeft, old.shift, m.shift),
            (PhysicalKey::AltLeft, old.alt, m.alt),
            (PhysicalKey::MetaLeft, old.mac_cmd, m.mac_cmd),
        ] {
            if was != pressed {
                send(InputEvent::Key { code, pressed })
            }
        }
        self.modifiers = m;
        let move_to = |pos: egui::Pos2| {
            let p = (pos - rect.min) / rect.size();
            send(InputEvent::MouseMove {
                x: p.x.clamp(0., 1.),
                y: p.y.clamp(0., 1.),
                display_id: session.display_id(),
            });
        };
        for event in &i.events {
            match *event {
                Event::PointerMoved(pos) if in_video(pos) || !self.buttons.is_empty() => {
                    move_to(pos)
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } => {
                    let button = map_egui_pointer_button(button);
                    if (pressed && in_video(pos) && self.buttons.insert(button))
                        || (!pressed && self.buttons.remove(&button))
                    {
                        move_to(pos);
                        send(InputEvent::MouseButton { button, pressed });
                    }
                }
                Event::MouseWheel { unit, delta, .. }
                    if i.pointer.hover_pos().is_some_and(&in_video) =>
                {
                    self.wheel += delta
                        * match unit {
                            egui::MouseWheelUnit::Point => 1. / 40.,
                            egui::MouseWheelUnit::Line => 1.,
                            egui::MouseWheelUnit::Page => 10.,
                        };
                    let steps = egui::vec2(self.wheel.x.trunc(), self.wheel.y.trunc());
                    self.wheel -= steps;
                    if steps != egui::Vec2::ZERO {
                        send(InputEvent::MouseWheel {
                            delta_x: steps.x,
                            delta_y: steps.y,
                        });
                    }
                }
                Event::Key {
                    physical_key,
                    key,
                    pressed,
                    ..
                } => {
                    if let Some(code) = map_egui_key(physical_key.unwrap_or(key)) {
                        send(InputEvent::Key { code, pressed });
                    }
                }
                Event::Ime(egui::ImeEvent::Commit(ref text)) => {
                    send(InputEvent::Text { text: text.clone() })
                }
                Event::Copy | Event::Cut | Event::Paste(_) => {
                    let code = match event {
                        Event::Copy => PhysicalKey::C,
                        Event::Cut => PhysicalKey::X,
                        _ => PhysicalKey::V,
                    };
                    for pressed in [true, false] {
                        send(InputEvent::Key { code, pressed });
                    }
                }
                _ => {}
            }
        }
    }
}

// egui's command mirrors Ctrl on non-Apple targets. Only query Meta while
// the controller window has focus. Native Wayland has no global keymap.
#[cfg(target_os = "windows")]
fn super_down() -> Option<bool> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetKeyState(key: i32) -> i16;
    }
    // SAFETY: VK_LWIN and VK_RWIN are valid virtual keys.
    Some(unsafe { GetKeyState(0x5b) < 0 || GetKeyState(0x5c) < 0 })
}
#[cfg(target_os = "linux")]
fn super_down() -> Option<bool> {
    use x11rb::{
        connection::Connection, protocol::xproto::ConnectionExt, rust_connection::RustConnection,
    };
    fn open() -> Option<(RustConnection, Vec<usize>)> {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return None;
        }
        let (conn, _) = RustConnection::connect(None).ok()?;
        let min = conn.setup().min_keycode;
        let max = conn.setup().max_keycode;
        let map = conn
            .get_keyboard_mapping(min, max - min + 1)
            .ok()?
            .reply()
            .ok()?;
        let keys = map
            .keysyms
            .chunks(map.keysyms_per_keycode as usize)
            .enumerate()
            .filter_map(|(i, row)| {
                row.iter()
                    .any(|k| matches!(*k, 0xffeb | 0xffec))
                    .then_some(i + min as usize)
            })
            .collect();
        Some((conn, keys))
    }
    thread_local! {
        static X: Option<(RustConnection,Vec<usize>)> = open();
    }
    X.with(|x| {
        let (conn, keys) = x.as_ref()?;
        let state = conn.query_keymap().ok()?.reply().ok()?;
        Some(
            keys.iter()
                .any(|&k| state.keys[k / 8] & (1 << (k % 8)) != 0),
        )
    })
}
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn super_down() -> Option<bool> {
    None
}
