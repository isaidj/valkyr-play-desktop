//! Local production WebRTC path, from tap to encoded media callback. No decoder or GFN.
//! The host socket and tap are process-wide, so keep this in its own test executable.
use opennow_duo::media::{
    GuestMediaFeedback, GuestMediaRuntime, GuestMediaSession, GuestVideoCodec, GuestVideoFormat,
};
use opennow_media_types::{EncodedFrame, MediaCodec};
use std::sync::mpsc::Sender;

#[derive(Clone, Default)]
struct Probe(Arc<Mutex<Vec<(Instant, EncodedFrame)>>>);
impl GuestMediaRuntime for Probe {
    fn start(
        &self,
        codec: GuestVideoCodec,
        _: GuestVideoFormat,
        _: Sender<GuestMediaFeedback>,
    ) -> Result<Box<dyn GuestMediaSession>, String> {
        assert_eq!(codec, GuestVideoCodec::H264);
        Ok(Box::new(self.clone()))
    }
}
impl GuestMediaSession for Probe {
    fn push(&self, f: EncodedFrame) {
        self.0.lock().unwrap().push((Instant::now(), f));
    }
    fn stop(self: Box<Self>) {}
}

// One black 160x90 IDR, x264 ultrafast zerolatency at 50 Hz without SEI.
const IDR: &[u8] = &[
    0, 0, 0, 1, 103, 66, 192, 11, 218, 10, 55, 228, 192, 68, 0, 0, 3, 0, 4, 0, 0, 3, 1, 146, 60,
    80, 170, 128, 0, 0, 0, 1, 104, 206, 15, 200, 0, 0, 1, 101, 136, 132, 58, 38, 40, 0, 9, 2, 201,
    201, 201, 201, 201, 201, 201, 201, 201, 215, 93, 117, 215, 93, 117, 215, 93, 117, 215, 93, 117,
    215, 93, 117, 215, 93, 117, 215, 93, 117, 215, 93, 117, 215, 93, 117, 215, 93, 117, 215, 93,
    117, 215, 93, 117, 215, 94,
];
const SILENCE: &[u8] = &[0xf8, 0xff, 0xfe]; // 20 ms Opus
fn publish(video: bool, tick: u64) {
    let rate = if video { 90000 } else { 48000 };
    opennow_duo::tap::publish_if_active(&EncodedFrame {
        mid: if video { "v" } else { "a" }.into(),
        codec: if video {
            MediaCodec::H264
        } else {
            MediaCodec::Opus { channels: 2 }
        },
        data: Arc::from(if video { IDR } else { SILENCE }),
        frame_index: None,
        timestamp: (tick + 50) * rate / 50,
        clock_rate_hz: rate as u32,
        keyframe: true,
        contiguous: true,
        ssrc: None,
    });
}
fn summarize(label: &str, mut samples: Vec<u128>) {
    samples.sort_unstable();
    let p = |n: usize| samples[(n * samples.len()).div_ceil(100) - 1];
    println!(
        "{label} n={} p50={} p95={} max={} us",
        samples.len(),
        p(50),
        p(95),
        p(100)
    );
}
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use opennow_duo::guest::{DuoGuestStartConfig, ValkyrDuoGuestManager};
use opennow_duo::host::{DuoHostCommand, DuoStartConfig, ValkyrDuoHostManager};
use opennow_duo::media::GuestInputSource;
use opennow_duo::{DuoInputArbiter, DuoMode};
use opennow_media_types::CapturedInput;
use serde_json::Value;

#[derive(Default)]
struct Queue(Mutex<VecDeque<CapturedInput>>);

impl Queue {
    fn push(&self, input: CapturedInput) {
        self.0.lock().unwrap().push_back(input);
    }
}

impl GuestInputSource for Queue {
    fn take(&self) -> Option<CapturedInput> {
        self.0.lock().unwrap().pop_front()
    }
    fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
}

fn wait_for(what: &str, timeout: Duration, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < timeout, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn media_and_input_share_a_local_duo_session() {
    exercise(false)
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs a hardware VideoToolbox encoder and exclusive use of the Duo tap"]
fn adaptive_video_toolbox() {
    exercise(true)
}

fn exercise(adaptive: bool) {
    let delivered: Arc<Mutex<Vec<(Instant, CapturedInput)>>> = Arc::default();
    let host_events: Arc<Mutex<Vec<Value>>> = Arc::default();
    let guest_events: Arc<Mutex<Vec<Value>>> = Arc::default();

    let sink = Arc::clone(&delivered);
    let hev = Arc::clone(&host_events);
    let mut host = ValkyrDuoHostManager::new(
        Arc::new(DuoInputArbiter::new()),
        Arc::new(move |input| sink.lock().unwrap().push((Instant::now(), input))),
        Arc::new(move |event| hev.lock().unwrap().push(event)),
    );
    let started = host
        .start(DuoStartConfig {
            relay_url: "lan".into(),
            room_code: Some("AVTEST".into()),
            host_name: "Host".into(),
            host_avatar: String::new(),
            game_title: "Test".into(),
            host_char: String::new(),
            guest_char: String::new(),
            mode: DuoMode::CoPilot,
            video_mode: "webrtc".into(),
            allow_guest_kb_mouse: true,
        })
        .expect("host starts");
    let invite = started["inviteUrl"]
        .as_str()
        .expect("invite url")
        .to_owned();
    // The test runs on one machine: point the invite at loopback.
    let port = invite
        .rsplit_once(':')
        .unwrap()
        .1
        .split('/')
        .next()
        .unwrap();
    let invite = format!("http://127.0.0.1:{port}/join/AVTEST");

    // The host gets a game cursor before the guest joins: it must be replayed on join.
    host.send_command(DuoHostCommand::Cursor("AAE=".into()));

    let input = Arc::new(Queue::default());
    let gev = Arc::clone(&guest_events);
    let probe = Probe::default();
    let mut guest = ValkyrDuoGuestManager::new(
        Some(Arc::new(probe.clone())),
        Arc::clone(&input) as Arc<dyn GuestInputSource>,
        Arc::new(move |event| gev.lock().unwrap().push(event)),
    );
    guest
        .join(DuoGuestStartConfig {
            code_or_invite: invite,
            fallback_relay_url: String::new(),
            nickname: "Guest".into(),
            avatar: String::new(),
            controller_only: false,
        })
        .expect("guest joins");

    let can_control = |events: &Arc<Mutex<Vec<Value>>>| {
        events.lock().unwrap().iter().any(|e| {
            e["event"] == "status" && e["canControl"] == true && e["allowGuestKbMouse"] == true
        })
    };
    let start = Instant::now();
    while !can_control(&guest_events) {
        if start.elapsed() > Duration::from_secs(10) {
            for e in guest_events.lock().unwrap().iter() {
                eprintln!("GUEST {e}");
            }
            for e in host_events.lock().unwrap().iter() {
                eprintln!("HOST {e}");
            }
            panic!("timed out waiting for guest control with keyboard and mouse");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    wait_for(
        "replayed cursor on the guest",
        Duration::from_secs(5),
        || {
            guest_events
                .lock()
                .unwrap()
                .iter()
                .any(|e| e["event"] == "cursor" && e["data"] == "AAE=")
        },
    );

    wait_for("WebRTC data channel", Duration::from_secs(10), || {
        guest_events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e["transportPath"] == "p2p")
    });
    // Exercise both directions on the same WebRTC path used in desktop sessions.
    for (from_guest, data) in [
        (true, serde_json::json!({"op":"caps","canHold":true,"platform":"windows"})),
        (false, serde_json::json!({"op":"offer","handoffId":"test","roomCode":"DUOTST","sessionId":"fixture"})),
        (true, serde_json::json!({"op":"claiming","handoffId":"test"})),
        (true, serde_json::json!({"op":"failed","handoffId":"test","reason":"busy"})),
    ] {
        let wire = opennow_duo::handoff::wire_message(&data).unwrap();
        let events = if from_guest {
            assert!(guest.send_command(opennow_duo::guest::DuoGuestCommand::StreamHandoff(wire)));
            &host_events
        } else {
            assert!(host.send_command(DuoHostCommand::StreamHandoff(wire)));
            &guest_events
        };
        wait_for("WebRTC handoff", Duration::from_secs(3), || {
            events.lock().unwrap().iter().any(|e| {
                e["event"] == "stream-handoff" && e["data"] == data
            })
        });
    }
    #[cfg(target_os = "macos")]
    if adaptive {
        use opennow_duo::guest::DuoGuestCommand;
        use serde_json::json;
        let image = TestImage::new();
        assert!(host.send_command(DuoHostCommand::SetAdaptive(true)));
        let begin = Instant::now();
        let mut enqueue = Vec::new();
        let mut keys = Vec::new();
        let mut published = Vec::new();
        for tick in 0..1550u64 {
            std::thread::sleep(
                (begin + Duration::from_millis(tick * 20))
                    .saturating_duration_since(Instant::now()),
            );
            // Feed explicit delay reports on the real control channel. All other
            // telemetry, including the receive windows driving recovery, is live.
            if [145, 150, 175, 180].contains(&tick) {
                let excess = if tick == 150 || tick == 180 { 0 } else { 220 };
                assert!(guest.send_command(DuoGuestCommand::StreamHandoff(
                    json!({"type":"congestion","excessMs":excess})
                )));
            }
            published.push(Instant::now());
            publish(true, tick);
            publish(false, tick);
            let t = Instant::now();
            unsafe { opennow_duo::encoder::submit(image.0, (tick + 50) * 20_000_000) };
            enqueue.push(t.elapsed().as_nanos());
            if tick % 10 == 5 {
                keys.push(Instant::now());
                input.push(CapturedInput::Key {
                    virtual_key: 65,
                    modifiers: 0,
                    pressed: true,
                });
            }
            if tick % 10 == 6 {
                input.push(CapturedInput::Key {
                    virtual_key: 65,
                    modifiers: 0,
                    pressed: false,
                });
            }
        }
        std::thread::sleep(Duration::from_millis(100));
        // Disconnection can enqueue a new "waiting" state. Check recovery
        // while the session is still live, independently of teardown order.
        let ev = host_events.lock().unwrap().clone();
        let received = guest_events.lock().unwrap().clone();
        guest.stop();
        host.stop();
        let states = ev
            .iter()
            .filter(|h| h["event"] == "adaptive")
            .collect::<Vec<_>>();
        for h in &states {
            println!("STATE={h}")
        }
        let frames = probe.0.lock().unwrap();
        let keys_received = delivered
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(t, i)| {
                matches!(i, CapturedInput::Key { pressed: true, .. }).then_some(*t)
            })
            .collect::<Vec<_>>();
        println!(
            "keys={} audio={} video={}",
            keys_received.len(),
            frames
                .iter()
                .filter(|(_, f)| matches!(f.codec, MediaCodec::Opus { .. }))
                .count(),
            frames
                .iter()
                .filter(|(_, f)| matches!(f.codec, MediaCodec::H264))
                .count()
        );
        for h in received.iter().filter(|e| e["event"] == "health") {
            println!("HEALTH={h}")
        }
        let quality = received
            .iter()
            .filter(|e| e["event"] == "quality")
            .collect::<Vec<_>>();
        for event in &quality {
            println!("QUALITY={event}");
        }
        assert!(quality.iter().any(|e| {
            e["adapted"] == true
                && e["kbps"]
                    .as_u64()
                    .is_some_and(|n| (1500..=6000).contains(&n))
        }));
        assert!(
            quality
                .last()
                .is_some_and(|e| e["adapted"] == false && e["kbps"] == 0)
        );
        // SPS changes at both boundaries require a fresh H.264 runtime.
        let starts = received
            .iter()
            .filter(|e| e["event"] == "media-ready")
            .count();
        println!("MEDIA_STARTS={starts}");
        assert_eq!(starts, 3);
        assert!(states.iter().any(|h| h["state"] == "adapted"));
        assert!(states.last().is_some_and(|h| h["state"] == "monitoring"));
        assert_eq!(keys_received.len(), keys.len());
        for (label, range) in [
            ("original", 10..140),
            ("adapted", 250..1100),
            ("recovered", 1400..1530),
        ] {
            let mut v = Vec::new();
            let mut a = Vec::new();
            let mut key = Vec::new();
            for (t, f) in frames.iter() {
                let video = matches!(f.codec, MediaCodec::H264);
                let tick = (f.timestamp / if video { 1800 } else { 960 }) as usize;
                if range.contains(&tick) {
                    let delta = t
                        .checked_duration_since(published[tick])
                        .unwrap()
                        .as_micros();
                    if video { v.push(delta) } else { a.push(delta) }
                }
            }
            for (i, k) in keys.iter().enumerate() {
                if range.contains(&(i * 10 + 5)) {
                    key.push(keys_received[i].duration_since(*k).as_micros())
                }
            }
            assert!(v.len() > range.len() * 8 / 10 && a.len() > range.len() * 8 / 10);
            summarize(&format!("{label}_video"), v);
            summarize(&format!("{label}_audio"), a);
            summarize(&format!("{label}_input"), key);
            summarize(
                &format!("{label}_submit"),
                enqueue[range].iter().map(|n| n / 1000).collect(),
            );
        }
        let video = frames
            .iter()
            .filter(|(_, f)| matches!(f.codec, MediaCodec::H264))
            .collect::<Vec<_>>();
        assert!(
            video
                .windows(2)
                .all(|w| w[1].1.timestamp > w[0].1.timestamp)
        );
        assert!(video.iter().any(|(_, f)| !f.keyframe));
        assert!(video.last().unwrap().1.keyframe);
        return;
    }
    assert!(!adaptive);
    let start = Instant::now();
    let mut keys = Vec::new();
    let mut sent = [Vec::new(), Vec::new()];
    for tick in 0..340u64 {
        std::thread::sleep(
            (start + Duration::from_millis(tick * 20)).saturating_duration_since(Instant::now()),
        );
        sent[0].push(Instant::now());
        if !(125..135).contains(&tick) {
            publish(true, tick);
        }
        sent[1].push(Instant::now());
        if !(125..130).contains(&tick) {
            publish(false, tick);
        }
        if tick % 10 == 5 {
            let key = 0x41 + (tick / 10 % 26) as u16;
            keys.push((Instant::now(), key));
            input.push(CapturedInput::Key {
                virtual_key: key,
                modifiers: 0,
                pressed: true,
            });
            input.push(CapturedInput::MouseMove {
                delta_x: 12,
                delta_y: -7,
            });
        }
        if tick % 10 == 6 {
            input.push(CapturedInput::Key {
                virtual_key: keys.last().unwrap().1,
                modifiers: 0,
                pressed: false,
            });
        }
    }
    std::thread::sleep(Duration::from_millis(80));
    guest.stop();
    host.stop();
    let ev = guest_events.lock().unwrap();
    let health: Vec<_> = ev.iter().filter(|e| e["event"] == "health").collect();
    for h in &health {
        println!("HEALTH_JSON={h}");
    }
    let frames = probe.0.lock().unwrap();
    let events = delivered.lock().unwrap();
    let downs: Vec<_> = events
        .iter()
        .filter_map(|(t, i)| match i {
            CapturedInput::Key {
                virtual_key,
                pressed: true,
                ..
            } => Some((*t, *virtual_key)),
            _ => None,
        })
        .collect();
    let ups = events
        .iter()
        .filter(|(_, i)| matches!(i, CapturedInput::Key { pressed: false, .. }))
        .count();
    let moves = events
        .iter()
        .filter(|(_, i)| {
            matches!(
                i,
                CapturedInput::MouseMove {
                    delta_x: 12,
                    delta_y: -7
                }
            )
        })
        .count();
    println!(
        "frames={} down={} up={ups} mouse={moves}",
        frames.len(),
        downs.len()
    );
    assert_eq!(downs.len(), keys.len());
    assert_eq!(ups, keys.len());
    assert!(moves >= 30);
    summarize(
        "input",
        keys.iter()
            .zip(&downs)
            .map(|((sent, k), (got, key))| {
                assert_eq!(k, key);
                got.duration_since(*sent).as_micros()
            })
            .collect(),
    );
    // Press at source tick 125 should arrive before either lane resumes.
    assert!(downs[12].0 < sent[1][130]);
    println!(
        "gap_input={} us",
        downs[12].0.duration_since(keys[12].0).as_micros()
    );
    let mut paired = std::collections::BTreeMap::new();
    let mut skew = Vec::new();
    for video in [true, false] {
        let lane: Vec<_> = frames
            .iter()
            .filter(|(_, f)| matches!(f.codec, MediaCodec::H264) == video)
            .collect();
        let label = if video { "video" } else { "audio" };
        println!(
            "{label} n={} first={:?}",
            lane.len(),
            lane.first().map(|(_, f)| (f.timestamp, f.clock_rate_hz))
        );
        assert!(lane.len() > 300);
        let step = if video { 1800 } else { 960 };
        // RTP timestamps are rebased independently. Anchor both lanes to the
        // deliberate source gap, without assuming the first packet arrived.
        let resume = if video { 135u64 } else { 130 };
        let anchor = lane
            .windows(2)
            .max_by_key(|w| w[1].1.timestamp - w[0].1.timestamp)
            .unwrap();
        assert_eq!(
            (anchor[1].1.timestamp - anchor[0].1.timestamp) / step,
            resume - 124
        );
        let mut transit = Vec::new();
        for (t, f) in &lane {
            let tick = (f.timestamp / step + resume)
                .checked_sub(anchor[1].1.timestamp / step)
                .unwrap();
            assert!(!(125..resume).contains(&tick));
            let published = sent[usize::from(!video)][tick as usize];
            transit.push(t.checked_duration_since(published).unwrap().as_micros());
            assert_eq!(f.clock_rate_hz as u64, step * 50);
            assert!(!f.data.is_empty());
            assert_eq!(f.timestamp % step, 0);
            if video {
                paired.insert(tick, *t);
            } else if let Some(v) = paired.get(&tick) {
                skew.push((*t).max(*v).duration_since((*t).min(*v)).as_micros());
            }
        }
        summarize(&format!("{label}_tap_to_callback"), transit);
        let intervals = lane
            .windows(2)
            .map(|w| {
                assert!(w[1].1.timestamp > w[0].1.timestamp);
                w[1].0.duration_since(w[0].0).as_micros()
            })
            .collect::<Vec<_>>();
        summarize(label, intervals);
        assert!(
            lane.iter()
                .filter(|(t, _)| t.duration_since(start).as_secs_f64() > 4.5)
                .count()
                > 95
        );
    }
    assert!(skew.len() > 290);
    summarize("abs_av_arrival_delta", skew);
    assert!(
        health.iter().any(
            |h| h["videoGap"].as_u64().unwrap() >= 170 && h["audioGap"].as_u64().unwrap() >= 80
        )
    );
    let last = health.last().unwrap();
    for field in ["videoGap", "audioGap"] {
        assert!((1..100).contains(&last[field].as_u64().unwrap()));
    }
    assert!(health.iter().any(|h| h["inputBatch"].as_u64().unwrap() > 0));
}

#[cfg(target_os = "macos")]
struct TestImage(*mut std::ffi::c_void);
#[cfg(target_os = "macos")]
impl TestImage {
    fn new() -> Self {
        use std::ffi::c_void;
        unsafe extern "C" {
            fn CVPixelBufferCreate(
                a: *const c_void,
                w: usize,
                h: usize,
                fmt: u32,
                attrs: *const c_void,
                out: *mut *mut c_void,
            ) -> i32;
            fn CVPixelBufferLockBaseAddress(p: *mut c_void, flags: u64) -> i32;
            fn CVPixelBufferUnlockBaseAddress(p: *mut c_void, flags: u64) -> i32;
            fn CVPixelBufferGetBaseAddressOfPlane(p: *mut c_void, i: usize) -> *mut u8;
            fn CVPixelBufferGetBytesPerRowOfPlane(p: *mut c_void, i: usize) -> usize;
        }
        let mut p = std::ptr::null_mut();
        unsafe {
            assert_eq!(
                CVPixelBufferCreate(
                    std::ptr::null(),
                    1920,
                    1080,
                    u32::from_be_bytes(*b"420v"),
                    std::ptr::null(),
                    &mut p
                ),
                0
            );
            assert_eq!(CVPixelBufferLockBaseAddress(p, 0), 0);
            for i in 0..2 {
                std::ptr::write_bytes(
                    CVPixelBufferGetBaseAddressOfPlane(p, i),
                    if i == 0 { 16 } else { 128 },
                    CVPixelBufferGetBytesPerRowOfPlane(p, i) * (1080 >> i),
                );
            }
            assert_eq!(CVPixelBufferUnlockBaseAddress(p, 0), 0);
        }
        Self(p)
    }
}
#[cfg(target_os = "macos")]
impl Drop for TestImage {
    fn drop(&mut self) {
        unsafe extern "C" {
            fn CFRelease(p: *mut std::ffi::c_void);
        }
        unsafe { CFRelease(self.0) }
    }
}
