use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use rand::RngCore;
use remote_assist_capture::create_capturer;
use remote_assist_codec::{
    EncoderConfig, OpenH264Decoder, OpenH264Encoder, VideoDecoder, VideoEncoder,
};
use remote_assist_input::{DisplayGeometry, EnigoInjector, SafeInputInjector};
use remote_assist_protocol::{
    Capabilities, CodecKind, ColorSpace, ConnectionTicket, ControlMessage, HandshakeRequest,
    HandshakeResponse, InputEvent, KeyframeReason, PROTOCOL_VERSION, PixelFormat, VideoFrameHeader,
    negotiate_session,
};
use remote_assist_transport::{
    ConnectionPathKind, RelaySelection, TransportConfig, TransportEndpoint,
};
use tokio::sync::{mpsc, watch};

use crate::latest_frame::LatestFrameSlot;

/// Live connection state displayed in the GUI top status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Idle,
    HostingWaiting,
    Connecting,
    Connected,
    Error(String),
}

impl std::fmt::Display for ConnectionState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Idle => write!(f, "Idle"),
            Self::HostingWaiting => write!(f, "Waiting for peer"),
            Self::Connecting => write!(f, "Connecting..."),
            Self::Connected => write!(f, "Connected"),
            Self::Error(msg) => write!(f, "Error: {msg}"),
        }
    }
}

/// Thread-safe snapshot of live session telemetry for the GUI HUD.
#[derive(Debug, Clone)]
pub struct SessionTelemetry {
    pub state: ConnectionState,
    pub path_kind: ConnectionPathKind,
    pub rtt_ms: Option<f32>,
    pub fps: f32,
    pub width: u32,
    pub height: u32,
    pub pixel_format: PixelFormat,
    pub ticket: Option<String>,
    pub dropped_stale_frames: u64,
}

impl Default for SessionTelemetry {
    fn default() -> Self {
        Self {
            state: ConnectionState::Idle,
            path_kind: ConnectionPathKind::Unknown,
            rtt_ms: None,
            fps: 0.0,
            width: 0,
            height: 0,
            pixel_format: PixelFormat::Nv12,
            ticket: None,
            dropped_stale_frames: 0,
        }
    }
}

/// Configuration for launching a Host (screen-sharing) session.
#[derive(Debug, Clone)]
pub struct HostOptions {
    pub relay: RelaySelection,
    pub force_synthetic: bool,
    pub synthetic_width: u32,
    pub synthetic_height: u32,
    pub target_fps: u16,
    pub bitrate_kbps: u32,
}

/// Configuration for launching a Client (controller) session.
#[derive(Debug, Clone)]
pub struct ClientOptions {
    pub ticket: String,
    pub relay: RelaySelection,
}

/// Handle to control a running Host or Client session from the GUI / CLI thread.
pub struct ActiveSession {
    pub telemetry: Arc<Mutex<SessionTelemetry>>,
    control_tx: Option<mpsc::UnboundedSender<ControlMessage>>,
    shutdown_tx: watch::Sender<bool>,
}

impl ActiveSession {
    /// Queues an [`InputEvent`] to be sent over the reliable control stream (Client mode).
    pub fn send_input(&self, event: InputEvent) {
        if let Some(tx) = &self.control_tx {
            let _ = tx.send(ControlMessage::Input(event));
        }
    }

    /// Requests an immediate IDR keyframe (PLI) from the host (Client mode).
    pub fn request_keyframe(&self, reason: KeyframeReason) {
        if let Some(tx) = &self.control_tx {
            let _ = tx.send(ControlMessage::RequestKeyframe { reason });
        }
    }

    /// Gracefully disconnects the active session and releases all remote modifiers.
    pub fn disconnect(&self) {
        let _ = self.shutdown_tx.send(true);
    }

    #[must_use]
    pub fn snapshot(&self) -> SessionTelemetry {
        self.telemetry.lock().clone()
    }
}

impl Drop for ActiveSession {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// Starts a Host (controlled / screen-sharing) session on the provided Tokio runtime.
pub fn start_host_session(
    rt: &tokio::runtime::Handle,
    opts: HostOptions,
    on_repaint: Arc<dyn Fn() + Send + Sync>,
) -> ActiveSession {
    let telemetry = Arc::new(Mutex::new(SessionTelemetry {
        state: ConnectionState::Connecting,
        ..Default::default()
    }));
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let tel_clone = Arc::clone(&telemetry);

    rt.spawn(async move {
        let mut session_token = [0u8; 16];
        rand::rng().fill_bytes(&mut session_token);

        let transport_cfg = TransportConfig {
            relay: opts.relay.clone(),
            max_inflight_video_streams: 2,
            video_frame_timeout: Duration::from_millis(150),
        };

        let endpoint = match TransportEndpoint::bind(transport_cfg).await {
            Ok(ep) => ep,
            Err(e) => {
                tel_clone.lock().state = ConnectionState::Error(format!("bind failed: {e}"));
                on_repaint();
                return;
            }
        };

        let ticket_str = match endpoint.create_ticket(session_token).encode_string() {
            Ok(s) => s,
            Err(e) => {
                tel_clone.lock().state = ConnectionState::Error(format!("ticket encode: {e}"));
                on_repaint();
                return;
            }
        };

        {
            let mut t = tel_clone.lock();
            t.ticket = Some(ticket_str);
            t.state = ConnectionState::HostingWaiting;
        }
        on_repaint();

        loop {
            let accept_res = tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                    continue;
                }
                res = endpoint.accept_session() => res,
            };

            let mut session = match accept_res {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!("accept failed: {e}");
                    continue;
                }
            };

            if let Err(e) = run_host_peer_loop(
                &mut session,
                session_token,
                &opts,
                Arc::clone(&tel_clone),
                &mut shutdown_rx,
                Arc::clone(&on_repaint),
            )
            .await
            {
                tracing::warn!("host peer session ended: {e}");
                if e.is::<remote_assist_capture::CaptureError>()
                    || e.is::<remote_assist_codec::CodecError>()
                    || e.is::<remote_assist_input::InputError>()
                {
                    let mut t = tel_clone.lock();
                    t.ticket = None;
                    t.state = ConnectionState::Error(e.to_string());
                    drop(t);
                    on_repaint();
                    break;
                }
            }

            session.close(b"session ended");
            if *shutdown_rx.borrow() {
                break;
            }
            {
                let mut t = tel_clone.lock();
                t.state = ConnectionState::HostingWaiting;
                t.fps = 0.0;
                t.rtt_ms = None;
            }
            on_repaint();
        }

        endpoint.close().await;
    });

    ActiveSession {
        telemetry,
        control_tx: None,
        shutdown_tx,
    }
}

async fn run_host_peer_loop(
    session: &mut remote_assist_transport::TransportSession,
    expected_token: [u8; 16],
    opts: &HostOptions,
    telemetry: Arc<Mutex<SessionTelemetry>>,
    shutdown_rx: &mut watch::Receiver<bool>,
    on_repaint: Arc<dyn Fn() + Send + Sync>,
) -> anyhow::Result<()> {
    let (mut ctrl_tx, mut ctrl_rx) = session
        .take_control()
        .ok_or_else(|| anyhow::anyhow!("control stream unavailable"))?;

    // 1. Handshake
    let first_msg = tokio::select! {
        _=shutdown_rx.changed()=>return Ok(()),
        result=tokio::time::timeout(Duration::from_secs(10), ctrl_rx.recv())=>result??,
    };
    let ControlMessage::HandshakeReq(req) = first_msg else {
        anyhow::bail!("expected HandshakeReq as first control message");
    };

    anyhow::ensure!(
        req.session_token == expected_token && req.protocol_version == PROTOCOL_VERSION,
        "invalid ticket or protocol version"
    );
    let mut capturer = create_capturer(
        opts.force_synthetic,
        opts.synthetic_width,
        opts.synthetic_height,
    )?;
    let display = capturer.selected_display().clone();
    let mut host_caps = Capabilities::default_m1();
    host_caps.pixel_formats = vec![PixelFormat::Nv12];
    host_caps.max_fps = opts.target_fps;

    let negotiated = match negotiate_session(
        &req,
        &host_caps,
        &expected_token,
        display.width,
        display.height,
    ) {
        Ok(neg) => {
            ctrl_tx
                .send(&ControlMessage::HandshakeResp(HandshakeResponse {
                    protocol_version: PROTOCOL_VERSION,
                    accepted: true,
                    reject_reason: None,
                    negotiated: Some(neg.clone()),
                    host_capabilities: host_caps,
                }))
                .await?;
            neg
        }
        Err(e) => {
            let _ = ctrl_tx
                .send(&ControlMessage::HandshakeResp(HandshakeResponse {
                    protocol_version: PROTOCOL_VERSION,
                    accepted: false,
                    reject_reason: Some(e.to_string()),
                    negotiated: None,
                    host_capabilities: host_caps,
                }))
                .await;
            return Err(e.into());
        }
    };

    {
        let mut t = telemetry.lock();
        t.state = ConnectionState::Connected;
        t.width = negotiated.width;
        t.height = negotiated.height;
        t.pixel_format = negotiated.pixel_format;
    }
    on_repaint();

    // Synthetic sources never inject or retain remote input.
    let geom = DisplayGeometry::new(display.x, display.y, display.width, display.height);
    let swap_cmd_ctrl = (negotiated.client_os == remote_assist_protocol::HostOs::MacOs)
        != cfg!(target_os = "macos");
    let mut injector = if opts.force_synthetic {
        None
    } else {
        Some(SafeInputInjector::new(
            EnigoInjector::new()?,
            geom,
            swap_cmd_ctrl,
        ))
    };

    // 3. Spawn control message receiver loop (input + ping-pong + PLI)
    let pli_flag = Arc::new(AtomicBool::new(true));
    let peer_disconnected = Arc::new(AtomicBool::new(false));

    let pli_clone = Arc::clone(&pli_flag);
    let disc_clone = Arc::clone(&peer_disconnected);
    let mut ctrl_task = tokio::task::JoinSet::new();
    ctrl_task.spawn(async move {
        while let Ok(msg) = ctrl_rx.recv().await {
            match msg {
                ControlMessage::Input(ev) => {
                    if let Some(inj) = injector.as_mut()
                        && let Err(e) = inj.handle_event(&ev)
                    {
                        tracing::debug!("input inject error: {e}");
                    }
                }
                ControlMessage::RequestKeyframe { .. } => {
                    pli_clone.store(true, Ordering::Release);
                }
                ControlMessage::Ping { seq, sent_us } => {
                    if ctrl_tx
                        .send(&ControlMessage::Pong { seq, sent_us })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                ControlMessage::Disconnect { reason } => {
                    tracing::info!("peer requested disconnect: {reason}");
                    break;
                }
                _ => {}
            }
        }
        // Always release modifiers when control channel ends!
        drop(injector);
        disc_clone.store(true, Ordering::Release);
    });

    // 4. Capture -> Encode -> QUIC uni-stream loop
    let mut enc_cfg = EncoderConfig::low_latency_default(negotiated.width, negotiated.height);
    enc_cfg.target_fps = negotiated.target_fps;
    enc_cfg.bitrate_bps = opts.bitrate_kbps.saturating_mul(1000).max(500_000);
    let mut encoder = OpenH264Encoder::new(enc_cfg)?;
    let mut video_tx = session.video_sender();
    let stats_handle = session.stats_handle();

    let frame_interval = Duration::from_secs_f64(1.0 / f64::from(negotiated.target_fps.max(1)));
    let mut fps_window_start = Instant::now();
    let mut fps_frames = 0u32;

    loop {
        if *shutdown_rx.borrow() || peer_disconnected.load(Ordering::Acquire) {
            break;
        }

        let tick_start = Instant::now();
        let force = pli_flag.swap(false, Ordering::AcqRel);
        let (cap, codec, encoded) = tokio::task::spawn_blocking(move || {
            let frame = fit_frame(
                capturer.capture_frame()?,
                negotiated.width,
                negotiated.height,
            )?;
            if force {
                encoder.request_keyframe();
            }
            let encoded = encoder.encode(&frame)?;
            Ok::<_, anyhow::Error>((capturer, encoder, encoded))
        })
        .await??;
        capturer = cap;
        encoder = codec;
        if let Some(encoded) = encoded {
            let header = VideoFrameHeader {
                seq: encoded.seq,
                timestamp_us: encoded.timestamp_us,
                width: encoded.width,
                height: encoded.height,
                pixel_format: encoded.pixel_format,
                codec: CodecKind::H264,
                is_keyframe: encoded.is_keyframe,
                payload_len: encoded.data.len() as u32,
            };
            video_tx.send_frame(&header, &encoded.data).await?;

            fps_frames += 1;
        }
        let elapsed = fps_window_start.elapsed();
        if elapsed >= Duration::from_millis(500) {
            let fps = fps_frames as f32 / elapsed.as_secs_f32();
            let cstats = stats_handle.stats();
            let vstats = video_tx.stats();
            {
                let mut t = telemetry.lock();
                t.fps = fps;
                t.path_kind = cstats.path_kind;
                t.rtt_ms = cstats.rtt_ms;
                t.dropped_stale_frames = vstats.frames_dropped_stale;
            }
            on_repaint();
            fps_frames = 0;
            fps_window_start = Instant::now();
        }

        let spent = tick_start.elapsed();
        if spent < frame_interval {
            tokio::select! {
                _ = shutdown_rx.changed() => break,
                _ = tokio::time::sleep(frame_interval - spent) => {}
            }
        }
    }

    ctrl_task.shutdown().await;
    Ok(())
}

/// Starts a Client (controller / viewer) session on the provided Tokio runtime.
pub fn start_client_session(
    rt: &tokio::runtime::Handle,
    opts: ClientOptions,
    latest_frame: LatestFrameSlot,
    on_repaint: Arc<dyn Fn() + Send + Sync>,
) -> ActiveSession {
    let telemetry = Arc::new(Mutex::new(SessionTelemetry {
        state: ConnectionState::Connecting,
        ..Default::default()
    }));
    let (control_tx, mut control_rx) = mpsc::unbounded_channel::<ControlMessage>();
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

    let recovery_tx = control_tx.clone();
    let tel_clone = Arc::clone(&telemetry);
    rt.spawn(async move {
        let ticket = match ConnectionTicket::decode_string(&opts.ticket) {
            Ok(t) => t,
            Err(e) => {
                tel_clone.lock().state = ConnectionState::Error(format!("invalid ticket: {e}"));
                on_repaint();
                return;
            }
        };

        // If the user didn't pass an explicit custom relay, adopt any relay embedded in the ticket.
        let relay = match opts.relay {
            RelaySelection::DefaultPublic if !ticket.relay_urls.is_empty() => {
                RelaySelection::Custom(ticket.relay_urls.clone())
            }
            other => other,
        };

        let transport_cfg = TransportConfig {
            relay,
            max_inflight_video_streams: 2,
            video_frame_timeout: Duration::from_millis(150),
        };

        let endpoint = match TransportEndpoint::bind(transport_cfg).await {
            Ok(ep) => ep,
            Err(e) => {
                tel_clone.lock().state = ConnectionState::Error(format!("bind failed: {e}"));
                on_repaint();
                return;
            }
        };

        let connected=tokio::select!{
            _=shutdown_rx.changed()=>{endpoint.close().await;return;}
            result=endpoint.connect_ticket(&ticket)=>result,
        };
        let mut session = match connected {
            Ok(s) => s,
            Err(e) => {
                tel_clone.lock().state = ConnectionState::Error(format!("connect failed: {e}"));
                on_repaint();
                endpoint.close().await;
                return;
            }
        };

        let Some((mut ctrl_send, mut ctrl_recv)) = session.take_control() else {
            tel_clone.lock().state = ConnectionState::Error("missing control stream".into());
            on_repaint();
            endpoint.close().await;
            return;
        };

        // Perform handshake
        let req = HandshakeRequest {
            protocol_version: PROTOCOL_VERSION,
            session_token: ticket.session_token,
            client_name: "remote-assist-client".to_string(),
            capabilities: Capabilities::default_m1(),
        };
        if let Err(e) = ctrl_send.send(&ControlMessage::HandshakeReq(req)).await {
            tel_clone.lock().state = ConnectionState::Error(format!("handshake send: {e}"));
            on_repaint();
            endpoint.close().await;
            return;
        }

        let response=tokio::select!{
            _=shutdown_rx.changed()=>{endpoint.close().await;return;}
            result=tokio::time::timeout(Duration::from_secs(10), ctrl_recv.recv())=>result,
        };
        let resp = match response {
            Ok(Ok(ControlMessage::HandshakeResp(r))) if r.accepted && r.protocol_version==PROTOCOL_VERSION && r.negotiated.as_ref().is_some_and(|n|n.codec==CodecKind::H264 && n.pixel_format==PixelFormat::Nv12) => r,
            Ok(Ok(ControlMessage::HandshakeResp(r))) => {
                let reason = r.reject_reason.unwrap_or_else(|| "rejected".into());
                tel_clone.lock().state = ConnectionState::Error(format!("handshake rejected: {reason}"));
                on_repaint();
                endpoint.close().await;
                return;
            }
            other => {
                tel_clone.lock().state =
                    ConnectionState::Error(format!("handshake failed: {other:?}"));
                on_repaint();
                endpoint.close().await;
                return;
            }
        };

        let color_space = resp
            .negotiated
            .as_ref()
            .map_or(ColorSpace::Bt709Limited, |n| n.color_space);

        {
            let mut t = tel_clone.lock();
            t.state = ConnectionState::Connected;
            if let Some(neg) = &resp.negotiated {
                t.width = neg.width;
                t.height = neg.height;
                t.pixel_format = neg.pixel_format;
            }
        }
        on_repaint();

        let _ = ctrl_send
            .send(&ControlMessage::RequestKeyframe {
                reason: KeyframeReason::Initial,
            })
            .await;

        let stats_handle = session.stats_handle();
        let mut video_rx = session.video_receiver();
        let origin = Instant::now();

        // Spawn outgoing control + periodic RTT ping writer
        let mut ping_interval = tokio::time::interval(Duration::from_secs(1));
        let mut ping_seq = 1u64;
        let mut shut_ctrl = shutdown_rx.clone();
        let send_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shut_ctrl.changed() => {
                        let _ = ctrl_send.send(&ControlMessage::Input(InputEvent::ReleaseAllModifiers)).await;
                        let _ = ctrl_send.finish_and_wait().await;
                        break;
                    }
                    maybe_msg = control_rx.recv() => {
                        let Some(msg) = maybe_msg else { break; };
                        if ctrl_send.send(&msg).await.is_err() {
                            break;
                        }
                    }
                    _ = ping_interval.tick() => {
                        let sent_us = u64::try_from(origin.elapsed().as_micros()).unwrap_or(0);
                        let msg = ControlMessage::Ping { seq: ping_seq, sent_us };
                        ping_seq = ping_seq.wrapping_add(1);
                        if ctrl_send.send(&msg).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });

        // Spawn incoming control reader (Pong RTT measurement)
        let tel_pong = Arc::clone(&tel_clone);
        let recv_ctrl_task = tokio::spawn(async move {
            while let Ok(msg) = ctrl_recv.recv().await {
                match msg {
                    ControlMessage::Pong { sent_us, .. } => {
                        let now_us = u64::try_from(origin.elapsed().as_micros()).unwrap_or(0);
                        let rtt_ms = now_us.saturating_sub(sent_us) as f32 / 1000.0;
                        tel_pong.lock().rtt_ms = Some(rtt_ms);
                    }
                    ControlMessage::Disconnect { .. } => break,
                    _ => {}
                }
            }
        });

        // Video decode loop -> LatestFrameSlot (bounded len = 1, overwrite on new frame)
        let mut decoder = match OpenH264Decoder::new(color_space) {
            Ok(d) => d,
            Err(e) => {
                tel_clone.lock().state = ConnectionState::Error(format!("decoder init: {e}"));
                on_repaint();
                send_task.abort();
                recv_ctrl_task.abort();
                session.close(b"decoder init failed");
                endpoint.close().await;
                return;
            }
        };

        let mut fps_start = Instant::now();
        let mut fps_count = 0u32;
        let mut expected=None;
        let mut last_pli=Instant::now();

        loop {
            let pkt = tokio::select! {
                _ = shutdown_rx.changed() => break,
                maybe_pkt = video_rx.recv() => {
                    match maybe_pkt {
                        Some(p) => p,
                        None => break,
                    }
                }
            };

            if !pkt.header.is_keyframe && expected!=Some(pkt.header.seq) {
                if expected.is_some() || last_pli.elapsed()>Duration::from_millis(500){
                    let _=recovery_tx.send(ControlMessage::RequestKeyframe{reason:KeyframeReason::PacketLoss});
                    last_pli=Instant::now();
                }
                expected=None;
                continue;
            }
            expected=Some(pkt.header.seq.wrapping_add(1));
            let encoded = remote_assist_codec::EncodedFrame {
                seq: pkt.header.seq,
                timestamp_us: pkt.header.timestamp_us,
                width: pkt.header.width,
                height: pkt.header.height,
                codec: pkt.header.codec,
                pixel_format: pkt.header.pixel_format,
                is_keyframe: pkt.header.is_keyframe,
                data: pkt.payload,
            };

            match decoder.decode(&encoded) {
                Ok(Some(decoded)) => {
                    let w = decoded.width;
                    let h = decoded.height;
                    let fmt = decoded.pixel_format;
                    latest_frame.publish(decoded);
                    fps_count += 1;

                    let elapsed = fps_start.elapsed();
                    if elapsed >= Duration::from_millis(500) {
                        let fps = fps_count as f32 / elapsed.as_secs_f32();
                        let cstats = stats_handle.stats();
                        let mut t = tel_clone.lock();
                        t.fps = fps;
                        t.width = w;
                        t.height = h;
                        t.pixel_format = fmt;
                        t.path_kind = cstats.path_kind;
                        if t.rtt_ms.is_none() {
                            t.rtt_ms = cstats.rtt_ms;
                        }
                        fps_count = 0;
                        fps_start = Instant::now();
                    }
                    on_repaint();
                }
                Ok(None) => {}
                Err(e) => {
                    tracing::debug!("decode error (requesting keyframe): {e}");
                    expected=None;
                    let _=recovery_tx.send(ControlMessage::RequestKeyframe{reason:KeyframeReason::DecoderRecovery});
                    last_pli=Instant::now();
                }
            }
        }

        if *shutdown_rx.borrow() {
            let _=tokio::time::timeout(Duration::from_millis(250),send_task).await;
        } else {send_task.abort();}
        recv_ctrl_task.abort();
        session.close(b"client closed");
        endpoint.close().await;
        tel_clone.lock().state = ConnectionState::Idle;
        on_repaint();
    });

    ActiveSession {
        telemetry,
        control_tx: Some(control_tx),
        shutdown_tx,
    }
}

// M1 native capture sources deliver BGRA. Respect the negotiated display size
// and the platform stride even when the encoder cannot consume either directly.
fn fit_frame(
    mut f: remote_assist_capture::CapturedFrame,
    w: u32,
    h: u32,
) -> anyhow::Result<remote_assist_capture::CapturedFrame> {
    let stride = w as usize * 4;
    if (f.width, f.height, f.stride) == (w, h, stride) {
        return Ok(f);
    }
    anyhow::ensure!(
        f.pixel_format == PixelFormat::Bgra
            && f.width > 0
            && f.height > 0
            && f.stride >= f.width as usize * 4
            && f.data.len() >= f.stride.saturating_mul(f.height as usize),
        "invalid capture buffer"
    );
    let mut scaled = vec![0; stride * h as usize];
    for (row, out) in scaled.chunks_exact_mut(stride).enumerate() {
        let start = row * f.height as usize / h as usize * f.stride;
        for (col, px) in out.chunks_exact_mut(4).enumerate() {
            let off = start + col * f.width as usize / w as usize * 4;
            px.copy_from_slice(&f.data[off..off + 4]);
        }
    }
    f.width = w;
    f.height = h;
    f.stride = stride;
    f.data = scaled;
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 3)]
    async fn host_client_handshake_video_ping_and_disconnect() -> anyhow::Result<()> {
        let rt = tokio::runtime::Handle::current();
        let host = start_host_session(
            &rt,
            HostOptions {
                relay: RelaySelection::Disabled,
                force_synthetic: true,
                synthetic_width: 320,
                synthetic_height: 180,
                target_fps: 15,
                bitrate_kbps: 2000,
            },
            Arc::new(|| {}),
        );
        tokio::time::timeout(Duration::from_secs(15), async {
            let ticket = loop {
                if let Some(t) = host.snapshot().ticket {
                    break t;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            };
            let slot = LatestFrameSlot::new();
            let client = start_client_session(
                &rt,
                ClientOptions {
                    ticket,
                    relay: RelaySelection::Disabled,
                },
                slot.clone(),
                Arc::new(|| {}),
            );
            while slot.generation() < 2 || client.snapshot().rtt_ms.is_none() {
                if let ConnectionState::Error(err) = client.snapshot().state {
                    anyhow::bail!("{err}")
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let (_, frame) = slot.take_latest().expect("decoded frame");
            assert_eq!((frame.width, frame.height), (320, 180));
            assert_eq!(host.snapshot().state, ConnectionState::Connected);
            client.send_input(InputEvent::Key {
                code: remote_assist_protocol::PhysicalKey::ControlLeft,
                pressed: true,
            });
            client.request_keyframe(KeyframeReason::Manual);
            client.disconnect();
            while host.snapshot().state != ConnectionState::HostingWaiting {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Ok::<(), anyhow::Error>(())
        })
        .await??;
        Ok(())
    }
}
