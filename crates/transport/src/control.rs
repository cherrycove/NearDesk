use iroh::endpoint::{RecvStream, SendStream};
use remote_assist_protocol::{
    ControlMessage, MAX_CONTROL_MESSAGE_BYTES, ProtocolError, decode_control_message,
    encode_control_message,
};

use crate::TransportError;

/// Reliable, ordered sender for [`ControlMessage`] over a dedicated QUIC bidirectional stream.
pub struct ControlSender {
    send: SendStream,
}

impl ControlSender {
    #[must_use]
    pub fn new(send: SendStream) -> Self {
        let _ = send.set_priority(10);
        Self { send }
    }

    pub async fn send(&mut self, msg: &ControlMessage) -> Result<(), TransportError> {
        let framed = encode_control_message(msg)?;
        self.send
            .write_all(&framed)
            .await
            .map_err(|e| TransportError::StreamIo(format!("control write failed: {e}")))?;
        Ok(())
    }

    pub async fn finish_and_wait(&mut self) -> Result<(), TransportError> {
        self.finish()?;
        self.send
            .stopped()
            .await
            .map_err(|e| TransportError::StreamIo(e.to_string()))?;
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), TransportError> {
        self.send
            .finish()
            .map_err(|e| TransportError::StreamIo(format!("control finish failed: {e}")))
    }
}

/// Reliable, ordered receiver for [`ControlMessage`] over a dedicated QUIC bidirectional stream.
pub struct ControlReceiver {
    recv: RecvStream,
}

impl ControlReceiver {
    #[must_use]
    pub fn new(recv: RecvStream) -> Self {
        Self { recv }
    }

    pub async fn recv(&mut self) -> Result<ControlMessage, TransportError> {
        let mut len_buf = [0u8; 4];
        self.recv
            .read_exact(&mut len_buf)
            .await
            .map_err(|e| TransportError::StreamIo(format!("control read len failed: {e}")))?;
        let len = u32::from_be_bytes(len_buf) as usize;
        if len > MAX_CONTROL_MESSAGE_BYTES {
            return Err(ProtocolError::MessageTooLarge {
                size: len,
                max: MAX_CONTROL_MESSAGE_BYTES,
            }
            .into());
        }
        let mut payload = vec![0u8; len];
        self.recv
            .read_exact(&mut payload)
            .await
            .map_err(|e| TransportError::StreamIo(format!("control read body failed: {e}")))?;
        let msg = decode_control_message(&payload)?;
        Ok(msg)
    }
}
