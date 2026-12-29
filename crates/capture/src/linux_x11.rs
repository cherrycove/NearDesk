use std::time::Instant;

use remote_assist_protocol::PixelFormat;
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as RandrExt;
use x11rb::protocol::xproto::{ConnectionExt as XprotoExt, ImageFormat};
use x11rb::rust_connection::RustConnection;

use crate::{CaptureError, CapturedFrame, DisplayInfo, ScreenCapturer, quick_frame_hash};

/// Pure-Rust Linux X11 screen capturer using `x11rb` (zero external C headers needed).
pub struct X11Capturer {
    conn: RustConnection,
    root: u32,
    displays: Vec<DisplayInfo>,
    selected_idx: usize,
    start: Instant,
    last_hash: Option<u64>,
}

impl X11Capturer {
    pub fn new() -> Result<Self, CaptureError> {
        let (conn, screen_num) = RustConnection::connect(None)
            .map_err(|e| CaptureError::SessionUnavailable(format!("X11 connect failed: {e}")))?;
        let screen = conn
            .setup()
            .roots
            .get(screen_num)
            .ok_or(CaptureError::NoDisplays)?;
        let root = screen.root;
        let root_w = u32::from(screen.width_in_pixels);
        let root_h = u32::from(screen.height_in_pixels);

        let mut displays = enumerate_randr_monitors(&conn, root).unwrap_or_default();
        if displays.is_empty() {
            displays.push(DisplayInfo {
                id: 0,
                name: format!("X11 Root ({root_w}x{root_h})"),
                width: root_w,
                height: root_h,
                x: 0,
                y: 0,
                scale_factor: 1.0,
                is_primary: true,
            });
        }

        let selected_idx = displays.iter().position(|d| d.is_primary).unwrap_or(0);

        Ok(Self {
            conn,
            root,
            displays,
            selected_idx,
            start: Instant::now(),
            last_hash: None,
        })
    }
}

fn enumerate_randr_monitors(
    conn: &RustConnection,
    root: u32,
) -> Result<Vec<DisplayInfo>, CaptureError> {
    let reply = conn
        .randr_get_monitors(root, true)
        .map_err(|e| CaptureError::Backend(e.to_string()))?
        .reply()
        .map_err(|e| CaptureError::Backend(e.to_string()))?;

    let mut out = Vec::with_capacity(reply.monitors.len());
    for (idx, m) in reply.monitors.into_iter().enumerate() {
        out.push(DisplayInfo {
            id: idx as u32,
            name: format!("X11 Monitor {} ({}x{})", idx, m.width, m.height),
            width: u32::from(m.width),
            height: u32::from(m.height),
            x: i32::from(m.x),
            y: i32::from(m.y),
            scale_factor: 1.0,
            is_primary: m.primary,
        });
    }
    Ok(out)
}

impl ScreenCapturer for X11Capturer {
    fn displays(&self) -> &[DisplayInfo] {
        &self.displays
    }

    fn selected_display(&self) -> &DisplayInfo {
        &self.displays[self.selected_idx]
    }

    fn select_display(&mut self, display_id: u32) -> Result<(), CaptureError> {
        let idx = self
            .displays
            .iter()
            .position(|d| d.id == display_id)
            .ok_or(CaptureError::DisplayNotFound(display_id))?;
        self.selected_idx = idx;
        self.last_hash = None;
        Ok(())
    }

    fn capture_frame(&mut self) -> Result<CapturedFrame, CaptureError> {
        let disp = &self.displays[self.selected_idx];
        // Even dimensions ensure compatibility with H.264 YUV420 encoders.
        let width = (disp.width & !1).max(2);
        let height = (disp.height & !1).max(2);
        let x = i16::try_from(disp.x).unwrap_or(0);
        let y = i16::try_from(disp.y).unwrap_or(0);
        let w16 =
            u16::try_from(width).map_err(|_| CaptureError::Backend("width overflow".into()))?;
        let h16 =
            u16::try_from(height).map_err(|_| CaptureError::Backend("height overflow".into()))?;

        let reply = self
            .conn
            .get_image(ImageFormat::Z_PIXMAP, self.root, x, y, w16, h16, !0)
            .map_err(|e| CaptureError::Backend(format!("X11 GetImage send failed: {e}")))?
            .reply()
            .map_err(|e| CaptureError::Backend(format!("X11 GetImage reply failed: {e}")))?;

        let mut data = reply.data;
        // X11 24/32-bit ZPixmap is typically BGRX on little-endian; set alpha to 0xFF.
        let expected_len = (width as usize) * (height as usize) * 4;
        if data.len() == expected_len {
            for px in data.chunks_exact_mut(4) {
                px[3] = 0xFF;
            }
        } else {
            return Err(CaptureError::Backend(format!(
                "unexpected X11 ZPixmap size: got {} bytes, expected {} (depth={})",
                data.len(),
                expected_len,
                reply.depth
            )));
        }

        let hash = quick_frame_hash(&data);
        let changed = self.last_hash != Some(hash);
        self.last_hash = Some(hash);
        let timestamp_us = u64::try_from(self.start.elapsed().as_micros()).unwrap_or(u64::MAX);

        Ok(CapturedFrame {
            width,
            height,
            stride: (width as usize) * 4,
            pixel_format: PixelFormat::Bgra,
            timestamp_us,
            changed,
            data: data.into(),
        })
    }
}
