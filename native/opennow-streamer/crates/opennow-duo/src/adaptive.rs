//! One instance per physical host room. Decisions use the guest's 2 s receive
//! windows, not the host's GFN profile or a speed inferred from its interface.
use super::encoder::Encoder;
use crate::{DuoEncodedFrame, session_log::MediaWindow, tap};
use opennow_streamer_transport::valkyr_duo_rtc::{DuoMediaCodec, ValkyrDuoRtcHost};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const MIN: i32 = 1_500_000;
const MAX: i32 = 6_000_000;
#[derive(Default)]
struct Policy {
    target: i32,
    last_stats: Option<Instant>,
    bad: Option<Instant>,
    stable: u8,
    backoff: u8,
    probe: Option<Instant>,
    supported: bool,
    delivered: i32,
}
impl Policy {
    fn congested(&mut self, now: Instant) {
        self.stable = 0;
        let elapsed = self.bad.map(|t| now.saturating_duration_since(t));
        if elapsed.is_some_and(|d| d < Duration::from_millis(400)) {
            return;
        }
        self.bad = Some(now);
        if self.target == 0 {
            if self.supported
                && self.fresh(now)
                && elapsed.is_some_and(|d| d <= Duration::from_secs(6))
            {
                if self
                    .probe
                    .take()
                    .is_some_and(|t| now.duration_since(t) < Duration::from_secs(10))
                {
                    self.backoff = (self.backoff + 1).min(3);
                }
                self.target = if self.delivered > 0 {
                    (self.delivered * 3 / 4).clamp(MIN, MAX)
                } else {
                    3_000_000
                };
            }
        } else {
            self.target = (self.target * 2 / 3).max(MIN);
        }
    }
    fn fresh(&self, now: Instant) -> bool {
        self.last_stats
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(7))
    }
    fn stats(&mut self, now: Instant, msg: &Value) {
        if self
            .last_stats
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(1))
        {
            return;
        }
        self.supported = msg["adaptiveH264"] == true;
        if !self.supported {
            self.target = 0;
            return;
        }
        if !self.fresh(now) {
            self.stable = 0
        }
        self.last_stats = Some(now);
        self.delivered = msg["videoKbps"].as_u64().unwrap_or(0).min(250_000) as i32 * 1000;
        let peak = msg["maxExcessMs"].as_i64().unwrap_or(0);
        let loss = msg["link"]["videoLoss"].as_f64().unwrap_or(0.);
        if msg["congested"] == true
            || loss >= 0.05
            || msg["videoSkipped"].as_u64().unwrap_or(0) >= 3
        {
            self.congested(now);
        } else if peak >= 80 || loss > 0.01 || msg["videoFrames"].as_u64().unwrap_or(0) < 10 {
            self.stable = 0;
        } else if self.target > 0 {
            self.stable = self.stable.saturating_add(1);
            if self.stable % 2 == 0 {
                self.target = (self.target + 1_000_000).min(MAX)
            }
            // An adapted stream cannot prove spare capacity above its own rate.
            // Try an original IDR after sustained clean delivery. Back off on recurrence.
            if self.stable >= (10 << self.backoff) && self.target == MAX {
                self.probe = Some(now);
                self.target = 0;
                self.bad = None;
                self.stable = 0;
            }
        }
    }
}
#[derive(Default)]
pub(crate) struct Auto {
    enabled: bool,
    policy: Policy,
    worker: Option<Encoder>,
    active: bool,
    last_output: Option<Instant>,
    last_sent: Option<u64>,
    last_codec: Option<opennow_media_types::MediaCodec>,
    failed: bool,
    since_return: Option<Instant>,
    reported: Option<(&'static str, i32)>,
    cost_us: u64,
    need_idr: bool,
}
impl Auto {
    pub fn reset(&mut self) {
        let enabled = self.enabled;
        *self = Self {
            enabled,
            ..Self::default()
        };
    }
    pub fn enable(&mut self, on: bool) {
        if self.enabled == on {
            return;
        }
        self.enabled = on;
        self.policy = Policy::default();
        self.failed = false;
        self.reported = None;
        if !on && !self.active {
            self.worker = None
        }
    }
    pub fn report(&mut self, msg: &Value) {
        if !self.enabled || self.failed {
            return;
        }
        let now = Instant::now();
        if msg["excessMs"].as_u64().unwrap_or(0) > 0 {
            self.policy.congested(now)
        }
    }
    pub fn stats(&mut self, msg: &Value) {
        if self.enabled && !self.failed {
            self.policy.stats(Instant::now(), msg)
        }
    }
    pub fn refresh(&mut self) {
        self.need_idr = true;
        if let Some(w) = &self.worker {
            w.refresh()
        }
    }
    pub fn adapted(&self) -> bool {
        self.active
    }
    fn fail(&mut self, rtc: &mut ValkyrDuoRtcHost) {
        if self.active {
            rtc.request_next_keyframe();
            tap::request_keyframe();
        }
        self.worker = None;
        self.active = false;
        self.failed = true;
        self.policy.target = 0;
        self.since_return = None;
    }
    pub fn original(&mut self, frame: &DuoEncodedFrame, rtc: &mut ValkyrDuoRtcHost) -> bool {
        if !frame.is_video() {
            return true;
        }
        if self.enabled
            && (frame.clock_rate_hz != 90_000
                || self.last_codec.as_ref().is_some_and(|c| *c != frame.codec))
        {
            self.fail(rtc);
        }
        self.last_codec = Some(frame.codec.clone());
        if self.active {
            if self.policy.target != 0
                || !frame.keyframe
                || self.last_sent.is_some_and(|prev| frame.timestamp <= prev)
            {
                return false;
            }
            self.worker = None;
            self.active = false;
            self.since_return = None;
        }
        self.last_sent = Some(frame.timestamp);
        true
    }
    pub fn poll(&mut self, rtc: &mut ValkyrDuoRtcHost, hold: bool, window: &mut MediaWindow) {
        let now = Instant::now();
        if self.policy.target > 0 && !self.policy.fresh(now) {
            // Missing feedback is never evidence of recovery.
            self.policy.target = MIN;
            self.policy.stable = 0;
        }
        if self.policy.target > 0 && self.worker.is_none() {
            if !rtc.supports_duo_baseline() {
                self.fail(rtc);
                return;
            }
            self.worker = Encoder::start(self.policy.target);
            self.last_output = Some(now);
            self.need_idr = true;
            if self.worker.is_none() {
                self.fail(rtc);
                return;
            }
        }
        if self.policy.target == 0 {
            if !self.active {
                self.worker = None;
                return;
            }
            if self
                .since_return
                .is_none_or(|t| now.duration_since(t) > Duration::from_secs(1))
            {
                tap::request_keyframe();
                self.since_return = Some(now);
            }
        } else {
            self.since_return = None
        }
        let Some(worker) = &self.worker else { return };
        if self.policy.target > 0 {
            worker.bitrate(self.policy.target)
        }
        if self
            .last_output
            .is_some_and(|t| now.duration_since(t) > Duration::from_millis(1500))
        {
            self.fail(rtc);
            return;
        }
        loop {
            let unit = match worker.output.try_recv() {
                Ok(u) => u,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.fail(rtc);
                    return;
                }
            };
            self.last_output = Some(now);
            self.cost_us = unit.cost_us;
            if hold || unit.received.elapsed() > Duration::from_millis(70) {
                self.need_idr = true;
                continue;
            }
            if self.last_sent.is_some_and(|t| unit.pts <= t) {
                // The source is ahead of its decoded picture. Reserve the next slot
                // for a fresh IDR instead of sending an older presentation time.
                self.active = true;
                self.need_idr = true;
                worker.refresh();
                continue;
            }
            if (self.need_idr || rtc.is_waiting_for_keyframe()) && !unit.idr {
                worker.refresh();
                continue;
            }
            self.active = true;
            self.need_idr = false;
            self.last_sent = Some(unit.pts);
            window.video(unit.data.len(), unit.idr);
            rtc.write_media_frame(DuoMediaCodec::H264, unit.data, unit.pts, 90000, unit.idr);
        }
    }
    pub fn status(&mut self) -> Option<Value> {
        let label = if self.failed {
            "fallback"
        } else if self.active && self.policy.target == 0 {
            "returning"
        } else if self.active {
            "adapted"
        } else if self.worker.is_some() {
            "warming"
        } else if !self.enabled {
            "original"
        } else if !self.policy.supported {
            "waiting"
        } else {
            "monitoring"
        };
        let key = (label, self.policy.target);
        if self.reported == Some(key) {
            return None;
        }
        self.reported = Some(key);
        Some(
            json!({"type":"valkyr-duo-event","event":"adaptive","enabled":self.enabled,
            "state":label,"kbps":self.policy.target/1000,"encodeUs":self.cost_us,
            "receivedKbps":self.policy.delivered/1000}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(kbps: u64) -> Value {
        json!({"adaptiveH264":true,"videoFrames":100,"videoKbps":kbps,"maxExcessMs":23})
    }
    #[test]
    fn no_feedback_or_old_peer_never_starts_a_worker() {
        let mut p = Policy::default();
        let t = Instant::now();
        p.stats(t, &json!({"videoFrames":100,"videoKbps":25000}));
        p.congested(t);
        p.congested(t + Duration::from_secs(1));
        assert_eq!(p.target, 0);
        p.stats(t + Duration::from_secs(2), &sample(7000));
        p.congested(t + Duration::from_secs(12));
        p.congested(t + Duration::from_secs(13));
        assert_eq!(p.target, 0);
    }
    #[test]
    fn loss_then_quiet_scene_and_failed_probe_back_off() {
        let mut p = Policy::default();
        let t = Instant::now();
        let sec = |i| t + Duration::from_secs(i);
        let mut loss = sample(6000);
        loss["link"] = json!({"videoLoss":0.07});
        p.stats(t, &loss);
        assert_eq!(p.target, 0);
        p.stats(sec(2), &loss);
        assert_eq!(p.target, 4500000);
        p.congested(sec(3));
        assert_eq!(p.target, 3000000);
        for i in 1..10 {
            p.stats(sec(3 + i * 2), &sample(20));
            assert_ne!(p.target, 0);
        }
        p.stats(sec(23), &sample(10));
        assert_eq!(p.target, 0);
        p.congested(sec(24));
        p.congested(sec(25));
        assert_eq!(p.backoff, 1);
        assert_eq!(p.target, MIN);
        for i in 1..20 {
            p.stats(sec(25 + i * 2), &sample(1000));
            assert_ne!(p.target, 0);
        }
        p.stats(sec(65), &sample(1000));
        assert_eq!(p.target, 0);
    }
    #[test]
    fn reconnect_clears_codec_and_delivery_history_and_new_room_is_original() {
        let mut a = Auto::default();
        a.enable(true);
        a.last_sent = Some(999);
        a.last_codec = Some(opennow_media_types::MediaCodec::H265);
        a.policy.target = MAX;
        a.active = true;
        a.reset();
        assert!(a.enabled && !a.active && a.worker.is_none());
        assert!(a.last_codec.is_none() && a.last_sent.is_none());
        assert_eq!(a.policy.target, 0);
        assert!(!Auto::default().enabled);
    }
}
