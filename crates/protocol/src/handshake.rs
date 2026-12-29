use serde::{Deserialize, Serialize};

use crate::{CodecKind, PROTOCOL_VERSION, PixelFormat, ProtocolError};

/// Operating system reported during handshake for shortcut mapping and diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostOs {
    Linux,
    MacOs,
    Windows,
    Other,
}

impl HostOs {
    /// Returns the compile-time OS of the current binary.
    #[must_use]
    pub const fn current() -> Self {
        #[cfg(target_os = "linux")]
        {
            Self::Linux
        }
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            Self::Other
        }
    }
}

/// Color matrix / range metadata for YUV->RGB conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorSpace {
    Bt709Limited,
    Bt709Full,
}

/// Endpoint media capabilities exchanged during session handshake.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    /// Supported codecs ordered by preference (highest priority first).
    pub codecs: Vec<CodecKind>,
    /// Supported pixel formats ordered by preference (e.g. `[Yuv444, Nv12]`).
    pub pixel_formats: Vec<PixelFormat>,
    /// Maximum supported frame width.
    pub max_width: u32,
    /// Maximum supported frame height.
    pub max_height: u32,
    /// Maximum desired frame rate.
    pub max_fps: u16,
    /// Preferred color space.
    pub color_space: ColorSpace,
    /// Operating system of this peer.
    pub os: HostOs,
}

impl Capabilities {
    /// Default M1 capabilities (H.264 with NV12 + YUV444 GPU shader support).
    #[must_use]
    pub fn default_m1() -> Self {
        Self {
            codecs: vec![CodecKind::H264],
            pixel_formats: vec![PixelFormat::Yuv444, PixelFormat::Nv12],
            max_width: 3840,
            max_height: 2160,
            max_fps: 60,
            color_space: ColorSpace::Bt709Limited,
            os: HostOs::current(),
        }
    }
}

/// Initial handshake sent by the controller (client) on the control bidirectional stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandshakeRequest {
    pub protocol_version: u16,
    pub session_token: [u8; 16],
    pub client_name: String,
    pub capabilities: Capabilities,
}

/// Negotiated session parameters agreed upon by host and client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NegotiatedSession {
    pub codec: CodecKind,
    pub pixel_format: PixelFormat,
    pub color_space: ColorSpace,
    pub width: u32,
    pub height: u32,
    pub target_fps: u16,
    pub host_os: HostOs,
    pub client_os: HostOs,
}

/// Host's response to [`HandshakeRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandshakeResponse {
    pub protocol_version: u16,
    pub accepted: bool,
    pub reject_reason: Option<String>,
    pub negotiated: Option<NegotiatedSession>,
    pub host_capabilities: Capabilities,
}

/// Negotiates common codec, pixel format, resolution, and frame rate between
/// client and host capabilities.
pub fn negotiate_session(
    req: &HandshakeRequest,
    host_caps: &Capabilities,
    expected_token: &[u8; 16],
    host_display_width: u32,
    host_display_height: u32,
) -> Result<NegotiatedSession, ProtocolError> {
    if req.protocol_version != PROTOCOL_VERSION {
        return Err(ProtocolError::VersionMismatch {
            remote: req.protocol_version,
            local: PROTOCOL_VERSION,
        });
    }

    if &req.session_token != expected_token {
        return Err(ProtocolError::IncompatibleCapabilities(
            "invalid session token".to_string(),
        ));
    }

    let codec = host_caps
        .codecs
        .iter()
        .find(|c| req.capabilities.codecs.contains(c))
        .copied()
        .ok_or_else(|| {
            ProtocolError::IncompatibleCapabilities(format!(
                "no common codec (host={:?}, client={:?})",
                host_caps.codecs, req.capabilities.codecs
            ))
        })?;

    // Prioritize highest sharpness pixel format supported by both sides.
    let priority = [
        PixelFormat::Yuv444,
        PixelFormat::Nv12,
        PixelFormat::I420,
        PixelFormat::Bgra,
    ];
    let pixel_format = priority
        .iter()
        .find(|fmt| {
            host_caps.pixel_formats.contains(fmt) && req.capabilities.pixel_formats.contains(fmt)
        })
        .copied()
        .ok_or_else(|| {
            ProtocolError::IncompatibleCapabilities(format!(
                "no common pixel format (host={:?}, client={:?})",
                host_caps.pixel_formats, req.capabilities.pixel_formats
            ))
        })?;

    let scale = (f64::from(host_caps.max_width.min(req.capabilities.max_width))
        / f64::from(host_display_width))
    .min(
        f64::from(host_caps.max_height.min(req.capabilities.max_height))
            / f64::from(host_display_height),
    )
    .min(1.);
    let width = (f64::from(host_display_width) * scale).round() as u32 & !1;
    let height = (f64::from(host_display_height) * scale).round() as u32 & !1;
    if width < 16 || height < 16 || host_caps.max_fps.min(req.capabilities.max_fps) == 0 {
        return Err(ProtocolError::IncompatibleCapabilities(
            "invalid size or frame rate".into(),
        ));
    }
    let target_fps = host_caps
        .max_fps
        .min(req.capabilities.max_fps)
        .clamp(1, 120);

    Ok(NegotiatedSession {
        codec,
        pixel_format,
        color_space: host_caps.color_space,
        width,
        height,
        target_fps,
        host_os: host_caps.os,
        client_os: req.capabilities.os,
    })
}
