//! Windows native screen capture backend built on Windows Graphics Capture (WGC).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use remote_assist_protocol::PixelFormat;
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};

use crate::{CaptureError, CapturedFrame, DisplayInfo, ScreenCapturer, quick_frame_hash};

struct LatestWgcFrame {
    width: u32,
    height: u32,
    data: Vec<u8>,
    seq: u64,
}

struct WgcHandler {
    latest: Arc<Mutex<Option<LatestWgcFrame>>>,
    scratch: Vec<u8>,
    seq: u64,
}

impl GraphicsCaptureApiHandler for WgcHandler {
    type Flags = Arc<Mutex<Option<LatestWgcFrame>>>;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self {
            latest: ctx.flags,
            scratch: Vec::new(),
            seq: 0,
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _capture_control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let width = frame.width();
        let height = frame.height();
        let fb = frame.buffer()?;
        let packed = fb.as_nopadding_buffer(&mut self.scratch);
        self.seq = self.seq.wrapping_add(1);
        if let Ok(mut slot) = self.latest.lock() {
            *slot = Some(LatestWgcFrame {
                width,
                height,
                data: packed.to_vec(),
                seq: self.seq,
            });
        }
        Ok(())
    }
}

/// Windows Graphics Capture (WGC) screen capturer.
pub struct WindowsScreenCapturer {
    displays: Vec<DisplayInfo>,
    selected_idx: usize,
    latest: Arc<Mutex<Option<LatestWgcFrame>>>,
    control: Option<CaptureControl<WgcHandler, Box<dyn std::error::Error + Send + Sync>>>,
    last_seq: u64,
    last_hash: Option<u64>,
    start: Instant,
}

impl WindowsScreenCapturer {
    pub fn new() -> Result<Self, CaptureError> {
        let monitors = Monitor::enumerate()
            .map_err(|e| CaptureError::Backend(format!("Monitor::enumerate failed: {e}")))?;
        if monitors.is_empty() {
            return Err(CaptureError::NoDisplays);
        }

        let primary = Monitor::primary()
            .map_err(|e| CaptureError::Backend(format!("Monitor::primary failed: {e}")))?;
        let mut displays = Vec::with_capacity(monitors.len());
        for (idx, m) in monitors.iter().enumerate() {
            let w = m.width().unwrap_or(1920);
            let h = m.height().unwrap_or(1080);
            displays.push(DisplayInfo {
                id: idx as u32,
                name: format!("Windows Monitor {idx} ({w}x{h})"),
                width: w,
                height: h,
                x: 0,
                y: 0,
                scale_factor: 1.0,
                is_primary: *m == primary,
            });
        }

        let latest = Arc::new(Mutex::new(None));
        let settings = Settings::new(
            primary,
            CursorCaptureSettings::WithCursor,
            DrawBorderSettings::WithoutBorder,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Default,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            Arc::clone(&latest),
        );

        let control = WgcHandler::start_free_threaded(settings)
            .map_err(|e| CaptureError::Backend(format!("WGC start failed: {e}")))?;

        Ok(Self {
            displays,
            selected_idx: monitors
                .iter()
                .position(|m| *m == primary)
                .ok_or(CaptureError::NoDisplays)?,
            latest,
            control: Some(control),
            last_seq: 0,
            last_hash: None,
            start: Instant::now(),
        })
    }
}

impl Drop for WindowsScreenCapturer {
    fn drop(&mut self) {
        if let Some(ctrl) = self.control.take() {
            let _ = ctrl.stop();
        }
    }
}

impl ScreenCapturer for WindowsScreenCapturer {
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
        if idx != self.selected_idx {
            return Err(CaptureError::Backend(
                "WGC monitor switching requires restarting capture".into(),
            ));
        }
        Ok(())
    }

    fn capture_frame(&mut self) -> Result<CapturedFrame, CaptureError> {
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            if let Ok(guard) = self.latest.lock() {
                if let Some(ref f) = *guard {
                    let hash = quick_frame_hash(&f.data);
                    let changed = f.seq != self.last_seq || self.last_hash != Some(hash);
                    self.last_seq = f.seq;
                    self.last_hash = Some(hash);
                    let timestamp_us =
                        u64::try_from(self.start.elapsed().as_micros()).unwrap_or(u64::MAX);
                    return Ok(CapturedFrame {
                        width: f.width,
                        height: f.height,
                        stride: (f.width as usize) * 4,
                        pixel_format: PixelFormat::Bgra,
                        timestamp_us,
                        changed,
                        data: f.data.clone(),
                    });
                }
            }
            if Instant::now() >= deadline {
                return Err(CaptureError::Backend(
                    "timed out waiting for first WGC frame".to_string(),
                ));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
