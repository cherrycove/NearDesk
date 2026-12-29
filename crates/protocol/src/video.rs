use serde::{Deserialize, Serialize};

/// Supported video codecs in priority/negotiation lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CodecKind {
    H264,
    Hevc,
}

impl std::fmt::Display for CodecKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::H264 => write!(f, "H.264"),
            Self::Hevc => write!(f, "HEVC"),
        }
    }
}

/// Supported pixel formats for capture, codec negotiation, and GPU rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PixelFormat {
    /// Full-resolution chroma 4:4:4 planar (Y, U, V) — sharpest text quality.
    Yuv444,
    /// Semi-planar 4:2:0 (Y plane + interleaved UV plane) — hardware friendly.
    Nv12,
    /// Planar 4:2:0 (Y, U, V).
    I420,
    /// Packed 32-bit BGRA (8 bits/channel).
    Bgra,
}

impl std::fmt::Display for PixelFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Yuv444 => write!(f, "YUV444"),
            Self::Nv12 => write!(f, "NV12"),
            Self::I420 => write!(f, "I420"),
            Self::Bgra => write!(f, "BGRA"),
        }
    }
}

/// Header prepended to every video frame transmitted on an independent QUIC uni-stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoFrameHeader {
    /// Monotonically increasing frame sequence number.
    pub seq: u64,
    /// Capture timestamp in microseconds since session start.
    pub timestamp_us: u64,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Encoded / decoded pixel format layout.
    pub pixel_format: PixelFormat,
    /// Video codec used for the payload.
    pub codec: CodecKind,
    /// True if this frame is an IDR / random-access keyframe.
    pub is_keyframe: bool,
    /// Payload byte length following the serialized header.
    pub payload_len: u32,
}
