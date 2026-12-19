use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::DuoGamepadState;
pub use crate::media::{
    GuestInputSource, GuestMediaFeedback, GuestMediaRuntime, GuestMediaSession, GuestVideoCodec,
    GuestVideoFormat,
};
use opennow_media_types::{CapturedInput, EncodedFrame, MediaCodec};
use opennow_streamer_transport::valkyr_duo_rtc::{
    DUO_INPUT_STREAM_ID, DuoGuestRtcEvent, DuoMediaCodec, ValkyrDuoRtcGuest,
};
use serde_json::{Value, json};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use crate::host::{DuoEventCallback, build_relay_urls};
use crate::latency::{ArrivalDelayTracker, CongestionReport};
use crate::session_log::{DuoSessionLog, GUEST_STATS_MESSAGE_TYPE, MediaWindow, link_stats_json};

const GAMEPAD_KEEPALIVE_INTERVAL: Duration = Duration::from_millis(350);
const RTT_PING_INTERVAL: Duration = Duration::from_secs(2);
const LOOP_TICK_INTERVAL: Duration = Duration::from_millis(4);

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDuoInvite {
    pub relay_url: Option<String>,
    pub room_code: String,
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push(((h << 4) | l) as u8);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn clean_room_code(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase()
}

fn is_valid_room_code(code: &str) -> bool {
    (4..=12).contains(&code.len()) && code.chars().all(|c| c.is_ascii_alphanumeric())
}

fn strip_url_trailing_punct(token: &str) -> &str {
    token.trim_end_matches(|c: char| {
        matches!(c, '.' | ',' | ';' | ')' | ']' | '>' | '"' | '\'' | '!')
    })
}

fn extract_origin_and_code_from_url(url: &str) -> Option<ParsedDuoInvite> {
    let clean = strip_url_trailing_punct(url.trim());
    let lower = clean.to_ascii_lowercase();

    // Deep links: valkyrplay://duo/CODE?relay=... or opennow://duo/CODE?relay=...
    if lower.starts_with("valkyrplay://") || lower.starts_with("opennow://") {
        let after_scheme = clean.split_once("://")?.1;
        let (path_part, query_part) = after_scheme
            .split_once('?')
            .map_or((after_scheme, ""), |(p, q)| (p, q));
        let segments: Vec<&str> = path_part.split('/').filter(|s| !s.is_empty()).collect();
        let code_raw = if segments.len() >= 2 && segments[0].eq_ignore_ascii_case("duo") {
            segments[1]
        } else {
            *segments.last()?
        };
        let room_code = clean_room_code(code_raw);
        if !is_valid_room_code(&room_code) {
            return None;
        }
        let mut relay_url = None;
        for pair in query_part.split('&') {
            if let Some((k, v)) = pair.split_once('=')
                && (k.eq_ignore_ascii_case("relay") || k.eq_ignore_ascii_case("server"))
            {
                let decoded = percent_decode(v).trim().trim_end_matches('/').to_owned();
                if !decoded.is_empty() {
                    relay_url = Some(decoded);
                }
            }
        }
        return Some(ParsedDuoInvite {
            relay_url,
            room_code,
        });
    }

    // HTTP(S) / WS(S) invite URLs: https://host[:port]/join/CODE or /ws/CODE
    let scheme_end = clean.find("://")?;
    let scheme = &clean[..scheme_end];
    if !matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "ws" | "wss"
    ) {
        return None;
    }
    let after_scheme = &clean[scheme_end + 3..];
    let (authority, rest) = after_scheme
        .split_once('/')
        .map_or((after_scheme, ""), |(a, r)| (a, r));
    if authority.is_empty() {
        return None;
    }
    let normalized_scheme = match scheme.to_ascii_lowercase().as_str() {
        "ws" => "http",
        "wss" => "https",
        "http" => "http",
        _ => "https",
    };
    let origin = format!("{normalized_scheme}://{authority}");
    let path_only = rest.split(['?', '#']).next().unwrap_or("");
    let segments: Vec<&str> = path_only.split('/').filter(|s| !s.is_empty()).collect();
    if segments.len() >= 2
        && (segments[0].eq_ignore_ascii_case("join") || segments[0].eq_ignore_ascii_case("ws"))
    {
        let room_code = clean_room_code(segments[1]);
        if is_valid_room_code(&room_code) {
            return Some(ParsedDuoInvite {
                relay_url: Some(origin),
                room_code,
            });
        }
    }
    if let Some(last) = segments.last() {
        let room_code = clean_room_code(last);
        if is_valid_room_code(&room_code) {
            return Some(ParsedDuoInvite {
                relay_url: Some(origin),
                room_code,
            });
        }
    }
    None
}

/// Parses a raw 6-character code, an invite URL, a `valkyrplay://duo/...` deep link,
/// or an entire copied chat/WhatsApp invitation message into `(optional relay_url, room_code)`.
pub fn parse_duo_invite_or_code(raw: &str) -> Option<ParsedDuoInvite> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Scan all whitespace-delimited tokens for a URL / deep link first.
    for token in trimmed.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        if (lower.contains("https://")
            || lower.contains("http://")
            || lower.contains("wss://")
            || lower.contains("ws://")
            || lower.contains("valkyrplay://")
            || lower.contains("opennow://"))
            && let Some(start) = lower
                .find("https://")
                .or_else(|| lower.find("http://"))
                .or_else(|| lower.find("wss://"))
                .or_else(|| lower.find("ws://"))
                .or_else(|| lower.find("valkyrplay://"))
                .or_else(|| lower.find("opennow://"))
            && let Some(parsed) = extract_origin_and_code_from_url(&token[start..])
        {
            return Some(parsed);
        }
    }

    // 2. Check labeled code lines like "Código: VK492X" or "Sala: VK492X".
    for line in trimmed.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(idx) = lower.find(':') {
            let label = &lower[..idx];
            if label.contains("código")
                || label.contains("codigo")
                || label.contains("code")
                || label.contains("sala")
                || label.contains("room")
            {
                let candidate = clean_room_code(&line[idx + 1..]);
                if is_valid_room_code(&candidate) {
                    return Some(ParsedDuoInvite {
                        relay_url: None,
                        room_code: candidate,
                    });
                }
            }
        }
    }

    // 3. Direct single code (e.g., "VK492X" or "VK4-92X").
    let compact = clean_room_code(trimmed);
    if is_valid_room_code(&compact) {
        return Some(ParsedDuoInvite {
            relay_url: None,
            room_code: compact,
        });
    }

    None
}

fn is_local_or_lan_relay(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let without_scheme = lower
        .split_once("://")
        .map_or(lower.as_str(), |(_, rest)| rest);
    let host = without_scheme.split(['/', ':']).next().unwrap_or("");
    if host == "localhost" || host == "127.0.0.1" || host.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return ip.is_private() || ip.is_loopback() || ip.is_link_local();
    }
    false
}

#[derive(Debug, Clone)]
pub struct DuoGuestStartConfig {
    pub code_or_invite: String,
    pub fallback_relay_url: String,
    pub nickname: String,
    /// Profile picture id from the shared Duo avatar atlas; empty for none.
    pub avatar: String,
    pub controller_only: bool,
}

#[derive(Debug, Clone)]
pub enum DuoGuestCommand {
    Stop,
    RequestControl {
        message: String,
    },
    PanicHandoff {
        reason: String,
    },
    /// Dice command from the guest UI (`op` = request | throw | close), see [`crate::dice`].
    Dice(serde_json::Value),
    SendLaserPing {
        x: f64,
        y: f64,
        color: String,
        label: String,
    },
    /// Stream handoff message for the host, see [`crate::handoff`].
    StreamHandoff(serde_json::Value),
}

pub struct ValkyrDuoGuestManager {
    media_runtime: Option<Arc<dyn GuestMediaRuntime>>,
    captured_input: Arc<dyn GuestInputSource>,
    emit_event: DuoEventCallback,
    cmd_tx: Option<Sender<DuoGuestCommand>>,
    worker: Option<JoinHandle<()>>,
}

impl ValkyrDuoGuestManager {
    pub fn new(
        media_runtime: Option<Arc<dyn GuestMediaRuntime>>,
        captured_input: Arc<dyn GuestInputSource>,
        emit_event: DuoEventCallback,
    ) -> Self {
        Self {
            media_runtime,
            captured_input,
            emit_event,
            cmd_tx: None,
            worker: None,
        }
    }

    pub fn join(&mut self, config: DuoGuestStartConfig) -> Result<Value, String> {
        self.stop();

        let parsed = parse_duo_invite_or_code(&config.code_or_invite).ok_or_else(|| {
            "Ingresa un código de sala válido (ej. VK492X) o pega un enlace de invitación."
                .to_owned()
        })?;

        let relay_url = parsed
            .relay_url
            .filter(|u| !u.trim().is_empty())
            .or_else(|| {
                let fb = config.fallback_relay_url.trim();
                (!fb.is_empty()).then(|| fb.to_owned())
            })
            .ok_or_else(|| {
                "Pega el enlace completo de invitación la primera vez para guardar el servidor automáticamente."
                    .to_owned()
            })?;

        let room_code = parsed.room_code;
        let nickname = if config.nickname.trim().is_empty() {
            "Invitado".to_owned()
        } else {
            config.nickname.trim().to_owned()
        };
        let (ws_url, invite_url) = build_relay_urls(&relay_url, &room_code);
        let is_lan = is_local_or_lan_relay(&relay_url);

        let (tx, rx) = channel();
        let media_runtime = self.media_runtime.clone();
        let captured_input = Arc::clone(&self.captured_input);
        let emit_event = Arc::clone(&self.emit_event);
        let worker_room = room_code.clone();
        let worker_relay = relay_url.clone();
        let worker_ws = ws_url.clone();
        let worker_nick = nickname.clone();
        let worker_avatar = crate::host::sanitize_avatar_id(&config.avatar);
        let controller_only = config.controller_only;

        let worker = thread::Builder::new()
            .name("valkyr-duo-guest".to_owned())
            .spawn(move || {
                run_duo_guest_loop(
                    worker_room,
                    worker_relay,
                    worker_ws,
                    worker_nick,
                    worker_avatar,
                    controller_only,
                    is_lan,
                    rx,
                    media_runtime,
                    captured_input,
                    emit_event,
                );
            })
            .map_err(|e| format!("failed to spawn Valkyr Duo guest worker: {e}"))?;

        self.cmd_tx = Some(tx);
        self.worker = Some(worker);

        Ok(json!({
            "roomCode": room_code,
            "relayUrl": relay_url,
            "inviteUrl": invite_url,
            "controllerOnly": controller_only,
        }))
    }

    pub fn send_command(&self, cmd: DuoGuestCommand) -> bool {
        self.cmd_tx.as_ref().is_some_and(|tx| tx.send(cmd).is_ok())
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(DuoGuestCommand::Stop);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ValkyrDuoGuestManager {
    fn drop(&mut self) {
        self.stop();
    }
}

struct GuestDuoState {
    host_connected: bool,
    mode: String,
    turn: String,
    host_name: String,
    host_avatar: String,
    guest_name: String,
    host_char: String,
    guest_char: String,
    game_title: String,
    video_mode: String,
    allow_guest_kb_mouse: bool,
    local_controller_only: bool,
    has_video: bool,
    rtt_ms: Option<u64>,
}

impl GuestDuoState {
    fn new(nickname: String, local_controller_only: bool) -> Self {
        Self {
            host_connected: false,
            mode: "relay".to_owned(),
            turn: "host".to_owned(),
            host_name: "Anfitrión".to_owned(),
            host_avatar: String::new(),
            guest_name: nickname,
            host_char: String::new(),
            guest_char: String::new(),
            game_title: String::new(),
            video_mode: if local_controller_only {
                "controller_only".to_owned()
            } else {
                "webrtc".to_owned()
            },
            allow_guest_kb_mouse: false,
            local_controller_only,
            has_video: false,
            rtt_ms: None,
        }
    }

    fn effective_controller_only(&self) -> bool {
        self.local_controller_only || self.video_mode == "controller_only"
    }

    fn can_control(&self) -> bool {
        if !self.host_connected {
            return false;
        }
        self.mode == "copilot" || self.mode == "player2" || self.turn == "guest"
    }
}

fn send_ws_json(ws: &mut WebSocket<MaybeTlsStream<TcpStream>>, payload: &Value) {
    let _ = ws.send(Message::Text(payload.to_string().into()));
}

static GAMEPAD_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn send_guest_control(
    ws: &mut WebSocket<MaybeTlsStream<TcpStream>>,
    rtc_guest: &mut Option<ValkyrDuoRtcGuest>,
    payload: &Value,
) {
    let kind = payload.get("type").and_then(Value::as_str).unwrap_or("");
    // Full gamepad states and relative mouse moves are superseded by the next message, so they use the
    // unordered input channel; key/button events stay reliable so a lost release can't stick a key.
    // A neutral pad (everything released) goes reliable too: if it were lost the last press would stick.
    let neutral_pad = kind == "gamepad"
        && ["buttons", "lt", "rt", "lx", "ly", "rx", "ry"]
            .iter()
            .all(|k| payload.get(*k).and_then(Value::as_i64).unwrap_or(0) == 0);
    let continuous =
        matches!(kind, "gamepad" | "mouse_rel" | "mouse_abs" | "kbm_hold") && !neutral_pad;
    let mut payload = payload.clone();
    if kind == "gamepad" {
        payload["seq"] = json!(GAMEPAD_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1);
    }
    let text = payload.to_string();
    if let Some(rtc) = rtc_guest.as_mut()
        && (if continuous {
            rtc.send_input(&text)
        } else {
            rtc.send_text(&text)
        })
    {
        return;
    }
    let _ = ws.send(Message::Text(text.into()));
}

fn set_ws_nonblocking(ws: &mut WebSocket<MaybeTlsStream<TcpStream>>) {
    match ws.get_mut() {
        MaybeTlsStream::Plain(stream) => {
            let _ = stream.set_nonblocking(true);
            let _ = stream.set_nodelay(true);
        }
        MaybeTlsStream::Rustls(tls) => {
            let _ = tls.get_ref().set_nonblocking(true);
            let _ = tls.get_ref().set_nodelay(true);
        }
        _ => {}
    }
}

fn poll_ws_incoming(ws: &mut WebSocket<MaybeTlsStream<TcpStream>>) -> (Vec<String>, bool) {
    let mut messages = Vec::new();
    let mut closed = false;
    loop {
        match ws.read() {
            Ok(Message::Text(txt)) => messages.push(txt.to_string()),
            Ok(Message::Ping(payload)) => {
                let _ = ws.send(Message::Pong(payload));
            }
            Ok(Message::Close(_)) => {
                closed = true;
                break;
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(ref e))
                if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut =>
            {
                break;
            }
            Err(_) => {
                closed = true;
                break;
            }
        }
    }
    (messages, closed)
}

fn duo_gamepad_to_json(pad: DuoGamepadState) -> Value {
    json!({
        "type": "gamepad",
        "buttons": pad.buttons,
        "lt": pad.left_trigger,
        "rt": pad.right_trigger,
        "lx": pad.left_stick_x,
        "ly": pad.left_stick_y,
        "rx": pad.right_stick_x,
        "ry": pad.right_stick_y,
    })
}

/// Keys and mouse buttons the guest has pressed and not yet released.
#[derive(Default)]
struct GuestHeldKbm {
    keys: std::collections::HashSet<u16>,
    buttons: std::collections::HashSet<u8>,
}

impl GuestHeldKbm {
    fn note(&mut self, input: &CapturedInput) {
        match *input {
            CapturedInput::Key {
                virtual_key,
                pressed,
                ..
            } => {
                if pressed {
                    self.keys.insert(virtual_key);
                } else {
                    self.keys.remove(&virtual_key);
                }
            }
            CapturedInput::MouseButton { button, pressed } => {
                if pressed {
                    self.buttons.insert(button);
                } else {
                    self.buttons.remove(&button);
                }
            }
            _ => {}
        }
    }

    fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.buttons.is_empty()
    }

    fn clear(&mut self) {
        self.keys.clear();
        self.buttons.clear();
    }
}

pub(crate) fn captured_input_to_duo_json(
    input: &CapturedInput,
    allow_kb_mouse: bool,
) -> Option<Value> {
    match *input {
        CapturedInput::Gamepad {
            buttons,
            left_trigger,
            right_trigger,
            left_stick_x,
            left_stick_y,
            right_stick_x,
            right_stick_y,
            ..
        } => Some(duo_gamepad_to_json(DuoGamepadState {
            buttons,
            left_trigger,
            right_trigger,
            left_stick_x,
            left_stick_y,
            right_stick_x,
            right_stick_y,
        })),
        CapturedInput::Key {
            virtual_key,
            modifiers,
            pressed,
        } if allow_kb_mouse => Some(json!({
            "type": "key",
            "vk": virtual_key,
            "mods": modifiers,
            "down": pressed,
        })),
        CapturedInput::MouseMove { delta_x, delta_y } if allow_kb_mouse => Some(json!({
            "type": "mouse_rel",
            "dx": delta_x,
            "dy": delta_y,
        })),
        CapturedInput::MouseAbsolute {
            x,
            y,
            width,
            height,
        } if allow_kb_mouse => Some(json!({
            "type": "mouse_abs",
            "x": x,
            "y": y,
            "w": width,
            "h": height,
        })),
        CapturedInput::MouseButton { button, pressed } if allow_kb_mouse => Some(json!({
            "type": "mouse_btn",
            "button": button,
            "down": pressed,
        })),
        CapturedInput::MouseWheel { delta_x, delta_y } if allow_kb_mouse => Some(json!({
            "type": "mouse_wheel",
            "dx": delta_x,
            "dy": delta_y,
        })),
        _ => None,
    }
}

fn emit_guest_status(
    emit_event: &DuoEventCallback,
    room_code: &str,
    relay_url: &str,
    active: bool,
    connecting: bool,
    state: &GuestDuoState,
    rtc_guest: &Option<ValkyrDuoRtcGuest>,
) {
    let transport_path = if rtc_guest
        .as_ref()
        .is_some_and(ValkyrDuoRtcGuest::is_data_channel_open)
    {
        "p2p"
    } else if rtc_guest
        .as_ref()
        .is_some_and(ValkyrDuoRtcGuest::is_ice_connected)
    {
        "webrtc"
    } else {
        "wss"
    };

    emit_event(json!({
        "type": "valkyr-duo-guest-event",
        "event": "status",
        "active": active,
        "connecting": connecting,
        "roomCode": room_code,
        "relayUrl": relay_url,
        "hostConnected": state.host_connected,
        "hostName": state.host_name,
        "hostAvatar": state.host_avatar,
        "guestName": state.guest_name,
        "mode": state.mode,
        "turn": state.turn,
        "hostChar": state.host_char,
        "guestChar": state.guest_char,
        "gameTitle": state.game_title,
        "videoMode": state.video_mode,
        "controllerOnly": state.effective_controller_only(),
        "allowGuestKbMouse": state.allow_guest_kb_mouse,
        "canControl": state.can_control(),
        "hasVideo": state.has_video,
        "transportPath": transport_path,
        "rttMs": state.rtt_ms,
    }));
}

#[allow(clippy::too_many_arguments)]
fn run_duo_guest_loop(
    room_code: String,
    relay_url: String,
    ws_url: String,
    nickname: String,
    avatar: String,
    controller_only: bool,
    is_lan: bool,
    commands: Receiver<DuoGuestCommand>,
    media_runtime: Option<Arc<dyn GuestMediaRuntime>>,
    captured_input: Arc<dyn GuestInputSource>,
    emit_event: DuoEventCallback,
) {
    let session_log = DuoSessionLog::open("guest");
    session_log.write(
        "guest-config",
        json!({
            "room": room_code,
            "relay": relay_url,
            "lan": is_lan,
            "controllerOnly": controller_only,
        }),
    );
    let emit_event = session_log.wrap_events(emit_event);
    let mut media_window = MediaWindow::default();
    let mut previous_media = [None::<Instant>; 2];
    let mut gaps = [0u128; 2];
    let mut max_input_batch = 0usize;
    let mut reports = 0usize;
    let mut advice_until = None::<Instant>;
    let mut max_excess_ms: i64 = 0;
    let mut last_stats_at = Instant::now();
    let mut state = GuestDuoState::new(nickname.clone(), controller_only);
    let mut rtc_guest: Option<ValkyrDuoRtcGuest> = None;

    emit_guest_status(
        &emit_event,
        &room_code,
        &relay_url,
        false,
        true,
        &state,
        &rtc_guest,
    );

    let (mut ws, _) = match tungstenite::connect(&ws_url) {
        Ok(pair) => pair,
        Err(err) => {
            emit_event(json!({
                "type": "valkyr-duo-guest-event",
                "event": "error",
                "message": format!("No se pudo conectar a la sala ({ws_url}): {err}"),
            }));
            emit_guest_status(
                &emit_event,
                &room_code,
                &relay_url,
                false,
                false,
                &state,
                &rtc_guest,
            );
            return;
        }
    };

    set_ws_nonblocking(&mut ws);

    send_ws_json(
        &mut ws,
        &json!({
            "type": "hello",
            "role": "guest",
            "name": nickname,
            "avatar": avatar,
            "platform": std::env::consts::OS,
            "controllerOnly": controller_only,
        }),
    );

    captured_input.clear();
    emit_guest_status(
        &emit_event,
        &room_code,
        &relay_url,
        true,
        false,
        &state,
        &rtc_guest,
    );

    let mut pending_ice: Vec<String> = Vec::new();
    let mut media_session: Option<Box<dyn GuestMediaSession>> = None;
    let mut media_codec_active: Option<GuestVideoCodec> = None;
    let mut last_sps: Option<Vec<u8>> = None;
    let mut media_format_active: Option<GuestVideoFormat> = None;
    let mut stream_format = GuestVideoFormat::default();
    let mut media_fb_rx: Option<Receiver<GuestMediaFeedback>> = None;

    let mut last_ping_at = Instant::now();
    let mut last_pad = DuoGamepadState::NEUTRAL;
    let mut last_pad_sent_at = Instant::now();
    let mut prev_can_control = state.can_control();
    // Keys and mouse buttons the guest holds down; while any is held a keep-alive tells the host
    // the guest is still there (otherwise its watchdog lets go of a key held longer than 1.5 s).
    let mut held_kbm = GuestHeldKbm::default();
    let mut last_kbm_hold_at = Instant::now();
    let mut delay_tracker = ArrivalDelayTracker::new();

    'main: loop {
        // 1. Drain local Qt/UI commands
        loop {
            match commands.try_recv() {
                Ok(DuoGuestCommand::Stop) => break 'main,
                Ok(DuoGuestCommand::RequestControl { message }) => {
                    send_guest_control(
                        &mut ws,
                        &mut rtc_guest,
                        &json!({
                            "type": "request_control",
                            "message": message,
                        }),
                    );
                }
                Ok(DuoGuestCommand::PanicHandoff { reason }) => {
                    // Immediately zero out sticks/buttons before handing back control
                    send_guest_control(
                        &mut ws,
                        &mut rtc_guest,
                        &duo_gamepad_to_json(DuoGamepadState::NEUTRAL),
                    );
                    last_pad = DuoGamepadState::NEUTRAL;
                    send_guest_control(
                        &mut ws,
                        &mut rtc_guest,
                        &json!({
                            "type": "panic_handoff",
                            "reason": reason,
                        }),
                    );
                }
                Ok(DuoGuestCommand::StreamHandoff(payload)) => {
                    send_guest_control(&mut ws, &mut rtc_guest, &payload);
                }
                Ok(DuoGuestCommand::Dice(raw)) => {
                    if let Some(msg) = crate::dice::guest_command_message(&raw) {
                        send_guest_control(&mut ws, &mut rtc_guest, &msg);
                    }
                }
                Ok(DuoGuestCommand::SendLaserPing { x, y, color, label }) => {
                    send_guest_control(
                        &mut ws,
                        &mut rtc_guest,
                        &json!({
                            "type": "laser_ping",
                            "x": x.clamp(0.0, 1.0),
                            "y": y.clamp(0.0, 1.0),
                            "sender": "guest",
                            "color": color,
                            "label": if label.is_empty() { state.guest_name.as_str() } else { label.as_str() },
                        }),
                    );
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break 'main,
            }
        }

        // 2. Poll Signaling WebSocket
        let (ws_messages, ws_closed) = poll_ws_incoming(&mut ws);
        if ws_closed {
            emit_event(json!({
                "type": "valkyr-duo-guest-event",
                "event": "error",
                "message": "Se perdió la conexión con la sala de Valkyr Duo.",
            }));
            break 'main;
        }

        for raw in ws_messages {
            let Ok(msg) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            handle_host_message(
                &msg,
                &room_code,
                &relay_url,
                is_lan,
                &mut ws,
                &mut rtc_guest,
                &mut pending_ice,
                &mut state,
                &mut media_session,
                &mut media_codec_active,
                &mut media_fb_rx,
                &emit_event,
            );
        }

        // 3. Drive str0m WebRTC Guest peer (UDP packets, DataChannel, H264/H265/AV1 + Opus media)
        let mut dc_messages = Vec::new();
        let mut status_dirty = false;
        let mut need_keyframe_ws = false;
        let mut congestion_reports: Vec<CongestionReport> = Vec::new();

        if let Some(rtc) = rtc_guest.as_mut() {
            for ev in rtc.poll() {
                match ev {
                    DuoGuestRtcEvent::IceConnected | DuoGuestRtcEvent::DataChannelOpen => {
                        delay_tracker.reset();
                        status_dirty = true;
                        need_keyframe_ws = true;
                        rtc.request_keyframe();
                    }
                    DuoGuestRtcEvent::IceDisconnected => {
                        status_dirty = true;
                    }
                    DuoGuestRtcEvent::DataChannelMessage(txt) => {
                        dc_messages.push(txt);
                    }
                    DuoGuestRtcEvent::MediaFrame(frame) => {
                        if state.effective_controller_only() {
                            continue;
                        }
                        // Video and audio share the path, so both show a queue building up (and,
                        // while the host holds video back, audio shows it emptying).
                        if let Some(sent_at) = frame.sent_at
                            && let Some(report) =
                                delay_tracker.observe_instants(frame.received_at, sent_at)
                        {
                            congestion_reports.push(report);
                        }
                        let lane = usize::from(frame.codec == DuoMediaCodec::Opus);
                        let received = Instant::now();
                        if let Some(last) = previous_media[lane].replace(received) {
                            gaps[lane] = gaps[lane].max(received.duration_since(last).as_millis());
                        }
                        max_excess_ms = max_excess_ms.max(delay_tracker.excess_ms());
                        if frame.codec == DuoMediaCodec::Opus {
                            media_window.audio_frames += 1;
                        } else {
                            media_window.video(frame.data.len(), frame.keyframe);
                            if !frame.contiguous {
                                media_window.video_skipped += 1;
                            }
                        }
                        match frame.codec {
                            DuoMediaCodec::H264 | DuoMediaCodec::H265 | DuoMediaCodec::Av1 => {
                                let target_video_codec = match frame.codec {
                                    DuoMediaCodec::H264 => GuestVideoCodec::H264,
                                    DuoMediaCodec::H265 => GuestVideoCodec::H265,
                                    DuoMediaCodec::Av1 => GuestVideoCodec::Av1,
                                    DuoMediaCodec::Opus => unreachable!(),
                                };
                                // Keyframes carry the parameter sets: they say the stream's
                                // real bit depth, chroma and HDR.
                                if frame.keyframe
                                    && let Some(format) =
                                        crate::video_format::probe(target_video_codec, &frame.data)
                                {
                                    stream_format = format;
                                }
                                // A new SPS can change dimensions without changing bit depth.
                                let mut new_sps = false;
                                if frame.keyframe {
                                    if media_codec_active != Some(target_video_codec) {
                                        stream_format = crate::video_format::probe(
                                            target_video_codec,
                                            &frame.data,
                                        )
                                        .unwrap_or_default();
                                        last_sps = None;
                                    }
                                    if target_video_codec == GuestVideoCodec::H264
                                        && let Some(sps) =
                                            crate::video_format::nal_units(&frame.data).find(|n| {
                                                !n.is_empty() && n[0] & 31 == 7 && n.len() <= 4096
                                            })
                                    {
                                        new_sps = last_sps.as_deref().is_some_and(|old| old != sps);
                                        last_sps = Some(sps.to_vec());
                                    }
                                }
                                let format_changed = new_sps
                                    || media_format_active.is_some()
                                        && media_format_active != Some(stream_format)
                                        && frame.keyframe;
                                if media_codec_active != Some(target_video_codec) || format_changed
                                {
                                    if let Some(old) = media_session.take() {
                                        old.reconfigure();
                                    }
                                    media_codec_active = None;
                                    media_format_active = None;
                                    media_fb_rx = None;
                                    if let Some(runtime) = media_runtime.as_ref() {
                                        let (fb_tx, fb_rx) = channel();
                                        match runtime.start(
                                            target_video_codec,
                                            stream_format,
                                            fb_tx,
                                        ) {
                                            Ok(session) => {
                                                media_session = Some(session);
                                                media_codec_active = Some(target_video_codec);
                                                media_format_active = Some(stream_format);
                                                media_fb_rx = Some(fb_rx);
                                                emit_event(json!({
                                                    "type": "valkyr-duo-guest-event",
                                                    "event": "media-ready",
                                                    "codec": target_video_codec.label(),
                                                    "bitDepth": stream_format.bit_depth,
                                                    "hdr": stream_format.hdr_pq,
                                                    "fullRange": stream_format.full_range,
                                                    "yuv444": stream_format.yuv444,
                                                }));
                                            }
                                            Err(err) => {
                                                emit_event(json!({
                                                    "type": "valkyr-duo-guest-event",
                                                    "event": "banner",
                                                    "message": format!("Decodificador de video: {err}"),
                                                    "accent": "#F59E0B",
                                                }));
                                            }
                                        }
                                    }
                                }
                                if let Some(session) = media_session.as_ref() {
                                    let platform_codec = match frame.codec {
                                        DuoMediaCodec::H264 => MediaCodec::H264,
                                        DuoMediaCodec::H265 => MediaCodec::H265,
                                        DuoMediaCodec::Av1 => MediaCodec::Av1,
                                        DuoMediaCodec::Opus => unreachable!(),
                                    };
                                    session.push(EncodedFrame {
                                        mid: frame.mid,
                                        codec: platform_codec,
                                        data: frame.data,
                                        frame_index: None,
                                        timestamp: frame.timestamp,
                                        clock_rate_hz: frame.clock_rate_hz,
                                        keyframe: frame.keyframe,
                                        contiguous: frame.contiguous,
                                        ssrc: None,
                                    });
                                    if !state.has_video {
                                        state.has_video = true;
                                        status_dirty = true;
                                    }
                                }
                            }
                            DuoMediaCodec::Opus => {
                                if let Some(session) = media_session.as_ref() {
                                    session.push(EncodedFrame {
                                        mid: frame.mid,
                                        codec: MediaCodec::Opus {
                                            channels: frame.channels.max(1),
                                        },
                                        data: frame.data,
                                        frame_index: None,
                                        timestamp: frame.timestamp,
                                        clock_rate_hz: frame.clock_rate_hz,
                                        keyframe: true,
                                        // A gap lets the decoder conceal the lost audio (PLC)
                                        // instead of jumping straight to the next packet.
                                        contiguous: frame.contiguous,
                                        ssrc: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        for report in congestion_reports {
            reports += usize::from(matches!(report, CongestionReport::Congested(_)));
            send_guest_control(&mut ws, &mut rtc_guest, &report.to_json());
            emit_event(json!({
                "type": "valkyr-duo-guest-event",
                "event": "latency",
                "congested": matches!(report, CongestionReport::Congested(_)),
                "excessMs": report.excess_ms(),
            }));
        }

        let stats_now = Instant::now();
        if stats_now.duration_since(last_stats_at) >= Duration::from_secs(2) {
            let secs = stats_now.duration_since(last_stats_at).as_secs_f64();
            last_stats_at = stats_now;
            let mut sample = media_window.to_json(secs);
            if let Some(obj) = sample.as_object_mut() {
                obj.insert("excessMs".into(), json!(delay_tracker.excess_ms()));
                obj.insert("maxExcessMs".into(), json!(max_excess_ms));
                obj.insert("congested".into(), json!(delay_tracker.is_congested()));
                if let Some(rtc) = rtc_guest.as_ref() {
                    obj.insert("iceConnected".into(), json!(rtc.is_ice_connected()));
                    obj.insert("link".into(), link_stats_json(rtc.link_stats()));
                }
            }
            // Local telemetry only. Include an ongoing gap even if no frame arrived.
            for (i, last) in previous_media.iter().enumerate() {
                if let Some(last) = last {
                    gaps[i] = gaps[i].max(stats_now.duration_since(*last).as_millis());
                }
            }
            if reports >= 2 {
                advice_until = Some(stats_now + Duration::from_secs(20));
            }
            let health = json!({
                "type": "valkyr-duo-guest-event", "event": "health",
                "videoGap": gaps[0], "audioGap": gaps[1], "inputBatch": max_input_batch,
                "peak": max_excess_ms, "reports": reports,
                "advise": advice_until.is_some_and(|end| stats_now < end)
            });
            session_log.write("health", health.clone());
            emit_event(health);
            gaps = [0; 2];
            reports = 0;
            max_input_batch = 0;
            session_log.write("stats", sample.clone());
            // The host logs it too, so its file has both sides on one clock. Old hosts ignore it.
            if let Some(obj) = sample.as_object_mut() {
                obj.insert("type".into(), json!(GUEST_STATS_MESSAGE_TYPE));
                obj.insert("adaptiveH264".into(), json!(true));
                if let Some(stats) = media_session.as_ref().and_then(|s| s.decoder_stats()) {
                    obj.insert("android".into(), stats);
                }
                obj.insert(
                    "guestT".into(),
                    json!(
                        SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_millis() as u64)
                            .unwrap_or(0)
                    ),
                );
            }
            if let Some(rtc) = rtc_guest.as_mut()
                && rtc.is_data_channel_open()
            {
                rtc.send_text(&sample.to_string());
            }
            media_window = MediaWindow::default();
            max_excess_ms = 0;
        }

        if need_keyframe_ws {
            send_ws_json(&mut ws, &json!({ "type": "keyframe_request" }));
        }

        // Drain decoder feedback (keyframe requests / playback started)
        if let Some(fb_rx) = media_fb_rx.as_ref() {
            while let Ok(fb) = fb_rx.try_recv() {
                match fb {
                    GuestMediaFeedback::RequestKeyframe => {
                        if let Some(rtc) = rtc_guest.as_mut() {
                            rtc.request_keyframe();
                        }
                        send_ws_json(&mut ws, &json!({ "type": "keyframe_request" }));
                    }
                    GuestMediaFeedback::PlaybackStarted => {
                        if !state.has_video {
                            state.has_video = true;
                            status_dirty = true;
                        }
                    }
                }
            }
        }

        for txt in dc_messages {
            if let Ok(msg) = serde_json::from_str::<Value>(&txt) {
                handle_host_message(
                    &msg,
                    &room_code,
                    &relay_url,
                    is_lan,
                    &mut ws,
                    &mut rtc_guest,
                    &mut pending_ice,
                    &mut state,
                    &mut media_session,
                    &mut media_codec_active,
                    &mut media_fb_rx,
                    &emit_event,
                );
            }
        }

        if status_dirty {
            emit_guest_status(
                &emit_event,
                &room_code,
                &relay_url,
                true,
                false,
                &state,
                &rtc_guest,
            );
        }

        // 4. Drain native SDL3 / keyboard / mouse captured inputs and forward to Host
        let can_control = state.can_control();
        if prev_can_control && !can_control && !last_pad.is_neutral() {
            last_pad = DuoGamepadState::NEUTRAL;
            send_guest_control(
                &mut ws,
                &mut rtc_guest,
                &duo_gamepad_to_json(DuoGamepadState::NEUTRAL),
            );
        }
        prev_can_control = can_control;
        if !can_control || !state.allow_guest_kb_mouse {
            held_kbm.clear();
        }

        let mut mouse_dx: i32 = 0;
        let mut mouse_dy: i32 = 0;
        let mut latest_pad: Option<DuoGamepadState> = None;
        let mut latest_abs: Option<Value> = None;

        let mut input_batch = 0;
        while let Some(captured) = captured_input.take() {
            input_batch += 1;
            max_input_batch = max_input_batch.max(input_batch);
            if !can_control {
                continue;
            }
            match captured {
                CapturedInput::Gamepad {
                    buttons,
                    left_trigger,
                    right_trigger,
                    left_stick_x,
                    left_stick_y,
                    right_stick_x,
                    right_stick_y,
                    ..
                } => {
                    latest_pad = Some(DuoGamepadState {
                        buttons,
                        left_trigger,
                        right_trigger,
                        left_stick_x,
                        left_stick_y,
                        right_stick_x,
                        right_stick_y,
                    });
                }
                CapturedInput::MouseAbsolute { .. } => {
                    latest_abs = captured_input_to_duo_json(&captured, state.allow_guest_kb_mouse);
                }
                CapturedInput::MouseMove { delta_x, delta_y } => {
                    if state.allow_guest_kb_mouse {
                        mouse_dx += i32::from(delta_x);
                        mouse_dy += i32::from(delta_y);
                    }
                }
                other => {
                    if let Some(payload) =
                        captured_input_to_duo_json(&other, state.allow_guest_kb_mouse)
                    {
                        held_kbm.note(&other);
                        send_guest_control(&mut ws, &mut rtc_guest, &payload);
                    }
                }
            }
        }

        let now = Instant::now();
        if can_control {
            if let Some(abs) = latest_abs.take() {
                send_guest_control(&mut ws, &mut rtc_guest, &abs);
            }
            if mouse_dx != 0 || mouse_dy != 0 {
                let dx = mouse_dx.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
                let dy = mouse_dy.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
                send_guest_control(
                    &mut ws,
                    &mut rtc_guest,
                    &json!({ "type": "mouse_rel", "dx": dx, "dy": dy }),
                );
            }
            if let Some(pad) = latest_pad {
                if pad != last_pad
                    || now.duration_since(last_pad_sent_at) >= GAMEPAD_KEEPALIVE_INTERVAL
                {
                    last_pad = pad;
                    last_pad_sent_at = now;
                    send_guest_control(&mut ws, &mut rtc_guest, &duo_gamepad_to_json(pad));
                }
            } else if !last_pad.is_neutral()
                && now.duration_since(last_pad_sent_at) >= GAMEPAD_KEEPALIVE_INTERVAL
            {
                last_pad_sent_at = now;
                send_guest_control(&mut ws, &mut rtc_guest, &duo_gamepad_to_json(last_pad));
            }
        }

        if can_control
            && !held_kbm.is_empty()
            && now.duration_since(last_kbm_hold_at) >= GAMEPAD_KEEPALIVE_INTERVAL
        {
            last_kbm_hold_at = now;
            send_guest_control(&mut ws, &mut rtc_guest, &json!({ "type": "kbm_hold" }));
        }

        // 5. Periodic RTT ping
        if state.host_connected && now.duration_since(last_ping_at) >= RTT_PING_INTERVAL {
            last_ping_at = now;
            send_guest_control(
                &mut ws,
                &mut rtc_guest,
                &json!({ "type": "ping", "ts": now_epoch_ms() }),
            );
        }

        thread::sleep(LOOP_TICK_INTERVAL);
    }

    // Clean teardown: neutralize gamepad, stop native decoder, close WebSocket, notify UI
    if state.can_control() && !last_pad.is_neutral() {
        send_guest_control(
            &mut ws,
            &mut rtc_guest,
            &duo_gamepad_to_json(DuoGamepadState::NEUTRAL),
        );
    }
    if let Some(session) = media_session.take() {
        session.stop();
    }
    let _ = ws.close(None);
    state.host_connected = false;
    state.has_video = false;
    emit_guest_status(
        &emit_event,
        &room_code,
        &relay_url,
        false,
        false,
        &state,
        &None,
    );
    emit_event(json!({
        "type": "valkyr-duo-guest-event",
        "event": "stopped",
    }));
}

#[allow(clippy::too_many_arguments)]
fn handle_host_message(
    msg: &Value,
    room_code: &str,
    relay_url: &str,
    is_lan: bool,
    ws: &mut WebSocket<MaybeTlsStream<TcpStream>>,
    rtc_guest: &mut Option<ValkyrDuoRtcGuest>,
    pending_ice: &mut Vec<String>,
    state: &mut GuestDuoState,
    media_session: &mut Option<Box<dyn GuestMediaSession>>,
    media_codec_active: &mut Option<GuestVideoCodec>,
    media_fb_rx: &mut Option<Receiver<GuestMediaFeedback>>,
    emit_event: &DuoEventCallback,
) {
    let Some(kind) = msg.get("type").and_then(Value::as_str) else {
        return;
    };
    match kind {
        "room_ready" => {
            // TURN servers for when the direct path cannot open (used when answering the offer).
            if let Some(ice) = msg.get("iceServers") {
                opennow_streamer_transport::valkyr_duo_turn::set_announced_ice_servers(ice);
            }
            state.host_connected = msg
                .get("peerConnected")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if let Some(name) = msg.get("peerName").and_then(Value::as_str)
                && !name.trim().is_empty()
            {
                state.host_name = name.to_owned();
            }
            if let Some(id) = msg.get("peerAvatar").and_then(Value::as_str) {
                state.host_avatar = crate::host::sanitize_avatar_id(id);
            }
            if let Some(st) = msg.get("state") {
                apply_duo_state_fields(state, st);
            }
            emit_guest_status(
                emit_event, room_code, relay_url, true, false, state, rtc_guest,
            );
        }
        "peer_joined" => {
            if msg.get("role").and_then(Value::as_str) == Some("host") {
                state.host_connected = true;
                if let Some(name) = msg.get("name").and_then(Value::as_str)
                    && !name.trim().is_empty()
                {
                    state.host_name = name.to_owned();
                }
                if let Some(id) = msg.get("avatar").and_then(Value::as_str) {
                    state.host_avatar = crate::host::sanitize_avatar_id(id);
                }
                emit_event(json!({
                    "type": "valkyr-duo-guest-event",
                    "event": "banner",
                    "message": format!("{} está en línea", state.host_name),
                    "accent": "#10B981",
                }));
                emit_guest_status(
                    emit_event, room_code, relay_url, true, false, state, rtc_guest,
                );
            }
        }
        "peer_left" => {
            if msg.get("role").and_then(Value::as_str) == Some("host") {
                state.host_connected = false;
                state.has_video = false;
                *rtc_guest = None;
                pending_ice.clear();
                if let Some(session) = media_session.take() {
                    session.stop();
                }
                *media_codec_active = None;
                *media_fb_rx = None;
                emit_event(json!({
                    "type": "valkyr-duo-guest-event",
                    "event": "banner",
                    "message": "El anfitrión salió de la sala",
                    "accent": "#F59E0B",
                }));
                emit_guest_status(
                    emit_event, room_code, relay_url, true, false, state, rtc_guest,
                );
            }
        }
        "duo_state" => {
            let prev_mode = state.mode.clone();
            let prev_turn = state.turn.clone();
            let prev_video_mode = state.video_mode.clone();

            state.host_connected = true;
            apply_duo_state_fields(state, msg);

            if state.effective_controller_only() && prev_video_mode != "controller_only" {
                *rtc_guest = None;
                state.has_video = false;
                if let Some(session) = media_session.take() {
                    session.stop();
                }
                *media_codec_active = None;
                *media_fb_rx = None;
            }

            if prev_turn != state.turn && state.mode == "relay" {
                if state.turn == "guest" {
                    let who = if state.guest_char.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", state.guest_char)
                    };
                    emit_event(json!({
                        "type": "valkyr-duo-guest-event",
                        "event": "banner",
                        "message": format!("Es tu turno{who}"),
                        "accent": "#10B981",
                    }));
                } else {
                    let who = if state.host_char.is_empty() {
                        state.host_name.as_str()
                    } else {
                        state.host_char.as_str()
                    };
                    emit_event(json!({
                        "type": "valkyr-duo-guest-event",
                        "event": "banner",
                        "message": format!("Turno de {who}"),
                        "accent": "#F59E0B",
                    }));
                }
            } else if prev_mode != state.mode {
                let label = match state.mode.as_str() {
                    "copilot" => "Modo Copiloto activo",
                    "player2" => "Modo Jugador 2 activo",
                    _ => "Modo Relevo (Turnos)",
                };
                emit_event(json!({
                    "type": "valkyr-duo-guest-event",
                    "event": "banner",
                    "message": label,
                    "accent": "#8B5CF6",
                }));
            }

            emit_guest_status(
                emit_event, room_code, relay_url, true, false, state, rtc_guest,
            );
        }
        "sdp_offer" => {
            if state.effective_controller_only() {
                return;
            }
            let Some(sdp) = msg.get("sdp").and_then(Value::as_str) else {
                return;
            };
            match ValkyrDuoRtcGuest::accept_offer(sdp, !is_lan) {
                Ok((mut guest, answer_sdp)) => {
                    for cand in pending_ice.drain(..) {
                        guest.add_remote_candidate(&cand);
                    }
                    *rtc_guest = Some(guest);
                    send_ws_json(
                        ws,
                        &json!({
                            "type": "sdp_answer",
                            "sdp": answer_sdp,
                        }),
                    );
                }
                Err(err) => {
                    emit_event(json!({
                        "type": "valkyr-duo-guest-event",
                        "event": "banner",
                        "message": format!("WebRTC: {err} (usando WSS para mando)"),
                        "accent": "#F59E0B",
                    }));
                }
            }
        }
        "ice_candidate" => {
            if state.effective_controller_only() {
                return;
            }
            let Some(cand) = msg.get("candidate").and_then(Value::as_str) else {
                return;
            };
            if let Some(rtc) = rtc_guest.as_mut() {
                rtc.add_remote_candidate(cand);
            } else {
                pending_ice.push(cand.to_owned());
            }
        }
        crate::dice::DICE_MESSAGE_TYPE => {
            if let Some(ev) = crate::dice::guest_ui_event(msg) {
                emit_event(ev);
            }
        }
        "request_response" => {
            let accepted = msg
                .get("accepted")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            emit_event(json!({
                "type": "valkyr-duo-guest-event",
                "event": "request-response",
                "accepted": accepted,
            }));
        }
        "cursor" => {
            if let Some(data) = msg.get("data").and_then(Value::as_str) {
                emit_event(json!({
                    "type": "valkyr-duo-guest-event",
                    "event": "cursor",
                    "data": data,
                }));
            }
        }
        "laser_ping" => {
            let x = msg
                .get("x")
                .and_then(Value::as_f64)
                .unwrap_or(0.5)
                .clamp(0.0, 1.0);
            let y = msg
                .get("y")
                .and_then(Value::as_f64)
                .unwrap_or(0.5)
                .clamp(0.0, 1.0);
            let color = msg
                .get("color")
                .and_then(Value::as_str)
                .unwrap_or("#FF3B5C");
            let label = msg
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or(state.host_name.as_str());
            emit_event(json!({
                "type": "valkyr-duo-guest-event",
                "event": "laser-ping",
                "x": x,
                "y": y,
                "color": color,
                "label": label,
                "sender": "host",
            }));
        }
        crate::handoff::HANDOFF_MESSAGE_TYPE => {
            if let Some(ev) = crate::handoff::ui_event(msg, "valkyr-duo-guest-event") {
                emit_event(ev);
            }
        }
        "duo_quality" => {
            emit_event(json!({"type":"valkyr-duo-guest-event","event":"quality",
            "adapted":msg["state"]=="adapted","kbps":msg["kbps"].as_u64().unwrap_or(0).min(6000)}));
        }
        "host_caps" => {
            if msg.get("inputChannel").and_then(Value::as_u64)
                == Some(u64::from(DUO_INPUT_STREAM_ID))
                && let Some(rtc) = rtc_guest.as_mut()
            {
                rtc.confirm_input_channel();
            }
        }
        "ping" => {
            let ts = msg
                .get("ts")
                .and_then(Value::as_u64)
                .unwrap_or_else(now_epoch_ms);
            send_guest_control(ws, rtc_guest, &json!({ "type": "pong", "ts": ts }));
        }
        "pong" => {
            if let Some(ts) = msg.get("ts").and_then(Value::as_u64) {
                let elapsed = now_epoch_ms().saturating_sub(ts).max(1);
                state.rtt_ms = Some(elapsed);
                emit_event(json!({
                    "type": "valkyr-duo-guest-event",
                    "event": "rtt",
                    "rttMs": elapsed,
                }));
            }
        }
        _ => {}
    }
}

fn apply_duo_state_fields(state: &mut GuestDuoState, obj: &Value) {
    if let Some(v) = obj.get("mode").and_then(Value::as_str) {
        state.mode = v.to_owned();
    }
    if let Some(v) = obj.get("turn").and_then(Value::as_str) {
        state.turn = v.to_owned();
    }
    if let Some(v) = obj.get("hostName").and_then(Value::as_str)
        && !v.trim().is_empty()
    {
        state.host_name = v.to_owned();
    }
    if let Some(v) = obj.get("guestName").and_then(Value::as_str)
        && !v.trim().is_empty()
    {
        state.guest_name = v.to_owned();
    }
    if let Some(v) = obj.get("hostChar").and_then(Value::as_str) {
        state.host_char = v.to_owned();
    }
    if let Some(v) = obj.get("guestChar").and_then(Value::as_str) {
        state.guest_char = v.to_owned();
    }
    if let Some(v) = obj.get("gameTitle").and_then(Value::as_str) {
        state.game_title = v.to_owned();
    }
    if let Some(v) = obj.get("videoMode").and_then(Value::as_str) {
        state.video_mode = v.to_owned();
    }
    if let Some(v) = obj.get("allowGuestKbMouse").and_then(Value::as_bool) {
        state.allow_guest_kb_mouse = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_code_invite_url_deeplink_and_whatsapp_message() {
        assert_eq!(
            parse_duo_invite_or_code("vk4-92x"),
            Some(ParsedDuoInvite {
                relay_url: None,
                room_code: "VK492X".to_owned(),
            })
        );

        assert_eq!(
            parse_duo_invite_or_code("https://valkyr-duo.example.workers.dev/join/ab34cd"),
            Some(ParsedDuoInvite {
                relay_url: Some("https://valkyr-duo.example.workers.dev".to_owned()),
                room_code: "AB34CD".to_owned(),
            })
        );

        assert_eq!(
            parse_duo_invite_or_code(
                "valkyrplay://duo/ZX78QP?relay=https%3A%2F%2Fduo.valkyr.workers.dev"
            ),
            Some(ParsedDuoInvite {
                relay_url: Some("https://duo.valkyr.workers.dev".to_owned()),
                room_code: "ZX78QP".to_owned(),
            })
        );

        let whatsapp = "Únete a mi partida en Valkyr Duo (Detroit: Become Human)\nCódigo: K9M4TR\nEnlace: https://duo.valkyr.workers.dev/join/K9M4TR";
        assert_eq!(
            parse_duo_invite_or_code(whatsapp),
            Some(ParsedDuoInvite {
                relay_url: Some("https://duo.valkyr.workers.dev".to_owned()),
                room_code: "K9M4TR".to_owned(),
            })
        );

        let code_only_msg = "Te paso el código de Valkyr Duo\nCódigo: R5T8NM";
        assert_eq!(
            parse_duo_invite_or_code(code_only_msg),
            Some(ParsedDuoInvite {
                relay_url: None,
                room_code: "R5T8NM".to_owned(),
            })
        );
    }

    #[test]
    fn converts_captured_inputs_to_valkyr_duo_wire_json() {
        let pad = CapturedInput::Gamepad {
            controller_id: 0,
            bitmap: 1,
            buttons: 0x1000,
            left_trigger: 120,
            right_trigger: 255,
            left_stick_x: -12000,
            left_stick_y: 24000,
            right_stick_x: 500,
            right_stick_y: -800,
        };
        assert_eq!(
            captured_input_to_duo_json(&pad, false),
            Some(json!({
                "type": "gamepad",
                "buttons": 0x1000,
                "lt": 120,
                "rt": 255,
                "lx": -12000,
                "ly": 24000,
                "rx": 500,
                "ry": -800,
            }))
        );

        let key = CapturedInput::Key {
            virtual_key: 0x57,
            modifiers: 0,
            pressed: true,
        };
        assert_eq!(captured_input_to_duo_json(&key, false), None);
        assert_eq!(
            captured_input_to_duo_json(&key, true),
            Some(json!({
                "type": "key",
                "vk": 0x57,
                "mods": 0,
                "down": true,
            }))
        );
        let abs = CapturedInput::MouseAbsolute {
            x: 960,
            y: 540,
            width: 1920,
            height: 1080,
        };
        assert_eq!(captured_input_to_duo_json(&abs, false), None);
        assert_eq!(
            captured_input_to_duo_json(&abs, true),
            Some(json!({ "type": "mouse_abs", "x": 960, "y": 540, "w": 1920, "h": 1080 }))
        );
        let mut held = GuestHeldKbm::default();
        held.note(&key);
        held.note(&CapturedInput::MouseButton {
            button: 4,
            pressed: true,
        });
        assert!(!held.is_empty());
        held.note(&CapturedInput::Key {
            virtual_key: 0x57,
            modifiers: 0,
            pressed: false,
        });
        held.note(&CapturedInput::MouseButton {
            button: 4,
            pressed: false,
        });
        assert!(held.is_empty());
    }
}
