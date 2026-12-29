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
    pub avc_intra: bool,
    /// Exact pairs, never an implicit cross-product.
    pub profiles: Vec<(CodecKind, PixelFormat)>,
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
    /// Built-in OpenH264 profile.
    #[must_use]
    pub fn software() -> Self {
        Self {
            avc_intra: false,
            profiles: vec![(CodecKind::H264, PixelFormat::Nv12)],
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
    pub intra: bool,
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

    if req.capabilities.color_space != host_caps.color_space {
        return Err(ProtocolError::IncompatibleCapabilities(
            "incompatible color space".into(),
        ));
    }
    let (codec, pixel_format) = PROFILES
        .into_iter()
        .find(|p| host_caps.profiles.contains(p) && req.capabilities.profiles.contains(p))
        .ok_or_else(|| ProtocolError::IncompatibleCapabilities("no shared video profile".into()))?;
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
    let target_fps = host_caps.max_fps.min(req.capabilities.max_fps).clamp(1, 60);

    Ok(NegotiatedSession {
        intra: (codec, pixel_format) != (CodecKind::H264, PixelFormat::Nv12)
            || (host_caps.avc_intra && req.capabilities.avc_intra),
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

pub const PROFILES: [(CodecKind, PixelFormat); 4] = [
    (CodecKind::Hevc, PixelFormat::Yuv444),
    (CodecKind::H264, PixelFormat::Yuv444),
    (CodecKind::Hevc, PixelFormat::Nv12),
    (CodecKind::H264, PixelFormat::Nv12),
];

#[test]
fn exact_pairs_in_quality_order() {
    let host = Capabilities {
        profiles: PROFILES.to_vec(),
        avc_intra: true,
        ..Capabilities::software()
    };
    let mut req = HandshakeRequest {
        protocol_version: PROTOCOL_VERSION,
        session_token: [9; 16],
        client_name: "viewer".into(),
        capabilities: host.clone(),
    };
    for profile in PROFILES {
        let n = negotiate_session(&req, &host, &[9; 16], 1280, 720).unwrap();
        assert_eq!((n.codec, n.pixel_format), profile);
        assert!(n.intra);
        req.capabilities.profiles.remove(0);
    }
    assert!(negotiate_session(&req, &host, &[9; 16], 1280, 720).is_err());
    req.capabilities = Capabilities::software();
    assert!(
        !negotiate_session(&req, &host, &[9; 16], 1280, 720)
            .unwrap()
            .intra
    );
}
