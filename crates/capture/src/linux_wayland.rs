//! Optional runtime helper uses the session bus and the permission-scoped
//! PipeWire fd. Neither a global PipeWire node nor XWayland input is used.
#![cfg(feature = "wayland-pipewire")]
use crate::{CaptureError, CapturedFrame, DisplayInfo, ScreenCapturer, quick_frame_hash};
use remote_assist_protocol::{InputEvent, MouseButton, PixelFormat};
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

struct Portal {
    child: Child,
    display: DisplayInfo,
    latest: Arc<Mutex<CapturedFrame>>,
    input: Option<mpsc::SyncSender<InputEvent>>,
    start: Instant,
}
impl Drop for Portal {
    fn drop(&mut self) {
        // Closing stdin lets the helper release held keys and close the portal.
        self.input.take();
        for _ in 0..10 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_frame(out: &mut impl Read) -> std::io::Result<CapturedFrame> {
    let mut header = [0; 12];
    out.read_exact(&mut header)?;
    let mut values = header
        .chunks_exact(4)
        .map(|v| u32::from_le_bytes(v.try_into().unwrap()));
    let (width, height, stride) = (
        values.next().unwrap(),
        values.next().unwrap(),
        values.next().unwrap(),
    );
    if !(16..=16384).contains(&width)
        || !(16..=16384).contains(&height)
        || stride < width * 4
        || stride as u64 * height as u64 > 256 * 1024 * 1024
    {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; (stride * height) as usize];
    out.read_exact(&mut data)?;
    Ok(CapturedFrame {
        width,
        height,
        stride: stride as usize,
        pixel_format: PixelFormat::Bgra,
        timestamp_us: 0,
        changed: true,
        data: data.into(),
    })
}

pub fn portal_capturer() -> Result<Box<dyn ScreenCapturer>, CaptureError> {
    let mut child = Command::new("/usr/bin/python3")
        .args(["-I", "-u", "-c", include_str!("portal.py")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| CaptureError::SessionUnavailable(e.to_string()))?;
    let mut out = child.stdout.take().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let Ok(first) = read_frame(&mut out) else {
            return;
        };
        let mut hash = quick_frame_hash(&first.data);
        let latest = Arc::new(Mutex::new(first));
        if tx.send(latest.clone()).is_err() {
            return;
        }
        while let Ok(frame) = read_frame(&mut out) {
            let h = quick_frame_hash(&frame.data);
            if hash != h {
                *latest.lock().unwrap() = frame;
                hash = h;
            }
        }
    });
    let Ok(latest) = rx.recv_timeout(Duration::from_secs(75)) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(CaptureError::PermissionDenied(
            "portal closed or no PipeWire frame".into(),
        ));
    };
    let (input, events) = mpsc::sync_channel(128);
    std::thread::spawn(move || {
        for ev in events {
            if let Some(line) = command(ev)
                && writeln!(stdin, "{line}").is_err()
            {
                break;
            }
        }
    });
    let f = latest.lock().unwrap();
    let display = DisplayInfo {
        id: 0,
        name: "Portal selection".into(),
        width: f.width,
        height: f.height,
        x: 0,
        y: 0,
        scale_factor: 1.,
        is_primary: true,
    };
    drop(f);
    Ok(Box::new(Portal {
        child,
        display,
        latest,
        input: Some(input),
        start: Instant::now(),
    }))
}

impl ScreenCapturer for Portal {
    fn displays(&self) -> &[DisplayInfo] {
        std::slice::from_ref(&self.display)
    }
    fn selected_display(&self) -> &DisplayInfo {
        &self.display
    }
    fn select_display(&mut self, id: u32) -> Result<(), CaptureError> {
        if id == 0 {
            Ok(())
        } else {
            Err(CaptureError::DisplayNotFound(id))
        }
    }
    fn portal_input(&self) -> Option<mpsc::SyncSender<InputEvent>> {
        self.input.clone()
    }
    fn capture_frame(&mut self) -> Result<CapturedFrame, CaptureError> {
        if !matches!(self.child.try_wait(), Ok(None)) {
            return Err(CaptureError::SessionUnavailable("portal closed".into()));
        }
        let mut f = self.latest.lock().unwrap();
        f.timestamp_us = self.start.elapsed().as_micros() as u64;
        let result = f.clone();
        f.changed = false;
        Ok(result)
    }
}

fn command(ev: InputEvent) -> Option<String> {
    Some(match ev {
        InputEvent::MouseMove { x, y, .. } if x.is_finite() && y.is_finite() => {
            format!("move {} {}", x.clamp(0., 1.), y.clamp(0., 1.))
        }
        InputEvent::MouseButton { button, pressed } => format!(
            "button {} {}",
            match button {
                MouseButton::Left => 272,
                MouseButton::Right => 273,
                MouseButton::Middle => 274,
                MouseButton::Back => 275,
                MouseButton::Forward => 276,
            },
            pressed as u8
        ),
        InputEvent::MouseWheel { delta_x, delta_y }
            if delta_x.is_finite() && delta_y.is_finite() =>
        {
            format!("wheel {delta_x} {delta_y}")
        }
        InputEvent::ReleaseAllModifiers => "release".into(),
        InputEvent::Key { code, pressed } => format!("key {} {}", evdev(code), pressed as u8),
        _ => return None,
    })
}
fn evdev(code: remote_assist_protocol::PhysicalKey) -> i32 {
    use remote_assist_protocol::PhysicalKey::*;
    match code {
        A => 30,
        B => 48,
        C => 46,
        D => 32,
        E => 18,
        F => 33,
        G => 34,
        H => 35,
        I => 23,
        J => 36,
        K => 37,
        L => 38,
        M => 50,
        N => 49,
        O => 24,
        P => 25,
        Q => 16,
        R => 19,
        S => 31,
        T => 20,
        U => 22,
        V => 47,
        W => 17,
        X => 45,
        Y => 21,
        Z => 44,
        Digit0 => 11,
        Digit1 => 2,
        Digit2 => 3,
        Digit3 => 4,
        Digit4 => 5,
        Digit5 => 6,
        Digit6 => 7,
        Digit7 => 8,
        Digit8 => 9,
        Digit9 => 10,
        F1 => 59,
        F2 => 60,
        F3 => 61,
        F4 => 62,
        F5 => 63,
        F6 => 64,
        F7 => 65,
        F8 => 66,
        F9 => 67,
        F10 => 68,
        F11 => 87,
        F12 => 88,
        Escape => 1,
        Tab => 15,
        Space => 57,
        Enter => 28,
        Backspace => 14,
        Delete => 111,
        Insert => 110,
        Home => 102,
        End => 107,
        PageUp => 104,
        PageDown => 109,
        ArrowUp => 103,
        ArrowDown => 108,
        ArrowLeft => 105,
        ArrowRight => 106,
        Minus => 12,
        Equal => 13,
        BracketLeft => 26,
        BracketRight => 27,
        Backslash => 43,
        Semicolon => 39,
        Quote => 40,
        Backquote => 41,
        Comma => 51,
        Period => 52,
        Slash => 53,
        ControlLeft => 29,
        ControlRight => 97,
        ShiftLeft => 42,
        ShiftRight => 54,
        AltLeft => 56,
        AltRight => 100,
        MetaLeft => 125,
        MetaRight => 126,
        CapsLock => 58,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portal_frame_and_keys() {
        let mut packed = [16u32, 16, 64]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>();
        packed.resize(12 + 16 * 64, 25);
        assert_eq!(read_frame(&mut packed.as_slice()).unwrap().data.len(), 1024);
        assert!(read_frame(&mut &packed[..20]).is_err());
        assert_eq!(
            command(InputEvent::Key {
                code: remote_assist_protocol::PhysicalKey::MetaLeft,
                pressed: true
            })
            .as_deref(),
            Some("key 125 1")
        );
        assert_eq!(
            command(InputEvent::ReleaseAllModifiers).as_deref(),
            Some("release")
        );
    }
}
