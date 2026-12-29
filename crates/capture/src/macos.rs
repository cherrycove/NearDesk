//! macOS native screen capture backend built on Apple's `ScreenCaptureKit`.
//!
//! Requires Screen Recording permission in:
//! `System Settings -> Privacy & Security -> Screen & System Audio Recording`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use remote_assist_protocol::PixelFormat;
use screencapturekit::prelude::*;

use crate::{CaptureError, CapturedFrame, DisplayInfo, ScreenCapturer, quick_frame_hash};

struct SharedLatestFrame {
    data: Arc<Vec<u8>>,
    width: u32,
    height: u32,
    stride: usize,
    seq: u64,
}

/// macOS `ScreenCaptureKit` screen capturer.
pub struct MacOsScreenCapturer {
    displays: Vec<DisplayInfo>,
    selected_idx: usize,
    stream: SCStream,
    latest: Arc<Mutex<Option<SharedLatestFrame>>>,
    last_seq: u64,
    last_hash: Option<u64>,
    start: Instant,
}

impl MacOsScreenCapturer {
    pub fn new() -> Result<Self, CaptureError> {
        let content = SCShareableContent::get().map_err(|e| {
            CaptureError::PermissionDenied(format!(
                "ScreenCaptureKit failed to enumerate displays ({e:?}). \
                 Grant Screen Recording permission in System Settings -> Privacy & Security -> Screen & System Audio Recording."
            ))
        })?;

        let sc_displays = content.displays();
        if sc_displays.is_empty() {
            return Err(CaptureError::NoDisplays);
        }

        let displays: Vec<DisplayInfo> = sc_displays
            .iter()
            .enumerate()
            .map(|(idx, d)| {
                let factor = scale(d);
                DisplayInfo {
                    id: d.display_id(),
                    name: format!(
                        "macOS Display {} ({}x{})",
                        d.display_id(),
                        d.width(),
                        d.height()
                    ),
                    width: (d.frame().size.width as f32 * factor).round() as u32,
                    height: (d.frame().size.height as f32 * factor).round() as u32,
                    x: d.frame().origin.x as i32,
                    y: d.frame().origin.y as i32,
                    scale_factor: factor,
                    is_primary: idx == 0,
                }
            })
            .collect();

        let primary = &sc_displays[0];
        let latest: Arc<Mutex<Option<SharedLatestFrame>>> = Arc::new(Mutex::new(None));
        let stream = start_sc_stream(primary, Arc::clone(&latest))?;

        Ok(Self {
            displays,
            selected_idx: 0,
            stream,
            latest,
            last_seq: 0,
            last_hash: None,
            start: Instant::now(),
        })
    }
}

fn scale(display: &SCDisplay) -> f32 {
    SCContentFilter::create()
        .with_display(display)
        .with_excluding_windows(&[])
        .build()
        .map(|f| f.point_pixel_scale().max(1.))
        .unwrap_or(1.)
}

fn start_sc_stream(
    display: &SCDisplay,
    latest: Arc<Mutex<Option<SharedLatestFrame>>>,
) -> Result<SCStream, CaptureError> {
    let filter = SCContentFilter::create()
        .with_display(display)
        .with_excluding_windows(&[])
        .build()
        .map_err(|e| CaptureError::Backend(format!("SCContentFilter build failed: {e:?}")))?;

    let factor = filter.point_pixel_scale().max(1.);
    let width = (((display.frame().size.width as f32 * factor).round() as u32) & !1).max(2);
    let height = (((display.frame().size.height as f32 * factor).round() as u32) & !1).max(2);

    let config = SCStreamConfiguration::new()
        .with_width(width)
        .with_height(height)
        .with_pixel_format(screencapturekit::stream::configuration::PixelFormat::BGRA)
        .with_shows_cursor(true);

    let mut stream = SCStream::new(&filter, &config)
        .map_err(|e| CaptureError::Backend(format!("SCStream::new failed: {e:?}")))?;

    stream
        .add_output_handler(
            move |sample: CMSampleBuffer, of_type: SCStreamOutputType| {
                if of_type != SCStreamOutputType::Screen {
                    return;
                }
                if let Some(pixel_buf) = sample.pixel_buffer() {
                    if let Ok(guard) =
                        pixel_buf.lock(screencapturekit::cv::CVPixelBufferLockFlags::READ_ONLY)
                    {
                        let w = pixel_buf.width() as u32;
                        let h = pixel_buf.height() as u32;
                        let stride = pixel_buf.bytes_per_row();
                        // SAFETY: the BGRA surface is read-only and locked for the entire copy.
                        let Some(raw) = (unsafe { guard.as_slice() }) else {
                            return;
                        };
                        let row_bytes = (w as usize) * 4;
                        let mut packed = Vec::with_capacity(row_bytes * (h as usize));
                        for y in 0..(h as usize) {
                            let start = y * stride;
                            let end = start + row_bytes;
                            if end <= raw.len() {
                                packed.extend_from_slice(&raw[start..end]);
                            }
                        }
                        if packed.len() == row_bytes * (h as usize) {
                            if let Ok(mut slot) = latest.lock() {
                                let seq_counter =
                                    slot.as_ref().map_or(1, |f| f.seq.wrapping_add(1));
                                *slot = Some(SharedLatestFrame {
                                    data: packed.into(),
                                    width: w,
                                    height: h,
                                    stride: row_bytes,
                                    seq: seq_counter,
                                });
                            }
                        }
                    }
                }
            },
            SCStreamOutputType::Screen,
        )
        .map_err(|e| CaptureError::Backend(format!("add_output_handler failed: {e:?}")))?;

    stream
        .start_capture()
        .map_err(|e| CaptureError::Backend(format!("start_capture failed: {e:?}")))?;

    Ok(stream)
}

impl Drop for MacOsScreenCapturer {
    fn drop(&mut self) {
        let _ = self.stream.stop_capture();
    }
}

impl ScreenCapturer for MacOsScreenCapturer {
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
        let content =
            SCShareableContent::get().map_err(|e| CaptureError::Backend(e.to_string()))?;
        let displays = content.displays();
        let display = displays
            .iter()
            .find(|d| d.display_id() == display_id)
            .ok_or(CaptureError::DisplayNotFound(display_id))?;
        let latest = Arc::new(Mutex::new(None));
        let stream = start_sc_stream(display, Arc::clone(&latest))?;
        let _ = self.stream.stop_capture();
        self.stream = stream;
        self.latest = latest;
        self.last_seq = 0;
        self.last_hash = None;
        self.selected_idx = idx;
        Ok(())
    }

    fn capture_frame(&mut self) -> Result<CapturedFrame, CaptureError> {
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            if let Ok(guard) = self.latest.lock() {
                if let Some(ref frame) = *guard {
                    let hash = if self.last_seq == frame.seq {
                        self.last_hash.unwrap_or_default()
                    } else {
                        quick_frame_hash(&frame.data)
                    };
                    let changed = self.last_hash != Some(hash);
                    self.last_seq = frame.seq;
                    self.last_hash = Some(hash);
                    let timestamp_us =
                        u64::try_from(self.start.elapsed().as_micros()).unwrap_or(u64::MAX);
                    return Ok(CapturedFrame {
                        width: frame.width,
                        height: frame.height,
                        stride: frame.stride,
                        pixel_format: PixelFormat::Bgra,
                        timestamp_us,
                        changed,
                        data: frame.data.clone(),
                    });
                }
            }
            if Instant::now() >= deadline {
                return Err(CaptureError::Backend(
                    "timed out waiting for first ScreenCaptureKit frame".to_string(),
                ));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
