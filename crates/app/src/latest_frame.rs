use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;
use remote_assist_codec::DecodedFrame;

/// Bounded capacity-1 latest-frame-wins queue bridging the video decoder and GPU renderer.
///
/// Writing a new frame overwrites any unconsumed older frame immediately, guaranteeing that
/// rendering never accumulates frame backlog or adds latency.
#[derive(Clone, Default)]
pub struct LatestFrameSlot {
    inner: Arc<LatestFrameInner>,
}

#[derive(Default)]
struct LatestFrameInner {
    slot: Mutex<Option<Arc<DecodedFrame>>>,
    generation: AtomicU64,
    overwritten: AtomicU64,
}

impl LatestFrameSlot {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Publishes a newly decoded frame, overwriting any unrendered older frame.
    pub fn publish(&self, frame: DecodedFrame) {
        let mut guard = self.inner.slot.lock();
        if guard.is_some() {
            self.inner.overwritten.fetch_add(1, Ordering::Relaxed);
        }
        *guard = Some(Arc::new(frame));
        self.inner.generation.fetch_add(1, Ordering::Release);
    }

    /// Takes the latest unrendered frame (if any) without blocking.
    #[must_use]
    pub fn take_latest(&self) -> Option<(u64, Arc<DecodedFrame>)> {
        let mut guard = self.inner.slot.lock();
        let frame = guard.take()?;
        let generation = self.generation();
        Some((generation, frame))
    }

    /// Peeks the current generation counter.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.inner.generation.load(Ordering::Acquire)
    }

    /// Number of unconsumed frames overwritten by fresher frames.
    #[must_use]
    pub fn overwritten_count(&self) -> u64 {
        self.inner.overwritten.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use remote_assist_codec::DecodedFrame;
    use remote_assist_protocol::{ColorSpace, PixelFormat};

    use super::LatestFrameSlot;

    fn dummy_frame(seq: u64) -> DecodedFrame {
        DecodedFrame {
            seq,
            timestamp_us: seq * 1000,
            width: 16,
            height: 16,
            pixel_format: PixelFormat::Nv12,
            color_space: ColorSpace::Bt709Limited,
            y_plane: vec![16; 256],
            uv_plane: vec![128; 128],
            u_plane: Vec::new(),
            v_plane: Vec::new(),
        }
    }

    #[test]
    fn latest_frame_slot_overwrites_stale_frames() {
        let slot = LatestFrameSlot::new();
        slot.publish(dummy_frame(1));
        slot.publish(dummy_frame(2));
        slot.publish(dummy_frame(3));

        assert_eq!(slot.overwritten_count(), 2);
        let (generation, frame) = slot.take_latest().expect("latest frame");
        assert_eq!(generation, 3);
        assert_eq!(frame.seq, 3);
        assert!(slot.take_latest().is_none());
    }
}
