//! M2 integration point for xdg-desktop-portal ScreenCast and PipeWire.
//! Keep the session and PipeWire remote alive for the capturer lifetime.
#[cfg(feature = "wayland-pipewire")]
pub fn portal_capturer() -> Result<Box<dyn crate::ScreenCapturer>, crate::CaptureError> {
    Err(crate::CaptureError::SessionUnavailable(
        "Wayland Portal + PipeWire capture is not implemented in M1. Use X11 or --synthetic."
            .into(),
    ))
}
