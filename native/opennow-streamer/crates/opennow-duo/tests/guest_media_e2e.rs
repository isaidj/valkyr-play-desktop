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
