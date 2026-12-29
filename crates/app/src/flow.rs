//! Sampling continues at the negotiated clock even when video goes silent.
use remote_assist_transport::ConnectionStats;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Activity {
    until: Option<Instant>,
}
impl Activity {
    pub fn transmit(&mut self, now: Instant, changed: bool, input: bool) -> bool {
        if changed || input {
            self.until = Some(now + Duration::from_millis(100));
        }
        self.until.is_some_and(|end| now < end)
    }
}

/// Sample once per half second. EWMA congestion and hysteresis bound the cost
/// of software encoders which must restart on a bitrate change.
pub struct Abr {
    ceiling: u32,
    current: u32,
    last: (u64, u64, u64),
    rtt: Option<f32>,
    pressure: f32,
    elapsed: u8,
}
impl Abr {
    pub fn new(ceiling: u32) -> Self {
        Self {
            ceiling,
            current: ceiling,
            last: (0, 0, 0),
            rtt: None,
            pressure: 0.,
            elapsed: 0,
        }
    }
    pub fn sample(&mut self, s: &ConnectionStats, stale: u64) -> Option<u32> {
        let sent = s.sent.saturating_sub(self.last.0);
        let lost = s.lost.saturating_sub(self.last.1);
        let dropped = stale.saturating_sub(self.last.2);
        self.last = (s.sent, s.lost, stale);
        let jitter = match (self.rtt, s.rtt_ms) {
            (Some(old), Some(rtt)) => {
                self.rtt = Some(old * 0.8 + rtt * 0.2);
                (rtt - old).abs() / (old * 0.25 + 10.)
            }
            _ => {
                self.rtt = s.rtt_ms;
                0.
            }
        };
        let loss = lost as f32 / sent.max(1) as f32;
        let score = (loss * 33.).max(jitter).max(dropped as f32).min(1.);
        self.pressure = 0.7 * self.pressure + 0.3 * score;
        self.elapsed = self.elapsed.saturating_add(1);
        if self.elapsed < 6 {
            return None;
        }
        let next = if self.pressure > 0.45 {
            (self.current * 3 / 4).max(250_000)
        } else if self.pressure < 0.08 && self.elapsed >= 10 && sent > 10 {
            (self.current * 9 / 8).min(self.ceiling)
        } else {
            return None;
        };
        if next == self.current {
            return None;
        }
        self.current = next;
        self.elapsed = 0;
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use remote_assist_capture::{ScreenCapturer, SyntheticCapturer};
    use remote_assist_codec::{EncoderConfig, OpenH264Encoder, VideoEncoder};
    #[test]
    fn static_payload_and_instant_wakeup() {
        let mut cap = SyntheticCapturer::new(1280, 720).with_static_mode(true);
        let mut encoder =
            OpenH264Encoder::new(EncoderConfig::low_latency_default(1280, 720)).unwrap();
        let mut gate = Activity::default();
        let start = Instant::now();
        let (mut bytes, mut count) = (0, 0);
        for i in 0..660 {
            let mut f = cap.capture_frame().unwrap();
            f.timestamp_us = i * 1_000_000 / 60;
            if gate.transmit(
                start + Duration::from_micros(f.timestamp_us),
                f.changed,
                false,
            ) && let Some(packet) = encoder.encode(&f).unwrap()
                && i >= 60
            {
                bytes += packet.data.len();
                count += 1;
            }
        }
        assert!(bytes * 8 / 10 < 100_000 && count <= 20);
        assert!(gate.transmit(start + Duration::from_secs(12), false, true));
        assert!(gate.transmit(start + Duration::from_secs(13), true, false));
    }
    #[test]
    fn sustained_congestion_then_recovery() {
        let mut abr = Abr::new(4_000_000);
        let mut s = ConnectionStats {
            bytes: 0,
            sent: 0,
            lost: 0,
            path_kind: remote_assist_transport::ConnectionPathKind::Direct,
            rtt_ms: Some(20.),
        };
        let mut changes = vec![];
        for i in 1..=30 {
            s.sent += 100;
            if i <= 6 {
                s.lost += 5;
            }
            if let Some(rate) = abr.sample(&s, i.min(6)) {
                changes.push((i, rate))
            }
        }
        assert_eq!(changes[0], (6, 3_000_000));
        assert!(changes[1].0 >= 16 && changes[1].1 > changes[0].1);
    }
}

/// A gap invalidates the reference chain until a new random-access unit.
#[derive(Default)]
pub struct FrameOrder {
    next: Option<u64>,
    last_request: Option<Instant>,
}
impl FrameOrder {
    pub fn accept(&mut self, seq: u64, key: bool) -> bool {
        if key || self.next == Some(seq) {
            self.next = Some(seq.wrapping_add(1));
            true
        } else {
            self.next = None;
            false
        }
    }
    pub fn request(&mut self, now: Instant) -> bool {
        self.next = None;
        if self
            .last_request
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(500))
        {
            return false;
        }
        self.last_request = Some(now);
        true
    }
}

#[test]
fn delayed_fin_ack_at_sixty_hz() {
    use remote_assist_transport::{
        ConnectionPathKind,
        video::{AckWindow, admission},
    };
    for rtt in [50u64, 100] {
        let mut window = AckWindow::default();
        let mut abr = Abr::new(4_000_000);
        let period = Duration::from_secs_f64(1. / 60.);
        let mut pending = std::collections::VecDeque::<(Duration, bool)>::new();
        let mut stale = 0;
        let mut pli = 0;
        let mut order = FrameOrder::default();
        let origin = Instant::now();
        for i in 0..1200u32 {
            let now = period * i;
            let sample = (i >= 10).then_some(rtt as f32);
            window.update(sample, period);
            while pending.front().is_some_and(|(at, _)| *at <= now) {
                pending.pop_front();
            }
            let key = i % 120 == 0;
            let ack = Duration::from_millis(rtt + 25);
            if ack > window.timeout
                || admission(window.limit, pending.iter().map(|p| p.1), key).is_some()
            {
                stale += 1;
            } else {
                pending.push_back((now + ack, key));
                if !order.accept(i.into(), key) && order.request(origin + now) {
                    pli += 1;
                }
            }
            if i % 30 == 29 {
                let stats = ConnectionStats {
                    sent: u64::from(i) * 10,
                    lost: 0,
                    bytes: 0,
                    rtt_ms: sample,
                    path_kind: ConnectionPathKind::Relay,
                };
                assert_eq!(abr.sample(&stats, stale), None);
            }
        }
        assert_eq!(window.limit, if rtt == 50 { 7 } else { 10 });
        assert_eq!(window.timeout, Duration::from_millis(3 * rtt));
        assert_eq!((stale, pli, abr.current), (0, 0, 4_000_000));
        assert_eq!(
            admission(window.limit, (0..window.limit).map(|i| i == 0), false),
            Some(Some(1))
        );
    }
}

#[test]
fn packet_loss_limits_pli_until_idr() {
    let mut order = FrameOrder::default();
    let now = Instant::now();
    assert!(order.accept(0, true));
    assert!(!order.accept(2, false));
    assert!(order.request(now));
    assert!(!order.accept(3, false));
    assert!(!order.request(now + Duration::from_millis(16)));
    assert!(order.accept(4, true));
    assert!(order.accept(5, false));
}
