use crate::{
    ControlMessage, MAX_CONTROL_MESSAGE_BYTES, MAX_VIDEO_FRAME_BYTES, ProtocolError,
    VideoFrameHeader,
};

/// Encodes a [`ControlMessage`] as a `u32` big-endian length prefix + `postcard` bytes.
pub fn encode_control_message(msg: &ControlMessage) -> Result<Vec<u8>, ProtocolError> {
    let payload =
        postcard::to_allocvec(msg).map_err(|e| ProtocolError::Serialize(e.to_string()))?;
    if payload.len() > MAX_CONTROL_MESSAGE_BYTES {
        return Err(ProtocolError::MessageTooLarge {
            size: payload.len(),
            max: MAX_CONTROL_MESSAGE_BYTES,
        });
    }
    let len = payload.len() as u32;
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Decodes a [`ControlMessage`] from its raw `postcard` payload (without the 4-byte length prefix).
pub fn decode_control_message(payload: &[u8]) -> Result<ControlMessage, ProtocolError> {
    if payload.len() > MAX_CONTROL_MESSAGE_BYTES {
        return Err(ProtocolError::MessageTooLarge {
            size: payload.len(),
            max: MAX_CONTROL_MESSAGE_BYTES,
        });
    }
    postcard::from_bytes(payload).map_err(|e| ProtocolError::Deserialize(e.to_string()))
}

/// Encodes a [`VideoFrameHeader`] + compressed payload into a single self-framing byte buffer
/// sent over a dedicated unidirectional QUIC stream:
/// `[header_len: u32 BE][header postcard bytes][video payload bytes]`.
pub fn encode_video_frame(
    header: &VideoFrameHeader,
    payload: &[u8],
) -> Result<Vec<u8>, ProtocolError> {
    if payload.len() > MAX_VIDEO_FRAME_BYTES {
        return Err(ProtocolError::MessageTooLarge {
            size: payload.len(),
            max: MAX_VIDEO_FRAME_BYTES,
        });
    }
    let mut hdr = header.clone();
    hdr.payload_len = u32::try_from(payload.len()).map_err(|_| ProtocolError::MessageTooLarge {
        size: payload.len(),
        max: MAX_VIDEO_FRAME_BYTES,
    })?;

    let hdr_bytes =
        postcard::to_allocvec(&hdr).map_err(|e| ProtocolError::Serialize(e.to_string()))?;
    let hdr_len = u32::try_from(hdr_bytes.len()).map_err(|_| ProtocolError::MessageTooLarge {
        size: hdr_bytes.len(),
        max: MAX_CONTROL_MESSAGE_BYTES,
    })?;

    let mut out = Vec::with_capacity(4 + hdr_bytes.len() + payload.len());
    out.extend_from_slice(&hdr_len.to_be_bytes());
    out.extend_from_slice(&hdr_bytes);
    out.extend_from_slice(payload);
    Ok(out)
}

/// Decodes only the serialized [`VideoFrameHeader`] bytes (without the 4-byte length prefix).
pub fn decode_video_header(hdr_bytes: &[u8]) -> Result<VideoFrameHeader, ProtocolError> {
    if hdr_bytes.len() > MAX_CONTROL_MESSAGE_BYTES {
        return Err(ProtocolError::MessageTooLarge {
            size: hdr_bytes.len(),
            max: MAX_CONTROL_MESSAGE_BYTES,
        });
    }
    postcard::from_bytes(hdr_bytes).map_err(|e| ProtocolError::Deserialize(e.to_string()))
}

/// Decodes a framed video buffer produced by [`encode_video_frame`].
pub fn decode_video_frame(buf: &[u8]) -> Result<(VideoFrameHeader, Vec<u8>), ProtocolError> {
    if buf.len() < 4 {
        return Err(ProtocolError::Truncated {
            expected: 4,
            actual: buf.len(),
        });
    }
    let hdr_len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
    if hdr_len > MAX_CONTROL_MESSAGE_BYTES {
        return Err(ProtocolError::MessageTooLarge {
            size: hdr_len,
            max: MAX_CONTROL_MESSAGE_BYTES,
        });
    }
    let header_end = 4usize.saturating_add(hdr_len);
    if buf.len() < header_end {
        return Err(ProtocolError::Truncated {
            expected: header_end,
            actual: buf.len(),
        });
    }
    let header: VideoFrameHeader = postcard::from_bytes(&buf[4..header_end])
        .map_err(|e| ProtocolError::Deserialize(e.to_string()))?;
    let payload_len = header.payload_len as usize;
    if payload_len > MAX_VIDEO_FRAME_BYTES {
        return Err(ProtocolError::MessageTooLarge {
            size: payload_len,
            max: MAX_VIDEO_FRAME_BYTES,
        });
    }
    let total_expected = header_end.saturating_add(payload_len);
    if buf.len() < total_expected {
        return Err(ProtocolError::Truncated {
            expected: total_expected,
            actual: buf.len(),
        });
    }
    let payload = buf[header_end..total_expected].to_vec();
    Ok((header, payload))
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    use crate::{
        Capabilities, CodecKind, ColorSpace, ConnectionTicket, ControlMessage, HandshakeRequest,
        HostOs, InputEvent, KeyframeReason, MouseButton, PROTOCOL_VERSION, PhysicalKey,
        PixelFormat, ProtocolError, VideoFrameHeader, decode_control_message, decode_video_frame,
        encode_control_message, encode_video_frame, negotiate_session,
    };

    #[test]
    fn ticket_roundtrip_and_rejection() {
        let ticket = ConnectionTicket::new(
            [7u8; 32],
            vec!["http://127.0.0.1:3340".to_string()],
            vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 12345)],
            [42u8; 16],
        );
        let encoded = ticket.encode_string().expect("encode ticket");
        assert!(encoded.starts_with("ra3:"));
        let decoded = ConnectionTicket::decode_string(&encoded).expect("decode ticket");
        assert_eq!(ticket, decoded);

        let err = ConnectionTicket::decode_string("bad-prefix").unwrap_err();
        assert!(matches!(err, ProtocolError::InvalidTicket(_)));
    }

    #[test]
    fn handshake_negotiation_prefers_yuv444_and_falls_back_to_nv12() {
        let token = [9u8; 16];
        let mut host = Capabilities::software();
        host.profiles = crate::handshake::PROFILES.to_vec();
        host.max_fps = 60;

        let req = HandshakeRequest {
            protocol_version: PROTOCOL_VERSION,
            session_token: token,
            client_name: "macbook".to_string(),
            capabilities: Capabilities {
                profiles: crate::handshake::PROFILES[1..].to_vec(),
                max_width: 2560,
                max_height: 1440,
                max_fps: 60,
                color_space: ColorSpace::Bt709Limited,
                os: HostOs::MacOs,
            },
        };
        let negotiated = negotiate_session(&req, &host, &token, 3840, 2160).expect("negotiate");
        assert_eq!(negotiated.pixel_format, PixelFormat::Yuv444);
        assert_eq!(negotiated.width, 2560);
        assert_eq!(negotiated.height, 1440);

        // If host only supports NV12, falls back cleanly.
        assert_eq!(negotiated.codec, CodecKind::H264);
        host.color_space = ColorSpace::Bt709Full;
        assert!(negotiate_session(&req, &host, &token, 320, 180).is_err());
        host = Capabilities::software();
        let negotiated_nv12 =
            negotiate_session(&req, &host, &token, 1920, 1080).expect("negotiate nv12");
        assert_eq!(negotiated_nv12.pixel_format, PixelFormat::Nv12);
        assert_eq!(negotiated_nv12.width, 1920);
        assert_eq!(negotiated_nv12.height, 1080);

        // Wrong token fails.
        let wrong = negotiate_session(&req, &host, &[0u8; 16], 1920, 1080).unwrap_err();
        assert!(matches!(wrong, ProtocolError::IncompatibleCapabilities(_)));
    }

    #[test]
    fn control_message_roundtrip() {
        let msgs = [
            ControlMessage::Input(
                1,
                InputEvent::MouseMove {
                    x: 0.25,
                    y: 0.75,
                    display_id: 0,
                },
            ),
            ControlMessage::Input(
                1,
                InputEvent::MouseButton {
                    button: MouseButton::Left,
                    pressed: true,
                },
            ),
            ControlMessage::Input(
                1,
                InputEvent::Key {
                    code: PhysicalKey::ControlLeft,
                    pressed: true,
                },
            ),
            ControlMessage::Input(1, InputEvent::ReleaseAllModifiers),
            ControlMessage::RequestKeyframe {
                reason: KeyframeReason::PacketLoss,
            },
            ControlMessage::Ping {
                seq: 11,
                sent_us: 99_123,
            },
        ];

        for msg in msgs {
            let framed = encode_control_message(&msg).expect("encode control");
            let len = u32::from_be_bytes([framed[0], framed[1], framed[2], framed[3]]) as usize;
            assert_eq!(len, framed.len() - 4);
            let decoded = decode_control_message(&framed[4..]).expect("decode control");
            assert_eq!(msg, decoded);
        }
    }

    #[test]
    fn video_frame_framing_roundtrip() {
        let header = VideoFrameHeader {
            seq: 42,
            timestamp_us: 1_234_567,
            width: 1920,
            height: 1080,
            pixel_format: PixelFormat::Nv12,
            codec: CodecKind::H264,
            is_keyframe: true,
            payload_len: 0,
        };
        let payload = vec![0x00, 0x00, 0x00, 0x01, 0x67, 0xAA, 0xBB];
        let framed = encode_video_frame(&header, &payload).expect("encode video");
        let (dec_hdr, dec_payload) = decode_video_frame(&framed).expect("decode video");
        assert_eq!(dec_hdr.seq, 42);
        assert_eq!(dec_hdr.payload_len as usize, payload.len());
        assert_eq!(dec_payload, payload);

        // Truncated buffer returns error instead of panicking.
        let truncated = decode_video_frame(&framed[..framed.len() - 2]).unwrap_err();
        assert!(matches!(truncated, ProtocolError::Truncated { .. }));
    }
}
