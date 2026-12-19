//! Host and guest talk over a real LAN socket (no relay, no video): the guest's keyboard and mouse
//! must reach the host's game input as a normal stream would send them, keys held past the
//! watchdog must stay down, and the host's game cursor must reach the guest.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use opennow_duo::guest::{DuoGuestCommand, DuoGuestStartConfig, ValkyrDuoGuestManager};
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
fn guest_keyboard_mouse_and_cursor_cross_a_real_duo_session() {
    let delivered: Arc<Mutex<Vec<CapturedInput>>> = Arc::default();
    let host_events: Arc<Mutex<Vec<Value>>> = Arc::default();
    let guest_events: Arc<Mutex<Vec<Value>>> = Arc::default();

    let sink = Arc::clone(&delivered);
    let hev = Arc::clone(&host_events);
    let mut host = ValkyrDuoHostManager::new(
        Arc::new(DuoInputArbiter::new()),
        Arc::new(move |input| sink.lock().unwrap().push(input)),
        Arc::new(move |event| hev.lock().unwrap().push(event)),
    );
    let started = host
        .start(DuoStartConfig {
            relay_url: "lan".into(),
            room_code: Some("KBMTST".into()),
            host_name: "Host".into(),
            host_avatar: String::new(),
            game_title: "Test".into(),
            host_char: String::new(),
            guest_char: String::new(),
            mode: DuoMode::CoPilot,
            video_mode: "controller_only".into(),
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
    let invite = format!("http://127.0.0.1:{port}/join/KBMTST");

    // The host gets a game cursor before the guest joins: it must be replayed on join.
    host.send_command(DuoHostCommand::Cursor("AAE=".into()));

    let input = Arc::new(Queue::default());
    let gev = Arc::clone(&guest_events);
    let mut guest = ValkyrDuoGuestManager::new(
        None,
        Arc::clone(&input) as Arc<dyn GuestInputSource>,
        Arc::new(move |event| gev.lock().unwrap().push(event)),
    );
    guest
        .join(DuoGuestStartConfig {
            code_or_invite: invite,
            fallback_relay_url: String::new(),
            nickname: "Guest".into(),
            avatar: String::new(),
            controller_only: true,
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

    // The host menu depends on receiving the desktop guest's capabilities.
    let caps = serde_json::json!({"op":"caps","canHold":true,"platform":"windows"});
    let wire = opennow_duo::handoff::wire_message(&caps).unwrap();
    assert!(guest.send_command(DuoGuestCommand::StreamHandoff(wire)));
    wait_for("desktop handoff capabilities", Duration::from_secs(3), || {
        host_events.lock().unwrap().iter().any(|e| {
            e["type"] == "valkyr-duo-event" && e["event"] == "stream-handoff" && e["data"] == caps
        })
    });

    // Press W and hold it longer than the 1.5 s watchdog, move/click/scroll meanwhile.
    input.push(CapturedInput::Key {
        virtual_key: 0x57,
        modifiers: 0,
        pressed: true,
    });
    input.push(CapturedInput::MouseMove {
        delta_x: 12,
        delta_y: -7,
    });
    input.push(CapturedInput::MouseButton {
        button: 4,
        pressed: true,
    });
    input.push(CapturedInput::MouseButton {
        button: 4,
        pressed: false,
    });
    input.push(CapturedInput::MouseWheel {
        delta_x: 0,
        delta_y: 120,
    });
    input.push(CapturedInput::MouseAbsolute {
        x: 100,
        y: 200,
        width: 1920,
        height: 1080,
    });
    std::thread::sleep(Duration::from_millis(2600));

    {
        let got = delivered.lock().unwrap();
        assert!(
            got.contains(&CapturedInput::Key {
                virtual_key: 0x57,
                modifiers: 0,
                pressed: true
            }),
            "{got:?}"
        );
        assert!(
            !got.contains(&CapturedInput::Key {
                virtual_key: 0x57,
                modifiers: 0,
                pressed: false
            }),
            "W was released while still held: {got:?}"
        );
        assert!(
            got.contains(&CapturedInput::MouseMove {
                delta_x: 12,
                delta_y: -7
            }),
            "{got:?}"
        );
        assert!(
            got.contains(&CapturedInput::MouseButton {
                button: 4,
                pressed: true
            }),
            "{got:?}"
        );
        assert!(
            got.contains(&CapturedInput::MouseButton {
                button: 4,
                pressed: false
            }),
            "{got:?}"
        );
        assert!(
            got.contains(&CapturedInput::MouseWheel {
                delta_x: 0,
                delta_y: 120
            }),
            "{got:?}"
        );
        assert!(
            got.contains(&CapturedInput::MouseAbsolute {
                x: 100,
                y: 200,
                width: 1920,
                height: 1080
            }),
            "{got:?}"
        );
    }

    // Live cursor updates reach the guest too.
    host.send_command(DuoHostCommand::Cursor("AAI=".into()));
    wait_for("live cursor on the guest", Duration::from_secs(5), || {
        guest_events
            .lock()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "cursor" && e["data"] == "AAI=")
    });

    // Releasing W reaches the game; the host turning keyboard/mouse off blocks new keys.
    input.push(CapturedInput::Key {
        virtual_key: 0x57,
        modifiers: 0,
        pressed: false,
    });
    wait_for("W release", Duration::from_secs(3), || {
        delivered.lock().unwrap().contains(&CapturedInput::Key {
            virtual_key: 0x57,
            modifiers: 0,
            pressed: false,
        })
    });
    host.send_command(DuoHostCommand::SetAllowGuestKbMouse(false));
    wait_for("guest sees permission off", Duration::from_secs(5), || {
        guest_events
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|e| e["event"] == "status")
            .is_some_and(|e| e["allowGuestKbMouse"] == false)
    });
    let before = delivered.lock().unwrap().len();
    input.push(CapturedInput::Key {
        virtual_key: 0x41,
        modifiers: 0,
        pressed: true,
    });
    std::thread::sleep(Duration::from_millis(400));
    assert!(
        !delivered.lock().unwrap()[before..].iter().any(|i| matches!(
            i,
            CapturedInput::Key {
                virtual_key: 0x41,
                ..
            }
        )),
        "key went through with keyboard/mouse off"
    );

    let deadline = std::time::Instant::now() + Duration::from_secs(4);
    loop {
        let found = guest_events
            .lock()
            .unwrap()
            .iter()
            .find(|event| event["event"] == "health")
            .cloned();
        if let Some(health) = found {
            let wire = serde_json::to_string(&health).unwrap();
            let parsed: Value = serde_json::from_str(&wire).unwrap();
            assert_eq!(parsed["type"], "valkyr-duo-guest-event");
            for key in ["videoGap", "audioGap", "inputBatch", "reports", "peak"] {
                assert!(parsed[key].is_u64(), "{key}: {wire}");
            }
            assert!(parsed["advise"].is_boolean());
            println!("HEALTH_JSON={wire}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "missing health event");
        std::thread::sleep(Duration::from_millis(20));
    }
    guest.stop();
    host.stop();
}
