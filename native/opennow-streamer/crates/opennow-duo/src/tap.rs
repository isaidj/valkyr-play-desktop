use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use opennow_media_types::{EncodedFrame, MediaCodec};

const DUO_MEDIA_QUEUE_CAPACITY: usize = 64;

#[derive(Debug, Clone)]
pub struct DuoEncodedFrame {
    pub codec: MediaCodec,
    pub data: Arc<[u8]>,
    pub timestamp: u64,
    pub clock_rate_hz: u32,
    pub keyframe: bool,
}

impl DuoEncodedFrame {
    pub fn is_video(&self) -> bool {
        matches!(
            self.codec,
            MediaCodec::H264 | MediaCodec::H265 | MediaCodec::Av1
        )
    }
}

struct DuoMediaHub {
    active: AtomicBool,
    keyframe_requested: AtomicBool,
    /// Set when a video frame was dropped or arrived incomplete: everything after it until the next
    /// keyframe would decode as garbage on the guest, so the sender must wait for a keyframe.
    resync_requested: AtomicBool,
    queue: Mutex<VecDeque<DuoEncodedFrame>>,
    notify: Condvar,
}

impl DuoMediaHub {
    fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
            keyframe_requested: AtomicBool::new(false),
            resync_requested: AtomicBool::new(false),
            queue: Mutex::new(VecDeque::with_capacity(DUO_MEDIA_QUEUE_CAPACITY)),
            notify: Condvar::new(),
        }
    }
}

static HUB: OnceLock<DuoMediaHub> = OnceLock::new();

fn hub() -> &'static DuoMediaHub {
    HUB.get_or_init(DuoMediaHub::new)
}

/// Fast-path check called on every incoming GFN frame in `MediaSink::push`.
/// Costs a single relaxed/acquire atomic load when Valkyr Duo is inactive.
#[inline]
pub fn publish_if_active(frame: &EncodedFrame) {
    let hub = hub();
    if !hub.active.load(Ordering::Acquire) {
        return;
    }
    if matches!(frame.codec, MediaCodec::Unsupported(_)) {
        return;
    }
    let is_video = matches!(
        frame.codec,
        MediaCodec::H264 | MediaCodec::H265 | MediaCodec::Av1
    );
    if is_video && !frame.contiguous {
        // Packets of this frame were lost on the GFN leg. The host's own decoder conceals that,
        // but forwarding it would corrupt the guest's picture until the next keyframe.
        mark_video_gap(hub);
        return;
    }
    let duo_frame = DuoEncodedFrame {
        codec: frame.codec.clone(),
        data: Arc::clone(&frame.data),
        timestamp: frame.timestamp,
        clock_rate_hz: frame.clock_rate_hz,
        keyframe: frame.keyframe,
    };
    let Ok(mut queue) = hub.queue.try_lock() else {
        // Never block GFN media hot-path if consumer is momentarily holding lock
        if is_video {
            mark_video_gap(hub);
        }
        return;
    };
    if queue.len() >= DUO_MEDIA_QUEUE_CAPACITY {
        // Drop oldest frame so local playback and guest latency stay bounded
        if queue.pop_front().is_some_and(|dropped| dropped.is_video()) {
            mark_video_gap(hub);
        }
    }
    queue.push_back(duo_frame);
    hub.notify.notify_one();
}

fn mark_video_gap(hub: &DuoMediaHub) {
    hub.resync_requested.store(true, Ordering::Release);
    hub.keyframe_requested.store(true, Ordering::Release);
}

/// True once after a video frame was dropped or skipped since the last call; the sender should then
/// hold video until the next keyframe.
#[inline]
pub fn take_resync_request() -> bool {
    let hub = hub();
    if !hub.resync_requested.load(Ordering::Acquire) {
        return false;
    }
    hub.resync_requested.swap(false, Ordering::AcqRel)
}

/// Signal the active GFN pipeline to ask NVIDIA's server for an immediate IDR keyframe
/// so a newly connected Valkyr Duo guest gets instant video.
pub fn request_keyframe() {
    hub().keyframe_requested.store(true, Ordering::Release);
}

/// Consumed by `MediaSink::push` on the next video frame.
#[inline]
pub fn take_keyframe_request() -> bool {
    let hub = hub();
    if !hub.keyframe_requested.load(Ordering::Acquire) {
        return false;
    }
    hub.keyframe_requested.swap(false, Ordering::AcqRel)
}

pub struct DuoMediaSubscription {
    _private: (),
}

impl DuoMediaSubscription {
    pub fn subscribe() -> Self {
        let hub = hub();
        {
            let mut queue = hub
                .queue
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            queue.clear();
        }
        hub.resync_requested.store(false, Ordering::Release);
        hub.active.store(true, Ordering::Release);
        hub.keyframe_requested.store(true, Ordering::Release);
        Self { _private: () }
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Option<DuoEncodedFrame> {
        let hub = hub();
        let mut queue = hub
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(frame) = queue.pop_front() {
            return Some(frame);
        }
        let (mut guard, _) = hub
            .notify
            .wait_timeout(queue, timeout)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.pop_front()
    }

    /// Sleeps until at least one frame is queued or `timeout` elapses, without consuming any frame.
    pub fn wait_for_frame(&self, timeout: Duration) {
        let hub = hub();
        let queue = hub
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !queue.is_empty() {
            return;
        }
        let _ = hub
            .notify
            .wait_timeout(queue, timeout)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }

    pub fn drain_pending(&self) -> Vec<DuoEncodedFrame> {
        let hub = hub();
        let mut queue = hub
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        queue.drain(..).collect()
    }
}

impl Drop for DuoMediaSubscription {
    fn drop(&mut self) {
        let hub = hub();
        hub.active.store(false, Ordering::Release);
        hub.keyframe_requested.store(false, Ordering::Release);
        if let Ok(mut queue) = hub.queue.lock() {
            queue.clear();
        }
        hub.notify.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_frame(seq: u64, keyframe: bool) -> EncodedFrame {
        EncodedFrame {
            mid: "video-0".to_owned(),
            codec: MediaCodec::H264,
            data: Arc::from([0u8, 0, 0, 1, seq as u8]),
            frame_index: Some(seq as u32),
            timestamp: seq * 1500,
            clock_rate_hz: 90_000,
            keyframe,
            contiguous: true,
            ssrc: Some(1),
        }
    }

    // The hub is process-global; tests that touch it must not run concurrently.
    static HUB_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn sample_incomplete(seq: u64) -> EncodedFrame {
        EncodedFrame {
            contiguous: false,
            ..sample_frame(seq, false)
        }
    }

    #[test]
    fn duo_tap_overflow_of_video_requests_resync() {
        let _guard = HUB_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let sub = DuoMediaSubscription::subscribe();
        let _ = take_resync_request();
        for i in 0..(DUO_MEDIA_QUEUE_CAPACITY as u64 + 1) {
            publish_if_active(&sample_frame(i, i == 0));
        }
        assert!(
            take_resync_request(),
            "dropping a video frame must force the guest to wait for a keyframe"
        );
        assert!(!take_resync_request());
        drop(sub);
    }

    #[test]
    fn duo_tap_skips_incomplete_frames_and_requests_resync() {
        let _guard = HUB_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let sub = DuoMediaSubscription::subscribe();
        let _ = take_resync_request();
        let _ = take_keyframe_request();
        publish_if_active(&sample_frame(1, true));
        publish_if_active(&sample_incomplete(2));
        let frames = sub.drain_pending();
        assert_eq!(
            frames.len(),
            1,
            "an incomplete GFN frame must not reach the guest"
        );
        assert!(take_resync_request());
        assert!(
            take_keyframe_request(),
            "an incomplete frame should ask GFN for a fresh keyframe"
        );
        drop(sub);
    }

    #[test]
    fn duo_tap_drops_oldest_on_overflow_and_signals_keyframe() {
        let _guard = HUB_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let sub = DuoMediaSubscription::subscribe();
        assert!(take_keyframe_request());
        assert!(!take_keyframe_request());

        for i in 0..(DUO_MEDIA_QUEUE_CAPACITY as u64 + 10) {
            publish_if_active(&sample_frame(i, i == 0));
        }

        let frames = sub.drain_pending();
        assert_eq!(frames.len(), DUO_MEDIA_QUEUE_CAPACITY);
        assert_eq!(frames[0].timestamp, 10 * 1500);
        drop(sub);
    }
}
