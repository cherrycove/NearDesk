use std::time::Instant;

use remote_assist_protocol::PixelFormat;

use crate::{CaptureError, CapturedFrame, DisplayInfo, ScreenCapturer};

/// High-contrast synthetic desktop generator for headless testing, sharpness inspection,
/// and end-to-end latency benchmarking.
///
/// Renders a dark editor-style background, 1px alignment grid, color reference swatches,
/// crisp bitmap text banner, and a smoothly moving cursor/frame indicator.
pub struct SyntheticCapturer {
    displays: Vec<DisplayInfo>,
    selected_idx: usize,
    frame_index: u64,
    start: Instant,
    static_mode: bool,
    buffer: std::sync::Arc<Vec<u8>>,
    background: Vec<u8>,
}

impl SyntheticCapturer {
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        // Ensure even dimensions for YUV420 / H.264 encoders.
        let w = (width.max(64)) & !1;
        let h = (height.max(64)) & !1;
        let mut displays = vec![DisplayInfo {
            id: 0,
            name: format!("Synthetic Display ({w}x{h})"),
            width: w,
            height: h,
            x: 0,
            y: 0,
            scale_factor: 1.0,
            is_primary: true,
        }];
        displays.push(DisplayInfo {
            id: 1,
            name: "Synthetic portrait".into(),
            x: w as i32,
            y: 0,
            width: h,
            height: w,
            is_primary: false,
            scale_factor: 1.0,
        });
        let buffer = vec![0u8; (w as usize) * (h as usize) * 4];
        Self {
            displays,
            selected_idx: 0,
            frame_index: 0,
            start: Instant::now(),
            static_mode: false,
            buffer: buffer.into(),
            background: vec![],
        }
    }

    /// When enabled, only frame 0 is marked `changed = true` and subsequent frames remain static.
    #[must_use]
    pub fn with_static_mode(mut self, static_mode: bool) -> Self {
        self.static_mode = static_mode;
        self
    }

    fn render_pattern(&mut self, w: usize, h: usize, tick: u64) {
        let stride = w * 4;
        let buffer = std::sync::Arc::make_mut(&mut self.buffer);
        let bar_h = 20.min(h / 8);
        let pointer = |tick: u64| {
            (
                ((tick as usize * 17) % w.saturating_sub(40).max(1)) + 16,
                (((tick as usize * 11) % h.saturating_sub(140).max(1)) + 110).min(h - 24),
            )
        };
        if tick == 0 {
            buffer.resize(stride * h, 0);
            // Dark editor background (#181C24) with 1px grid every 64px
            for y in 0..h {
                let row_off = y * stride;
                let is_grid_y = y % 64 == 0;
                for x in 0..w {
                    let px = row_off + x * 4;
                    let is_grid = is_grid_y || (x % 64 == 0);
                    let (b, g, r) = if is_grid {
                        (0x42, 0x38, 0x2E)
                    } else {
                        (0x24, 0x1C, 0x18)
                    };
                    buffer[px] = b;
                    buffer[px + 1] = g;
                    buffer[px + 2] = r;
                    buffer[px + 3] = 0xFF;
                }
            }

            // Top color bar swatches for BT.709 color accuracy checks
            let colors: [(u8, u8, u8); 6] = [
                (0xFF, 0xFF, 0xFF), // White
                (0x40, 0xD0, 0xFF), // Warm Yellow/Amber (BGR)
                (0xE8, 0xC8, 0x40), // Cyan
                (0x60, 0xD8, 0x60), // Green
                (0x60, 0x60, 0xF0), // Red
                (0xF0, 0x80, 0x40), // Blue
            ];

            let swatch_w = (w / colors.len()).max(1);
            for (i, &(b, g, r)) in colors.iter().enumerate() {
                let x0 = i * swatch_w;
                let x1 = ((i + 1) * swatch_w).min(w);
                fill_rect(buffer, w, h, x0, 0, x1 - x0, bar_h, b, g, r);
            }

            // High-contrast crisp text lines (1px / 2px sharp strokes for readability checks)
            draw_text_8x8(
                buffer,
                w,
                h,
                24,
                bar_h + 24,
                2,
                "REMOTE-ASSIST M1 MVP",
                (0xF8, 0xF4, 0xEE),
            );
            draw_text_8x8(
                buffer,
                w,
                h,
                24,
                bar_h + 80,
                1,
                "0123456789 ABCDEFGHIJKLMNOPQRSTUVWXYZ",
                (0xE0, 0xE0, 0xE0),
            );

            self.background.clone_from(buffer);
        } else {
            let (x, y) = pointer(tick - 1);
            for (x, y, rw, rh) in [(x, y, 22, 22), (24, bar_h + 52, 380, 14)] {
                for row in y..(y + rh).min(h) {
                    let range = row * stride + x * 4..row * stride + (x + rw).min(w) * 4;
                    buffer[range.clone()].copy_from_slice(&self.background[range]);
                }
            }
        }
        let status_line = format!("FRAME {:05}  {}X{}", tick, w, h);
        draw_text_8x8(
            buffer,
            w,
            h,
            24,
            bar_h + 52,
            2,
            &status_line,
            (0x88, 0xE5, 0x9A),
        );
        let (cx, cy) = pointer(tick);
        fill_rect(buffer, w, h, cx, cy, 22, 22, 0x30, 0xA0, 0xFF);
        fill_rect(buffer, w, h, cx + 4, cy + 4, 14, 14, 0x10, 0x10, 0x10);
        fill_rect(buffer, w, h, cx + 9, cy + 9, 4, 4, 0xFF, 0xFF, 0xFF);
    }
}

impl ScreenCapturer for SyntheticCapturer {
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
        self.frame_index = 0;
        Ok(())
    }

    fn capture_frame(&mut self) -> Result<CapturedFrame, CaptureError> {
        let disp = &self.displays[self.selected_idx];
        let w = disp.width as usize;
        let h = disp.height as usize;

        let changed = !self.static_mode || self.frame_index == 0;
        if changed {
            let tick = self.frame_index;
            self.render_pattern(w, h, tick);
        }
        self.frame_index = self.frame_index.wrapping_add(1);

        let timestamp_us = u64::try_from(self.start.elapsed().as_micros()).unwrap_or(u64::MAX);
        Ok(CapturedFrame {
            width: w as u32,
            height: h as u32,
            stride: w * 4,
            pixel_format: PixelFormat::Bgra,
            timestamp_us,
            changed,
            data: self.buffer.clone(),
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_rect(
    buf: &mut [u8],
    img_w: usize,
    img_h: usize,
    x: usize,
    y: usize,
    rw: usize,
    rh: usize,
    b: u8,
    g: u8,
    r: u8,
) {
    let x_end = (x + rw).min(img_w);
    let y_end = (y + rh).min(img_h);
    let stride = img_w * 4;
    for py in y..y_end {
        let row = py * stride;
        for px in x..x_end {
            let idx = row + px * 4;
            buf[idx] = b;
            buf[idx + 1] = g;
            buf[idx + 2] = r;
            buf[idx + 3] = 0xFF;
        }
    }
}

/// Minimal 5x7 crisp bitmap font renderer (zero external font dependencies) for testing text sharpness.
#[allow(clippy::too_many_arguments)]
fn draw_text_8x8(
    buf: &mut [u8],
    img_w: usize,
    img_h: usize,
    mut x: usize,
    y: usize,
    scale: usize,
    text: &str,
    bgr: (u8, u8, u8),
) {
    for ch in text.chars() {
        let glyph = glyph_5x7(ch.to_ascii_uppercase());
        for (row_idx, &bits) in glyph.iter().enumerate() {
            for col_idx in 0..5 {
                if (bits >> (4 - col_idx)) & 1 == 1 {
                    fill_rect(
                        buf,
                        img_w,
                        img_h,
                        x + col_idx * scale,
                        y + row_idx * scale,
                        scale,
                        scale,
                        bgr.0,
                        bgr.1,
                        bgr.2,
                    );
                }
            }
        }
        x += 6 * scale;
        if x + 6 * scale >= img_w {
            break;
        }
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        ':' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00],
        _ => [0x00; 7],
    }
}

#[cfg(test)]
mod tests {
    use remote_assist_protocol::PixelFormat;

    use crate::{ScreenCapturer, SyntheticCapturer};

    #[test]
    fn synthetic_capturer_produces_valid_bgra_frames() {
        let mut cap = SyntheticCapturer::new(320, 180);
        assert_eq!(cap.displays().len(), 2);
        let f1 = cap.capture_frame().expect("frame 1");
        let f2 = cap.capture_frame().expect("frame 2");
        assert_eq!(f1.width, 320);
        assert_eq!(f1.height, 180);
        assert_eq!(f1.stride, 320 * 4);
        assert_eq!(f1.pixel_format, PixelFormat::Bgra);
        assert_eq!(f1.data.len(), 320 * 180 * 4);
        assert!(f1.changed);
        assert!(f2.changed);
        assert_ne!(f1.data, f2.data);
    }

    #[test]
    fn synthetic_capturer_static_mode_marks_unchanged() {
        let mut cap = SyntheticCapturer::new(160, 120).with_static_mode(true);
        let f1 = cap.capture_frame().expect("frame 1");
        let f2 = cap.capture_frame().expect("frame 2");
        assert!(f1.changed);
        assert!(!f2.changed);
        assert_eq!(f1.data, f2.data);
    }
}
