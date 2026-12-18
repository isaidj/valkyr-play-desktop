//! Keeps Duo video latency bounded when the host→guest path cannot carry the GFN bitrate.
//!
//! The host forwards GeForce NOW's encoded stream as-is: it cannot re-encode at a lower bitrate.
//! When the guest's link is slower than that bitrate (mobile data, a congested Wi-Fi), the
//! excess waits in network buffers, and cellular buffers hold seconds. Video then falls further
//! and further behind while input (guest→host, a few bytes) stays instant. Nothing drains that
//! queue on its own, so the lag keeps growing even after the link recovers.
//!
//! The fix has two halves:
//! - [`ArrivalDelayTracker`] (guest) compares each video frame's arrival time with the host's
//!   send time (RTP abs-send-time). Clocks differ by an unknown offset, so it only tracks the
//!   *excess* over the lowest delay seen. A sustained excess means a queue is building; the guest
//!   sends `{"type":"congestion","excessMs":N}` to the host.
//! - [`CongestionDrain`] (host) stops sending video for about that long, so the queue empties,
//!   then resumes on a fresh keyframe.
//!
//! When the link stays slower than the bitrate the cycle repeats: the guest sees fewer frames,
//! but the delay stays bounded instead of growing for as long as the session lasts.

use std::time::{Duration, Instant};

/// Wire `type` of the guest→host congestion report.
pub const CONGESTION_MESSAGE_TYPE: &str = "congestion";

/// abs-send-time wraps every 64 s; differences are folded into ±32 s.
const ABS_SEND_TIME_WRAP_MS: i64 = 64_000;
/// Delay above the baseline that counts as a queue building up.
const EXCESS_THRESHOLD_MS: i64 = 120;
/// Below this the queue counts as empty again.
const CLEAR_THRESHOLD_MS: i64 = 60;
/// The excess must hold this long (every sample above the threshold) before we report it, so
/// one late frame or one NACK round trip does not freeze video.
const SUSTAIN: Duration = Duration::from_millis(150);
/// While congested the report is repeated this often, in case one was lost.
const REPORT_REPEAT: Duration = Duration::from_millis(500);
/// The baseline may creep upward this fast, absorbing clock drift between the two devices.
/// Congestion grows delay far faster than this.
const BASELINE_CREEP_MS_PER_S: f64 = 1.0;
/// A jump this large is a restart or a clock step, not congestion: start over.
const DISCONTINUITY_MS: i64 = 10_000;

/// What the guest tells the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CongestionReport {
    /// A queue of about this many ms built up: pause video.
    Congested(u64),
    /// The queue emptied: resume video.
    Clear,
}

impl CongestionReport {
    /// `excessMs` on the wire; 0 means clear.
    pub fn excess_ms(self) -> u64 {
        match self {
            Self::Congested(ms) => ms.max(1),
            Self::Clear => 0,
        }
    }

    pub fn to_json(self) -> serde_json::Value {
        serde_json::json!({ "type": CONGESTION_MESSAGE_TYPE, "excessMs": self.excess_ms() })
    }
}

/// Guest side: turns per-packet one-way delays (video frames and audio packets, which share the
/// path) into congestion reports.
#[derive(Debug, Default)]
pub struct ArrivalDelayTracker {
    baseline_ms: Option<f64>,
    last_sample_at: Option<Instant>,
    above_since: Option<Instant>,
    congested: bool,
    last_report_at: Option<Instant>,
    last_excess_ms: i64,
}

impl ArrivalDelayTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget everything (new connection, new codec, path change).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Latest delay above the baseline, for diagnostics.
    pub fn excess_ms(&self) -> i64 {
        self.last_excess_ms
    }

    pub fn is_congested(&self) -> bool {
        self.congested
    }

    /// Feeds one sample: `now` is when the guest got it, `sent_at` the host's send time as
    /// carried by abs-send-time (both on the guest's clock, up to an unknown constant offset).
    pub fn observe_instants(&mut self, now: Instant, sent_at: Instant) -> Option<CongestionReport> {
        let raw_ms = if now >= sent_at {
            now.duration_since(sent_at).as_millis() as i64
        } else {
            -(sent_at.duration_since(now).as_millis() as i64)
        };
        self.observe(now, raw_ms)
    }

    /// Same as [`Self::observe_instants`] with the raw (offset-polluted) one-way delay in ms.
    pub fn observe(&mut self, now: Instant, raw_delay_ms: i64) -> Option<CongestionReport> {
        let elapsed_s = self
            .last_sample_at
            .map(|last| now.saturating_duration_since(last).as_secs_f64())
            .unwrap_or(0.0);
        // Unobserved time cannot establish that a queue persisted.
        if elapsed_s > 0.100 {
            self.above_since = None;
        }
        self.last_sample_at = Some(now);

        let Some(baseline) = self.baseline_ms else {
            self.baseline_ms = Some(raw_delay_ms as f64);
            self.last_excess_ms = 0;
            return None;
        };
        // Fold abs-send-time wraps relative to the baseline.
        let mut diff = raw_delay_ms - baseline.round() as i64;
        diff = (diff + ABS_SEND_TIME_WRAP_MS / 2).rem_euclid(ABS_SEND_TIME_WRAP_MS)
            - ABS_SEND_TIME_WRAP_MS / 2;
        if diff.abs() > DISCONTINUITY_MS {
            let was_congested = self.congested;
            self.reset();
            self.baseline_ms = Some(raw_delay_ms as f64);
            self.last_sample_at = Some(now);
            return was_congested.then_some(CongestionReport::Clear);
        }

        let crept = baseline + BASELINE_CREEP_MS_PER_S * elapsed_s;
        let sample = baseline + diff as f64;
        let new_baseline = crept.min(sample);
        self.baseline_ms = Some(new_baseline);
        let excess = (sample - new_baseline).round() as i64;
        self.last_excess_ms = excess;

        if self.congested {
            if excess < CLEAR_THRESHOLD_MS {
                self.congested = false;
                self.above_since = None;
                self.last_report_at = Some(now);
                return Some(CongestionReport::Clear);
            }
            if self
                .last_report_at
                .is_none_or(|last| now.duration_since(last) >= REPORT_REPEAT)
            {
                self.last_report_at = Some(now);
                return Some(CongestionReport::Congested(excess as u64));
            }
            return None;
        }
        if excess < EXCESS_THRESHOLD_MS {
            self.above_since = None;
            return None;
        }
        let since = *self.above_since.get_or_insert(now);
        // Keep the jitter filter for moderate excursions. At twice the queue
        // threshold, use half the observation window to limit overshoot.
        let sustain = if excess >= 2 * EXCESS_THRESHOLD_MS {
            SUSTAIN / 2
        } else {
            SUSTAIN
        };
        if now.duration_since(since) < sustain {
            return None;
        }
        self.above_since = None;
        self.congested = true;
        self.last_report_at = Some(now);
        Some(CongestionReport::Congested(excess as u64))
    }
}

/// Each report keeps video paused this much longer; the guest repeats reports every 500 ms while
/// the queue is still there, so a lost "clear" costs at most this.
const PAUSE_PER_REPORT: Duration = Duration::from_millis(1000);
/// Longest single pause, even if the guest keeps reporting (a guest that never sees the queue
/// empty, for example because audio stopped, must not freeze video for good).
const MAX_PAUSE: Duration = Duration::from_millis(3000);

/// Host side: pauses video so a queue on the guest's path can empty.
#[derive(Debug, Default)]
pub struct CongestionDrain {
    pause_started: Option<Instant>,
    pause_until: Option<Instant>,
    resume_pending: bool,
    reports: u64,
}

impl CongestionDrain {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies a guest report (`excessMs`; 0 = clear). Returns true when a new pause starts.
    pub fn on_report(&mut self, now: Instant, excess_ms: u64) -> bool {
        if excess_ms == 0 {
            self.pause_until = None;
            self.pause_started = None;
            return false;
        }
        self.reports += 1;
        let started = self.pause_until.is_some_and(|until| now < until);
        let start = if started {
            self.pause_started.unwrap_or(now)
        } else {
            now
        };
        self.pause_started = Some(start);
        self.pause_until = Some((now + PAUSE_PER_REPORT).min(start + MAX_PAUSE));
        self.resume_pending = true;
        !started
    }

    /// True while video must not be sent.
    pub fn is_draining(&mut self, now: Instant) -> bool {
        match self.pause_until {
            Some(until) if now < until => true,
            Some(_) => {
                self.pause_until = None;
                self.pause_started = None;
                false
            }
            None => false,
        }
    }

    /// True once when a pause has ended: the sender must restart on a keyframe, since the
    /// frames skipped during the pause were references for what follows.
    pub fn take_resume(&mut self, now: Instant) -> bool {
        if self.resume_pending && !self.is_draining(now) {
            self.resume_pending = false;
            return true;
        }
        false
    }

    /// Pauses requested since the session began, for diagnostics.
    pub fn reports(&self) -> u64 {
        self.reports
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn silence_is_not_evidence_of_a_sustained_queue() {
        let mut tracker = ArrivalDelayTracker::new();
        let start = Instant::now();
        for (ms, delay) in [(0, 0), (10, 150), (260, 300), (280, 0)] {
            assert_eq!(
                tracker.observe(start + Duration::from_millis(ms), delay),
                None
            );
        }
    }

    #[test]
    fn severe_queue_gets_early_feedback() {
        let mut tracker = ArrivalDelayTracker::new();
        let start = Instant::now();
        for (ms, delay) in [
            (0, 0),
            (10, 280),
            (50, 0),
            (60, 130),
            (110, 160),
            (140, 210),
        ] {
            assert_eq!(
                tracker.observe(start + Duration::from_millis(ms), delay),
                None
            );
        }
        assert_eq!(
            tracker.observe(start + Duration::from_millis(150), 250),
            Some(CongestionReport::Congested(250))
        );
    }

    #[test]
    fn steady_delay_and_clock_offset_never_report() {
        let start = Instant::now();
        let mut tracker = ArrivalDelayTracker::new();
        // Unknown 31.9 s clock offset, small jitter.
        for i in 0..3000u64 {
            let now = start + Duration::from_millis(i * 16);
            let jitter = (i % 7) as i64 * 6;
            assert_eq!(tracker.observe(now, 31_900 + jitter), None, "frame {i}");
        }
    }

    #[test]
    fn abs_send_time_wrap_is_not_a_spike() {
        let start = Instant::now();
        let mut tracker = ArrivalDelayTracker::new();
        tracker.observe(start, 63_990);
        // The 64 s wrap moves the raw value to ~-10 ms; that is the same delay.
        for i in 1..100u64 {
            let raw = if i < 50 { 63_995 } else { -5 };
            assert_eq!(
                tracker.observe(start + Duration::from_millis(i * 16), raw),
                None
            );
        }
        assert!(tracker.excess_ms().abs() < 20);
    }

    #[test]
    fn growing_delay_reports_then_clears_when_the_queue_empties() {
        let start = Instant::now();
        let mut tracker = ArrivalDelayTracker::new();
        let mut reports = Vec::new();
        for i in 0..400u64 {
            let now = start + Duration::from_millis(i * 10);
            // Delay grows 1.5 ms per ms from 0.5 s, then the queue empties at 2 s.
            let grow = match i {
                50..=199 => ((i - 50) * 15) as i64,
                _ => 0,
            };
            if let Some(r) = tracker.observe(now, 40 + grow) {
                reports.push((i, r));
            }
        }
        let first = reports
            .first()
            .copied()
            .expect("a growing queue must be reported");
        assert!(
            matches!(first.1, CongestionReport::Congested(ms) if (120..=600).contains(&ms)),
            "{first:?}"
        );
        let repeats = reports
            .iter()
            .filter(|(_, r)| matches!(r, CongestionReport::Congested(_)))
            .count();
        assert!(
            repeats >= 2,
            "repeated while the queue is there: {reports:?}"
        );
        assert_eq!(
            reports.last().map(|(i, r)| (*i, *r)),
            Some((200, CongestionReport::Clear))
        );
        assert!(!tracker.is_congested());
    }

    #[test]
    fn drain_pauses_until_clear_then_asks_for_one_keyframe() {
        let start = Instant::now();
        let ms = |n: u64| start + Duration::from_millis(n);
        let mut drain = CongestionDrain::new();
        assert!(!drain.is_draining(start));
        assert!(drain.on_report(start, 400));
        assert!(!drain.on_report(ms(500), 300), "same pause, extended");
        assert!(drain.is_draining(ms(1400)));
        assert!(!drain.take_resume(ms(1400)));
        assert!(!drain.on_report(ms(1450), 0), "clear");
        assert!(!drain.is_draining(ms(1451)));
        assert!(drain.take_resume(ms(1451)));
        assert!(!drain.take_resume(ms(1452)), "only once");
    }

    #[test]
    fn drain_never_pauses_longer_than_the_cap() {
        let start = Instant::now();
        let mut drain = CongestionDrain::new();
        for n in 0..6u64 {
            drain.on_report(start + Duration::from_millis(n * 500), 900);
        }
        // Reports kept coming, but the first pause ended at 3 s.
        assert!(!drain.is_draining(start + MAX_PAUSE));
        // A lost clear costs at most one second.
        let mut drain = CongestionDrain::new();
        drain.on_report(start, 200);
        assert!(!drain.is_draining(start + PAUSE_PER_REPORT));
    }

    // ---- Network simulation -------------------------------------------------------------------

    struct XorShift(u64);
    impl XorShift {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn chance(&mut self, per_mille: u64) -> bool {
            self.next() % 1000 < per_mille
        }
    }

    /// One video frame in flight: bytes left on the bottleneck, when the host sent it.
    struct InFlight {
        bytes_left: f64,
        sent_ms: u64,
        lost: bool,
        video: bool,
    }

    #[derive(Debug)]
    struct SimResult {
        /// (arrival ms, delay ms) of each frame the guest decoded.
        delays: Vec<(u64, u64)>,
        congested_p95: u64,
        max_delay: u64,
        tail_max: u64,
        reports: u64,
    }

    /// Simulates GFN at 30 Mbit/s / 60 fps through a FIFO bottleneck with an unbounded buffer
    /// (cellular buffers hold seconds): 50 Mbit/s Wi-Fi for 5 s, 12 Mbit/s mobile data with
    /// bursty loss for 20 s, then 50 Mbit/s Wi-Fi again for 15 s. Congestion reports reach the
    /// host after 25 ms (the uplink is not congested).
    fn simulate(guarded: bool) -> SimResult {
        const FPS_MS: u64 = 16;
        const FRAME_BYTES: f64 = 30_000_000.0 / 8.0 / 60.0;
        const END_MS: u64 = 40_000;
        const CONGESTED: (u64, u64) = (5_000, 25_000);
        const REPORT_LATENCY_MS: u64 = 25;
        let capacity_bytes_per_ms = |t: u64| {
            let mbps = if (CONGESTED.0..CONGESTED.1).contains(&t) {
                12.0
            } else {
                50.0
            };
            mbps * 1_000_000.0 / 8.0 / 1000.0
        };

        let origin = Instant::now();
        let at = |ms: u64| origin + Duration::from_millis(ms);
        let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
        let mut tracker = ArrivalDelayTracker::new();
        let mut drain = CongestionDrain::new();
        let mut link: VecDeque<InFlight> = VecDeque::new();
        let mut reports_in_flight: VecDeque<(u64, u64)> = VecDeque::new();
        let mut waiting_for_keyframe = false;
        let mut keyframe_next = false;
        let mut loss_burst_left = 0u32;
        let mut delays = Vec::new();

        for t in 0..END_MS {
            // Host: congestion reports arriving from the guest.
            while reports_in_flight.front().is_some_and(|(due, _)| *due <= t) {
                let (_, excess) = reports_in_flight.pop_front().unwrap();
                if guarded {
                    drain.on_report(at(t), excess);
                }
            }
            if guarded && drain.take_resume(at(t)) {
                waiting_for_keyframe = true;
                keyframe_next = true; // GFN answers the IDR request with the next frame
            }
            // Host: a new GFN frame every 16 ms.
            if t % FPS_MS == 0 && !(guarded && drain.is_draining(at(t))) {
                let keyframe = std::mem::take(&mut keyframe_next);
                if !waiting_for_keyframe || keyframe {
                    waiting_for_keyframe = false;
                    let size = if keyframe {
                        FRAME_BYTES * 4.0
                    } else {
                        FRAME_BYTES
                    };
                    // Bursty loss on mobile data: bursts of ~5 frames, ~1 % of the time.
                    let congested = (CONGESTED.0..CONGESTED.1).contains(&t);
                    if congested && loss_burst_left == 0 && rng.chance(10) {
                        loss_burst_left = 1 + (rng.next() % 8) as u32;
                    }
                    let lost = loss_burst_left > 0;
                    loss_burst_left = loss_burst_left.saturating_sub(1);
                    link.push_back(InFlight {
                        bytes_left: size,
                        sent_ms: t,
                        lost,
                        video: true,
                    });
                }
            }
            // Host: Opus every 10 ms keeps flowing during a pause (and lets the guest see the
            // queue empty).
            if t % 10 == 5 {
                link.push_back(InFlight {
                    bytes_left: 200.0,
                    sent_ms: t,
                    lost: false,
                    video: false,
                });
            }
            // Bottleneck: serve bytes in FIFO order.
            let mut budget = capacity_bytes_per_ms(t);
            while budget > 0.0 {
                let Some(front) = link.front_mut() else { break };
                let used = front.bytes_left.min(budget);
                front.bytes_left -= used;
                budget -= used;
                if front.bytes_left <= 0.0 {
                    let frame = link.pop_front().unwrap();
                    // Guest: 20 ms propagation on top of queueing.
                    let arrival = t + 20;
                    if frame.lost {
                        continue;
                    }
                    let delay = arrival - frame.sent_ms;
                    if frame.video {
                        delays.push((arrival, delay));
                    }
                    if let Some(report) = tracker.observe(at(arrival), delay as i64 + 7_000) {
                        reports_in_flight
                            .push_back((arrival + REPORT_LATENCY_MS, report.excess_ms()));
                    }
                }
            }
        }

        let mut congested: Vec<u64> = delays
            .iter()
            .filter(|(t, _)| (CONGESTED.0 + 2_000..CONGESTED.1).contains(t))
            .map(|(_, d)| *d)
            .collect();
        congested.sort_unstable();
        let congested_p95 = congested[congested.len() * 95 / 100];
        let max_delay = delays.iter().map(|(_, d)| *d).max().unwrap_or(0);
        // Delay once the link has been fast again for 3 s.
        let tail_max = delays
            .iter()
            .filter(|(t, _)| *t >= CONGESTED.1 + 3_000)
            .map(|(_, d)| *d)
            .max()
            .unwrap_or(u64::MAX);
        SimResult {
            delays,
            congested_p95,
            max_delay,
            tail_max,
            reports: drain.reports(),
        }
    }

    #[test]
    fn without_the_guard_mobile_data_lag_grows_and_outlives_the_slow_link() {
        let r = simulate(false);
        assert!(
            r.max_delay > 10_000,
            "the queue grows for as long as the link is slow: {} ms",
            r.max_delay
        );
        assert!(
            r.tail_max > 2_000,
            "and it is still there after Wi-Fi returns: {} ms",
            r.tail_max
        );
    }

    #[test]
    fn with_the_guard_latency_stays_bounded_and_recovers() {
        let r = simulate(true);
        println!(
            "p95={} max={} tail={} reports={} video={}",
            r.congested_p95,
            r.max_delay,
            r.tail_max,
            r.reports,
            r.delays
                .iter()
                .filter(|(t, _)| (7000..25000).contains(t))
                .count()
        );
        assert!(r.reports > 0);
        assert!(
            r.congested_p95 < 900,
            "p95 delay on mobile data: {} ms",
            r.congested_p95
        );
        assert!(r.max_delay < 1_200, "worst delay: {} ms", r.max_delay);
        assert!(
            r.tail_max < 120,
            "delay after Wi-Fi returns: {} ms",
            r.tail_max
        );
        // Video keeps flowing on the slow link (fewer frames, not a frozen picture).
        let congested_frames = r
            .delays
            .iter()
            .filter(|(t, _)| (7_000..25_000).contains(t))
            .count();
        assert!(
            congested_frames > 18 * 60 / 5,
            "frames on mobile data: {congested_frames}"
        );
    }
}
