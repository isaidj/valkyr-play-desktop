use std::cell::RefCell;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::dice::{DICE_MESSAGE_TYPE, DiceEffects, DiceTable};
use crate::latency::{CONGESTION_MESSAGE_TYPE, CongestionDrain};
use crate::session_log::{DuoSessionLog, GUEST_STATS_MESSAGE_TYPE, MediaWindow, link_stats_json};
use crate::{
    DuoGamepadState, DuoInputArbiter, DuoMediaSubscription, DuoMode, DuoTurn, tap as duo_tap,
};
use opennow_media_types::{CapturedInput, MediaCodec};
use opennow_streamer_transport::valkyr_duo_rtc::{
    DUO_INPUT_STREAM_ID, DuoMediaCodec, DuoRtcEvent, ValkyrDuoRtcHost, discover_lan_ipv4,
};
use serde_json::{Value, json};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

const ROOM_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const EMBEDDED_WEB_HTML: &str = include_str!("../assets/valkyr-duo-web.html");
const DEFAULT_LAN_PORT: u16 = 47820;

pub fn generate_room_code() -> String {
    let mut bytes = [0u8; 6];
    let _ = getrandom::fill(&mut bytes);
    bytes
        .iter()
        .map(|b| ROOM_ALPHABET[(*b as usize) % ROOM_ALPHABET.len()] as char)
        .collect()
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Convert a user-configured relay URL (e.g. `https://valkyr-duo.workers.dev`)
/// into `(ws_url, invite_url)`.
pub fn build_relay_urls(relay_url: &str, room_code: &str) -> (String, String) {
    let trimmed = relay_url.trim().trim_end_matches('/');
    let (http_base, ws_base) = if let Some(rest) = trimmed.strip_prefix("https://") {
        (format!("https://{rest}"), format!("wss://{rest}"))
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        (format!("http://{rest}"), format!("ws://{rest}"))
    } else if let Some(rest) = trimmed.strip_prefix("wss://") {
        (format!("https://{rest}"), format!("wss://{rest}"))
    } else if let Some(rest) = trimmed.strip_prefix("ws://") {
        (format!("http://{rest}"), format!("ws://{rest}"))
    } else {
        (format!("https://{trimmed}"), format!("wss://{trimmed}"))
    };
    (
        format!("{ws_base}/ws/{room_code}"),
        format!("{http_base}/join/{room_code}"),
    )
}

pub fn generate_qr_rows(value: &str) -> Vec<String> {
    qrcode::QrCode::new(value.as_bytes())
        .map(|code| {
            let width = code.width();
            code.to_colors()
                .chunks(width)
                .map(|row| {
                    row.iter()
                        .map(|c| {
                            if matches!(c, qrcode::Color::Dark) {
                                '1'
                            } else {
                                '0'
                            }
                        })
                        .collect()
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct DuoStartConfig {
    pub relay_url: String,
    pub room_code: Option<String>,
    pub host_name: String,
    /// Profile picture id from the shared Duo avatar atlas (e.g. "zorro-2"); empty for none.
    pub host_avatar: String,
    pub game_title: String,
    pub host_char: String,
    pub guest_char: String,
    pub mode: DuoMode,
    pub video_mode: String,
    pub allow_guest_kb_mouse: bool,
}

/// Avatar ids are the wire protocol shared by every client: short, lowercase, `[a-z0-9-]`.
/// Anything else is dropped so a peer cannot inject arbitrary text into the UI.
pub fn sanitize_avatar_id(raw: &str) -> String {
    let id = raw.trim();
    if !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        id.to_owned()
    } else {
        String::new()
    }
}

fn avatar_field(msg: &Value, key: &str) -> String {
    msg.get(key)
        .and_then(Value::as_str)
        .map(sanitize_avatar_id)
        .unwrap_or_default()
}

#[derive(Debug, Clone)]
pub enum DuoHostCommand {
    Stop,
    SetMode(DuoMode),
    SetTurn(DuoTurn),
    SetCharacters {
        host_char: String,
        guest_char: String,
    },
    SetAllowGuestKbMouse(bool),
    /// The game's cursor as GFN sent it to the host (base64 of the cursor channel message), so the
    /// guest can draw it and switch between relative and absolute mouse like a normal stream.
    Cursor(String),
    #[cfg(target_os = "macos")]
    SetAdaptive(bool),
    SetVideoMode(String),
    RespondControlRequest {
        accepted: bool,
    },
    /// Dice round command from the host UI (`op` = open | throw | close), see [`crate::dice`].
    Dice(Value),
    SendLaserPing {
        x: f64,
        y: f64,
        color: String,
        label: String,
    },
    /// Stream handoff ("pasar la transmisión original"): a `stream_handoff` message for the guest,
    /// see [`crate::handoff`]. Sent as-is over the control channel.
    StreamHandoff(Value),
}

enum SignalingSocket {
    Client(WebSocket<MaybeTlsStream<TcpStream>>),
    LanServer {
        listener: TcpListener,
        guest_ws: Option<WebSocket<TcpStream>>,
    },
}

impl SignalingSocket {
    fn send_json(&mut self, value: &Value) {
        let text = value.to_string();
        match self {
            Self::Client(ws) => {
                let _ = ws.send(Message::Text(text.into()));
            }
            Self::LanServer { guest_ws, .. } => {
                if let Some(ws) = guest_ws.as_mut() {
                    let _ = ws.send(Message::Text(text.into()));
                }
            }
        }
    }

    fn set_nonblocking_socket(stream: &TcpStream) {
        let _ = stream.set_nonblocking(true);
        let _ = stream.set_nodelay(true);
    }

    fn poll_incoming(&mut self, room_code: &str) -> (Vec<String>, bool) {
        let mut messages = Vec::new();
        let mut peer_disconnected = false;

        match self {
            Self::Client(ws) => loop {
                match ws.read() {
                    Ok(Message::Text(txt)) => messages.push(txt.to_string()),
                    Ok(Message::Ping(payload)) => {
                        let _ = ws.send(Message::Pong(payload));
                    }
                    Ok(Message::Close(_)) => {
                        peer_disconnected = true;
                        break;
                    }
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(ref e))
                        if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut =>
                    {
                        break;
                    }
                    Err(_) => {
                        peer_disconnected = true;
                        break;
                    }
                }
            },
            Self::LanServer { listener, guest_ws } => {
                // Accept incoming HTTP (serves Web Guest HTML) or WebSocket (/ws/<CODE>) connections
                while let Ok((stream, _)) = listener.accept() {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let _ = stream.set_nodelay(true);
                    let mut peek_buf = [0u8; 512];
                    let n = stream.peek(&mut peek_buf).unwrap_or(0);
                    let head = std::str::from_utf8(&peek_buf[..n]).unwrap_or("");
                    let is_ws = head.lines().any(|line| {
                        line.to_ascii_lowercase().starts_with("upgrade:")
                            && line.to_ascii_lowercase().contains("websocket")
                    });

                    if is_ws {
                        if let Ok(ws) = tungstenite::accept(stream) {
                            Self::set_nonblocking_socket(ws.get_ref());
                            if let Some(mut old) = guest_ws.replace(ws) {
                                let _ = old.close(None);
                            }
                        }
                    } else {
                        serve_lan_http_response(stream, head, room_code);
                    }
                }

                if let Some(ws) = guest_ws.as_mut() {
                    loop {
                        match ws.read() {
                            Ok(Message::Text(txt)) => messages.push(txt.to_string()),
                            Ok(Message::Ping(payload)) => {
                                let _ = ws.send(Message::Pong(payload));
                            }
                            Ok(Message::Close(_)) => {
                                peer_disconnected = true;
                                break;
                            }
                            Ok(_) => {}
                            Err(tungstenite::Error::Io(ref e))
                                if e.kind() == ErrorKind::WouldBlock
                                    || e.kind() == ErrorKind::TimedOut =>
                            {
                                break;
                            }
                            Err(_) => {
                                peer_disconnected = true;
                                break;
                            }
                        }
                    }
                    if peer_disconnected {
                        *guest_ws = None;
                    }
                }
            }
        }
        (messages, peer_disconnected)
    }
}

fn serve_lan_http_response(mut stream: TcpStream, head: &str, room_code: &str) {
    let mut drain = [0u8; 2048];
    let _ = stream.read(&mut drain);
    let first_line = head.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("/");

    let (status, content_type, body): (&str, &str, String) = if path.starts_with("/api/health") {
        (
            "200 OK",
            "application/json; charset=utf-8",
            json!({ "ok": true, "service": "valkyr-duo-lan", "roomCode": room_code }).to_string(),
        )
    } else if path == "/" || path.starts_with("/join/") {
        (
            "200 OK",
            "text/html; charset=utf-8",
            EMBEDDED_WEB_HTML.to_owned(),
        )
    } else {
        (
            "404 Not Found",
            "text/plain; charset=utf-8",
            "Not Found".to_owned(),
        )
    };

    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

pub type DuoEventCallback = Arc<dyn Fn(Value) + Send + Sync + 'static>;
pub type DuoInputSubmitter = Arc<dyn Fn(CapturedInput) + Send + Sync + 'static>;

pub struct ValkyrDuoHostManager {
    arbiter: Arc<DuoInputArbiter>,
    submit_input: DuoInputSubmitter,
    emit_event: DuoEventCallback,
    cmd_tx: Option<Sender<DuoHostCommand>>,
    worker: Option<JoinHandle<()>>,
}

impl ValkyrDuoHostManager {
    pub fn new(
        arbiter: Arc<DuoInputArbiter>,
        submit_input: DuoInputSubmitter,
        emit_event: DuoEventCallback,
    ) -> Self {
        Self {
            arbiter,
            submit_input,
            emit_event,
            cmd_tx: None,
            worker: None,
        }
    }

    pub fn start(&mut self, config: DuoStartConfig) -> Result<Value, String> {
        self.stop();
        let room_code = config
            .room_code
            .clone()
            .filter(|c| c.len() >= 4)
            .unwrap_or_else(generate_room_code);

        let is_lan = config.relay_url.trim().is_empty()
            || config.relay_url.trim().eq_ignore_ascii_case("lan");

        let (mut signaling, invite_url, transport_mode) = if is_lan {
            let listener = TcpListener::bind(("0.0.0.0", DEFAULT_LAN_PORT))
                .or_else(|_| TcpListener::bind(("0.0.0.0", 0)))
                .map_err(|e| format!("failed to start Valkyr Duo LAN server: {e}"))?;
            let port = listener
                .local_addr()
                .map_err(|e| format!("failed to read LAN server port: {e}"))?
                .port();
            let _ = listener.set_nonblocking(true);
            let lan_ip = discover_lan_ipv4();
            let invite = format!("http://{lan_ip}:{port}/join/{room_code}");
            (
                SignalingSocket::LanServer {
                    listener,
                    guest_ws: None,
                },
                invite,
                "lan".to_owned(),
            )
        } else {
            let (ws_url, invite) = build_relay_urls(&config.relay_url, &room_code);
            let (mut ws, _) = tungstenite::connect(&ws_url)
                .map_err(|e| format!("failed to connect to Valkyr Duo relay {ws_url}: {e}"))?;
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
            ws.send(Message::Text(
                json!({
                    "type": "hello",
                    "role": "host",
                    "name": config.host_name,
                    "avatar": sanitize_avatar_id(&config.host_avatar),
                    "platform": std::env::consts::OS,
                    "game": config.game_title,
                })
                .to_string()
                .into(),
            ))
            .map_err(|e| format!("failed to register Valkyr Duo host: {e}"))?;
            (SignalingSocket::Client(ws), invite, "relay".to_owned())
        };

        self.arbiter
            .activate(config.mode, DuoTurn::Host, config.allow_guest_kb_mouse);

        let (tx, rx) = channel();
        let arbiter = Arc::clone(&self.arbiter);
        let submit_input = Arc::clone(&self.submit_input);
        let emit_event = Arc::clone(&self.emit_event);
        let room_code_worker = room_code.clone();
        let invite_url_worker = invite_url.clone();
        let transport_worker = transport_mode.clone();

        let worker = thread::Builder::new()
            .name("valkyr-duo-host".to_owned())
            .spawn(move || {
                run_duo_host_loop(
                    room_code_worker,
                    invite_url_worker,
                    transport_worker,
                    is_lan,
                    config,
                    &mut signaling,
                    rx,
                    arbiter,
                    submit_input,
                    emit_event,
                );
            })
            .map_err(|e| format!("failed to spawn Valkyr Duo worker: {e}"))?;

        self.cmd_tx = Some(tx);
        self.worker = Some(worker);

        let qr_rows = generate_qr_rows(&invite_url);
        Ok(json!({
            "roomCode": room_code,
            "inviteUrl": invite_url,
            "qrRows": qr_rows,
            "transportMode": transport_mode,
        }))
    }

    pub fn send_command(&self, cmd: DuoHostCommand) -> bool {
        self.cmd_tx.as_ref().is_some_and(|tx| tx.send(cmd).is_ok())
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(DuoHostCommand::Stop);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        for release in self.arbiter.deactivate() {
            (self.submit_input)(release);
        }
    }
}

impl Drop for ValkyrDuoHostManager {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_duo_host_loop(
    room_code: String,
    invite_url: String,
    transport_mode: String,
    is_lan: bool,
    config: DuoStartConfig,
    signaling: &mut SignalingSocket,
    commands: Receiver<DuoHostCommand>,
    arbiter: Arc<DuoInputArbiter>,
    submit_input: DuoInputSubmitter,
    emit_event: DuoEventCallback,
) {
    let session_log = DuoSessionLog::open("host");
    session_log.write(
        "host-config",
        json!({
            "room": room_code,
            "transport": transport_mode,
            "lan": is_lan,
            "game": config.game_title,
            "mode": format!("{:?}", config.mode),
        }),
    );
    let emit_event = session_log.wrap_events(emit_event);
    let mut media_window = MediaWindow::default();
    let mut last_stats_at = Instant::now();
    let media_sub = DuoMediaSubscription::subscribe();
    let mut mode = config.mode;
    let mut turn = DuoTurn::Host;
    let host_name = if config.host_name.trim().is_empty() {
        "Anfitrión".to_owned()
    } else {
        config.host_name
    };
    let mut guest_name = "Invitado".to_owned();
    let host_avatar = sanitize_avatar_id(&config.host_avatar);
    // Read by emit_status (a closure shared by every branch below), written when the guest joins.
    let guest_avatar = RefCell::new(String::new());
    let mut host_char = config.host_char;
    let mut guest_char = config.guest_char;
    let game_title = config.game_title;
    let mut video_mode = if config.video_mode == "controller_only" {
        "controller_only".to_owned()
    } else {
        "webrtc".to_owned()
    };
    let mut allow_guest_kb_mouse = config.allow_guest_kb_mouse;
    // Last cursor message from GFN, replayed to a guest that joins later.
    let mut last_cursor: Option<String> = None;
    let mut guest_connected = false;
    let mut rtt_ms: Option<u64> = None;
    let mut rtc_host: Option<ValkyrDuoRtcHost> = None;

    let build_state_msg = |mode: DuoMode,
                           turn: DuoTurn,
                           host_name: &str,
                           guest_name: &str,
                           host_char: &str,
                           guest_char: &str,
                           game_title: &str,
                           video_mode: &str,
                           allow_kb: bool| {
        json!({
            "type": "duo_state",
            "version": 1,
            "mode": mode.as_str(),
            "turn": turn.as_str(),
            "hostName": host_name,
            "guestName": guest_name,
            "hostChar": host_char,
            "guestChar": guest_char,
            "gameTitle": game_title,
            "videoMode": video_mode,
            "allowGuestKbMouse": allow_kb,
        })
    };

    let emit_status = |emit: &DuoEventCallback,
                       active: bool,
                       guest_connected: bool,
                       guest_name: &str,
                       mode: DuoMode,
                       turn: DuoTurn,
                       host_char: &str,
                       guest_char: &str,
                       video_mode: &str,
                       allow_kb: bool,
                       rtt_ms: Option<u64>,
                       p2p_open: bool| {
        emit(json!({
            "type": "valkyr-duo-event",
            "event": "status",
            "active": active,
            "roomCode": room_code,
            "inviteUrl": invite_url,
            "transportMode": transport_mode,
            "transportPath": if p2p_open { "p2p" } else { transport_mode.as_str() },
            "guestConnected": guest_connected,
            "guestName": guest_name,
            "guestAvatar": guest_avatar.borrow().as_str(),
            "mode": mode.as_str(),
            "turn": turn.as_str(),
            "hostChar": host_char,
            "guestChar": guest_char,
            "videoMode": video_mode,
            "allowGuestKbMouse": allow_kb,
            "rttMs": rtt_ms,
        }));
    };

    emit_status(
        &emit_event,
        true,
        guest_connected,
        &guest_name,
        mode,
        turn,
        &host_char,
        &guest_char,
        &video_mode,
        allow_guest_kb_mouse,
        rtt_ms,
        false,
    );

    let mut last_ping_at = Instant::now();
    let mut last_watchdog_at = Instant::now();
    let mut keyframe_gate = KeyframeGate::new();
    let mut congestion = CongestionDrain::new();
    #[cfg(target_os = "macos")]
    let mut auto = crate::adaptive::Auto::default();
    let mut last_gamepad_seq: Option<u64> = None;
    let mut dice = DiceTable::new();
    // A dice result hands the turn through the same path as a UI "set-turn".
    let mut pending_turn: Option<DuoTurn> = None;

    'main: loop {
        // 1. Handle local Qt/Host commands
        loop {
            let next = match pending_turn.take() {
                Some(t) => Ok(DuoHostCommand::SetTurn(t)),
                None => commands.try_recv(),
            };
            match next {
                Ok(DuoHostCommand::Dice(raw)) => {
                    let fx = if guest_connected {
                        dice.on_host_command(&raw, mode)
                    } else {
                        dice.reset()
                    };
                    apply_dice_effects(
                        fx,
                        signaling,
                        &mut rtc_host,
                        &emit_event,
                        &mut pending_turn,
                    );
                }
                #[cfg(target_os = "macos")]
                Ok(DuoHostCommand::SetAdaptive(on)) => auto.enable(on),
                Ok(DuoHostCommand::Stop) => break 'main,
                Ok(DuoHostCommand::SetMode(new_mode)) => {
                    mode = new_mode;
                    for rel in arbiter.set_mode(mode) {
                        submit_input(rel);
                    }
                    let msg = build_state_msg(
                        mode,
                        turn,
                        &host_name,
                        &guest_name,
                        &host_char,
                        &guest_char,
                        &game_title,
                        &video_mode,
                        allow_guest_kb_mouse,
                    );
                    send_duo_control(signaling, &mut rtc_host, &msg);
                    emit_status(
                        &emit_event,
                        true,
                        guest_connected,
                        &guest_name,
                        mode,
                        turn,
                        &host_char,
                        &guest_char,
                        &video_mode,
                        allow_guest_kb_mouse,
                        rtt_ms,
                        rtc_host.as_ref().is_some_and(|r| r.is_data_channel_open()),
                    );
                }
                Ok(DuoHostCommand::SetTurn(new_turn)) => {
                    turn = new_turn;
                    for rel in arbiter.set_turn(turn) {
                        submit_input(rel);
                    }
                    let msg = build_state_msg(
                        mode,
                        turn,
                        &host_name,
                        &guest_name,
                        &host_char,
                        &guest_char,
                        &game_title,
                        &video_mode,
                        allow_guest_kb_mouse,
                    );
                    send_duo_control(signaling, &mut rtc_host, &msg);
                    emit_status(
                        &emit_event,
                        true,
                        guest_connected,
                        &guest_name,
                        mode,
                        turn,
                        &host_char,
                        &guest_char,
                        &video_mode,
                        allow_guest_kb_mouse,
                        rtt_ms,
                        rtc_host.as_ref().is_some_and(|r| r.is_data_channel_open()),
                    );
                }
                Ok(DuoHostCommand::SetCharacters {
                    host_char: hc,
                    guest_char: gc,
                }) => {
                    host_char = hc;
                    guest_char = gc;
                    let msg = build_state_msg(
                        mode,
                        turn,
                        &host_name,
                        &guest_name,
                        &host_char,
                        &guest_char,
                        &game_title,
                        &video_mode,
                        allow_guest_kb_mouse,
                    );
                    send_duo_control(signaling, &mut rtc_host, &msg);
                    emit_status(
                        &emit_event,
                        true,
                        guest_connected,
                        &guest_name,
                        mode,
                        turn,
                        &host_char,
                        &guest_char,
                        &video_mode,
                        allow_guest_kb_mouse,
                        rtt_ms,
                        rtc_host.as_ref().is_some_and(|r| r.is_data_channel_open()),
                    );
                }
                Ok(DuoHostCommand::SetAllowGuestKbMouse(allow)) => {
                    allow_guest_kb_mouse = allow;
                    for rel in arbiter.set_allow_guest_kb_mouse(allow) {
                        submit_input(rel);
                    }
                    let msg = build_state_msg(
                        mode,
                        turn,
                        &host_name,
                        &guest_name,
                        &host_char,
                        &guest_char,
                        &game_title,
                        &video_mode,
                        allow_guest_kb_mouse,
                    );
                    send_duo_control(signaling, &mut rtc_host, &msg);
                    emit_status(
                        &emit_event,
                        true,
                        guest_connected,
                        &guest_name,
                        mode,
                        turn,
                        &host_char,
                        &guest_char,
                        &video_mode,
                        allow_guest_kb_mouse,
                        rtt_ms,
                        rtc_host.as_ref().is_some_and(|r| r.is_data_channel_open()),
                    );
                }
                Ok(DuoHostCommand::SetVideoMode(vm)) => {
                    video_mode = if vm == "controller_only" {
                        "controller_only".to_owned()
                    } else {
                        "webrtc".to_owned()
                    };
                    if video_mode == "controller_only" {
                        #[cfg(target_os = "macos")]
                        auto.reset();
                        congestion.reset();
                        rtc_host = None;
                    } else if guest_connected && rtc_host.is_none() {
                        #[cfg(target_os = "macos")]
                        auto.reset();
                        congestion.reset();
                        start_webrtc_offer(is_lan, signaling, &mut rtc_host);
                    }
                    let msg = build_state_msg(
                        mode,
                        turn,
                        &host_name,
                        &guest_name,
                        &host_char,
                        &guest_char,
                        &game_title,
                        &video_mode,
                        allow_guest_kb_mouse,
                    );
                    send_duo_control(signaling, &mut rtc_host, &msg);
                    emit_status(
                        &emit_event,
                        true,
                        guest_connected,
                        &guest_name,
                        mode,
                        turn,
                        &host_char,
                        &guest_char,
                        &video_mode,
                        allow_guest_kb_mouse,
                        rtt_ms,
                        rtc_host.as_ref().is_some_and(|r| r.is_data_channel_open()),
                    );
                }
                Ok(DuoHostCommand::RespondControlRequest { accepted }) => {
                    send_duo_control(
                        signaling,
                        &mut rtc_host,
                        &json!({ "type": "request_response", "accepted": accepted }),
                    );
                    if accepted {
                        turn = DuoTurn::Guest;
                        for rel in arbiter.set_turn(turn) {
                            submit_input(rel);
                        }
                        let msg = build_state_msg(
                            mode,
                            turn,
                            &host_name,
                            &guest_name,
                            &host_char,
                            &guest_char,
                            &game_title,
                            &video_mode,
                            allow_guest_kb_mouse,
                        );
                        send_duo_control(signaling, &mut rtc_host, &msg);
                        emit_status(
                            &emit_event,
                            true,
                            guest_connected,
                            &guest_name,
                            mode,
                            turn,
                            &host_char,
                            &guest_char,
                            &video_mode,
                            allow_guest_kb_mouse,
                            rtt_ms,
                            rtc_host.as_ref().is_some_and(|r| r.is_data_channel_open()),
                        );
                    }
                }
                Ok(DuoHostCommand::StreamHandoff(payload)) => {
                    if guest_connected {
                        send_duo_control(signaling, &mut rtc_host, &payload);
                    }
                }
                Ok(DuoHostCommand::Cursor(data)) => {
                    if guest_connected {
                        send_duo_control(
                            signaling,
                            &mut rtc_host,
                            &json!({ "type": "cursor", "data": data }),
                        );
                    }
                    last_cursor = Some(data);
                }
                Ok(DuoHostCommand::SendLaserPing { x, y, color, label }) => {
                    let ping = json!({
                        "type": "laser_ping",
                        "x": x.clamp(0.0, 1.0),
                        "y": y.clamp(0.0, 1.0),
                        "sender": "host",
                        "color": color,
                        "label": label,
                    });
                    send_duo_control(signaling, &mut rtc_host, &ping);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break 'main,
            }
        }

        // 2. Poll Signaling WebSocket (Cloud Relay or Embedded LAN Server)
        let (ws_messages, ws_closed) = signaling.poll_incoming(&room_code);
        if ws_closed {
            if is_lan {
                if guest_connected {
                    guest_connected = false;
                    apply_dice_effects(
                        dice.reset(),
                        signaling,
                        &mut rtc_host,
                        &emit_event,
                        &mut pending_turn,
                    );
                    turn = DuoTurn::Host;
                    #[cfg(target_os = "macos")]
                    auto.reset();
                    congestion.reset();
                    rtc_host = None;
                    for rel in arbiter.set_guest_connected(false) {
                        submit_input(rel);
                    }
                    emit_status(
                        &emit_event,
                        true,
                        false,
                        &guest_name,
                        mode,
                        turn,
                        &host_char,
                        &guest_char,
                        &video_mode,
                        allow_guest_kb_mouse,
                        None,
                        false,
                    );
                }
            } else {
                // Relay socket disconnected
                break 'main;
            }
        }

        for raw in ws_messages {
            let Ok(msg) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            let Some(kind) = msg.get("type").and_then(Value::as_str) else {
                continue;
            };
            match kind {
                "hello" if is_lan => {
                    // Direct LAN Guest joined!
                    guest_name = msg
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Invitado")
                        .to_owned();
                    *guest_avatar.borrow_mut() = avatar_field(&msg, "avatar");
                    guest_connected = true;
                    let _ = arbiter.set_guest_connected(true);
                    let state_msg = build_state_msg(
                        mode,
                        turn,
                        &host_name,
                        &guest_name,
                        &host_char,
                        &guest_char,
                        &game_title,
                        &video_mode,
                        allow_guest_kb_mouse,
                    );
                    signaling.send_json(&json!({
                        "type": "room_ready",
                        "version": 1,
                        "roomCode": room_code,
                        "role": "guest",
                        "iceServers": [],
                        "peerConnected": true,
                        "peerName": host_name,
                        "peerAvatar": host_avatar,
                        "state": state_msg,
                    }));
                    signaling.send_json(&state_msg);
                    if let Some(cursor) = &last_cursor {
                        signaling.send_json(&json!({ "type": "cursor", "data": cursor }));
                    }
                    if video_mode == "webrtc" {
                        #[cfg(target_os = "macos")]
                        auto.reset();
                        congestion.reset();
                        start_webrtc_offer(is_lan, signaling, &mut rtc_host);
                    }
                    emit_status(
                        &emit_event,
                        true,
                        true,
                        &guest_name,
                        mode,
                        turn,
                        &host_char,
                        &guest_char,
                        &video_mode,
                        allow_guest_kb_mouse,
                        rtt_ms,
                        rtc_host.as_ref().is_some_and(|r| r.is_data_channel_open()),
                    );
                }
                "room_ready" => {
                    // TURN servers for peers behind carrier NAT (used when the offer is created).
                    if let Some(ice) = msg.get("iceServers") {
                        opennow_streamer_transport::valkyr_duo_turn::set_announced_ice_servers(ice);
                    }
                    let already_there = msg
                        .get("peerConnected")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if already_there {
                        guest_connected = true;
                        *guest_avatar.borrow_mut() = avatar_field(&msg, "peerAvatar");
                        guest_name = msg
                            .get("peerName")
                            .and_then(Value::as_str)
                            .unwrap_or("Invitado")
                            .to_owned();
                        let _ = arbiter.set_guest_connected(true);
                        let state_msg = build_state_msg(
                            mode,
                            turn,
                            &host_name,
                            &guest_name,
                            &host_char,
                            &guest_char,
                            &game_title,
                            &video_mode,
                            allow_guest_kb_mouse,
                        );
                        signaling.send_json(&state_msg);
                        if let Some(cursor) = &last_cursor {
                            signaling.send_json(&json!({ "type": "cursor", "data": cursor }));
                        }
                        if video_mode == "webrtc" {
                            #[cfg(target_os = "macos")]
                            auto.reset();
                            congestion.reset();
                            start_webrtc_offer(is_lan, signaling, &mut rtc_host);
                        }
                        emit_status(
                            &emit_event,
                            true,
                            true,
                            &guest_name,
                            mode,
                            turn,
                            &host_char,
                            &guest_char,
                            &video_mode,
                            allow_guest_kb_mouse,
                            rtt_ms,
                            false,
                        );
                    }
                }
                "peer_joined" => {
                    if msg.get("role").and_then(Value::as_str) == Some("guest") {
                        guest_connected = true;
                        *guest_avatar.borrow_mut() = avatar_field(&msg, "avatar");
                        guest_name = msg
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("Invitado")
                            .to_owned();
                        let _ = arbiter.set_guest_connected(true);
                        let state_msg = build_state_msg(
                            mode,
                            turn,
                            &host_name,
                            &guest_name,
                            &host_char,
                            &guest_char,
                            &game_title,
                            &video_mode,
                            allow_guest_kb_mouse,
                        );
                        signaling.send_json(&state_msg);
                        if let Some(cursor) = &last_cursor {
                            signaling.send_json(&json!({ "type": "cursor", "data": cursor }));
                        }
                        if video_mode == "webrtc" {
                            #[cfg(target_os = "macos")]
                            auto.reset();
                            congestion.reset();
                            start_webrtc_offer(is_lan, signaling, &mut rtc_host);
                        }
                        emit_status(
                            &emit_event,
                            true,
                            true,
                            &guest_name,
                            mode,
                            turn,
                            &host_char,
                            &guest_char,
                            &video_mode,
                            allow_guest_kb_mouse,
                            rtt_ms,
                            false,
                        );
                    }
                }
                "peer_left" => {
                    guest_connected = false;
                    apply_dice_effects(
                        dice.reset(),
                        signaling,
                        &mut rtc_host,
                        &emit_event,
                        &mut pending_turn,
                    );
                    turn = DuoTurn::Host;
                    #[cfg(target_os = "macos")]
                    auto.reset();
                    congestion.reset();
                    rtc_host = None;
                    for rel in arbiter.set_guest_connected(false) {
                        submit_input(rel);
                    }
                    emit_status(
                        &emit_event,
                        true,
                        false,
                        &guest_name,
                        mode,
                        turn,
                        &host_char,
                        &guest_char,
                        &video_mode,
                        allow_guest_kb_mouse,
                        None,
                        false,
                    );
                }
                "sdp_answer" => {
                    if let (Some(rtc), Some(sdp)) =
                        (rtc_host.as_mut(), msg.get("sdp").and_then(Value::as_str))
                    {
                        let _ = rtc.accept_answer(sdp);
                    }
                }
                "ice_candidate" => {
                    if let (Some(rtc), Some(cand)) = (
                        rtc_host.as_mut(),
                        msg.get("candidate").and_then(Value::as_str),
                    ) {
                        rtc.add_remote_candidate(cand);
                    }
                }
                "keyframe_request" => {
                    #[cfg(target_os = "macos")]
                    if auto.adapted() {
                        auto.refresh();
                        continue;
                    }
                    if let Some(rtc) = rtc_host.as_mut() {
                        rtc.request_next_keyframe();
                    }
                    duo_tap::request_keyframe();
                }
                CONGESTION_MESSAGE_TYPE => {
                    #[cfg(target_os = "macos")]
                    auto.report(&msg);
                    apply_congestion_report(&msg, &mut congestion, &emit_event);
                }
                DICE_MESSAGE_TYPE => {
                    let fx = dice.on_guest_message(&msg, mode);
                    apply_dice_effects(
                        fx,
                        signaling,
                        &mut rtc_host,
                        &emit_event,
                        &mut pending_turn,
                    );
                }
                _ => {
                    handle_guest_control_message(
                        &msg,
                        &arbiter,
                        &submit_input,
                        &emit_event,
                        signaling,
                        &mut rtc_host,
                        &mut turn,
                        &mut rtt_ms,
                        mode,
                        &host_name,
                        &guest_name,
                        &host_char,
                        &guest_char,
                        &game_title,
                        &video_mode,
                        allow_guest_kb_mouse,
                        &build_state_msg,
                    );
                }
            }
        }

        // 3. Drive str0m WebRTC peer (UDP packets, DataChannel messages, tapped GFN frames)
        if let Some(rtc) = rtc_host.as_mut() {
            // A frame was dropped or arrived incomplete: hold video until the next keyframe so the
            // guest never decodes on top of missing references (the "melting blocks" corruption).
            #[cfg(target_os = "macos")]
            let adapted = auto.adapted();
            #[cfg(not(target_os = "macos"))]
            let adapted = false;
            if duo_tap::take_resync_request() && !adapted {
                rtc.request_next_keyframe();
            }
            if !adapted
                && keyframe_gate.retry_if_stalled(Instant::now(), rtc.is_waiting_for_keyframe())
            {
                duo_tap::request_keyframe();
            }
            // The guest's path is queueing: hold video back until the queue empties, then
            // restart on a keyframe (the skipped frames were references).
            let media_now = Instant::now();
            if congestion.take_resume(media_now) {
                #[cfg(target_os = "macos")]
                auto.refresh();
                rtc.request_next_keyframe();
                if !adapted {
                    duo_tap::request_keyframe();
                }
            }
            let hold_video = congestion.is_draining(media_now);
            #[cfg(target_os = "macos")]
            auto.poll(rtc, hold_video, &mut media_window);
            for frame in media_sub.drain_pending() {
                #[cfg(target_os = "macos")]
                if !(hold_video && frame.is_video()) && !auto.original(&frame, rtc) {
                    continue;
                }
                if hold_video && frame.is_video() {
                    media_window.video_skipped += 1;
                    continue;
                }
                if frame.is_video() {
                    media_window.video(frame.data.len(), frame.keyframe);
                } else {
                    media_window.audio_frames += 1;
                }
                let codec = match frame.codec {
                    MediaCodec::H264 => DuoMediaCodec::H264,
                    MediaCodec::H265 => DuoMediaCodec::H265,
                    MediaCodec::Av1 => DuoMediaCodec::Av1,
                    MediaCodec::Opus { .. } => DuoMediaCodec::Opus,
                    MediaCodec::Unsupported(_) => continue,
                };
                rtc.write_media_frame(
                    codec,
                    frame.data,
                    frame.timestamp,
                    frame.clock_rate_hz,
                    frame.keyframe,
                );
            }
            let rtc_events = rtc.poll();
            let mut status_dirty = false;
            let mut dc_messages = Vec::new();
            for ev in rtc_events {
                match ev {
                    DuoRtcEvent::IceConnected => {
                        status_dirty = true;
                        last_gamepad_seq = None;
                        congestion.reset();
                        duo_tap::request_keyframe();
                    }
                    DuoRtcEvent::DataChannelOpen => {
                        status_dirty = true;
                        last_gamepad_seq = None;
                        duo_tap::request_keyframe();
                        // Tell new guests the unordered input channel exists; old guests ignore it.
                        rtc.send_text(
                            &json!({ "type": "host_caps", "inputChannel": DUO_INPUT_STREAM_ID })
                                .to_string(),
                        );
                    }
                    DuoRtcEvent::IceDisconnected => {
                        #[cfg(target_os = "macos")]
                        auto.reset();
                        congestion.reset();
                        status_dirty = true;
                    }
                    DuoRtcEvent::KeyframeRequested => {
                        #[cfg(target_os = "macos")]
                        if auto.adapted() {
                            auto.refresh();
                            continue;
                        }
                        if keyframe_gate.request(Instant::now()) {
                            duo_tap::request_keyframe();
                        }
                    }
                    DuoRtcEvent::DataChannelMessage(txt) => {
                        dc_messages.push(txt);
                    }
                }
            }
            if status_dirty {
                emit_status(
                    &emit_event,
                    true,
                    guest_connected,
                    &guest_name,
                    mode,
                    turn,
                    &host_char,
                    &guest_char,
                    &video_mode,
                    allow_guest_kb_mouse,
                    rtt_ms,
                    rtc_host.as_ref().is_some_and(|r| r.is_data_channel_open()),
                );
            }
            for txt in dc_messages {
                if let Ok(msg) = serde_json::from_str::<Value>(&txt) {
                    if msg.get("type").and_then(Value::as_str) == Some(CONGESTION_MESSAGE_TYPE) {
                        session_log.write("guest-congestion", json!({ "report": msg }));
                        #[cfg(target_os = "macos")]
                        auto.report(&msg);
                        apply_congestion_report(&msg, &mut congestion, &emit_event);
                        continue;
                    }
                    if msg.get("type").and_then(Value::as_str) == Some(GUEST_STATS_MESSAGE_TYPE) {
                        #[cfg(target_os = "macos")]
                        auto.stats(&msg);
                        session_log.write("guest-stats", json!({ "guest": msg }));
                        continue;
                    }
                    if msg.get("type").and_then(Value::as_str) == Some(DICE_MESSAGE_TYPE) {
                        let fx = dice.on_guest_message(&msg, mode);
                        apply_dice_effects(
                            fx,
                            signaling,
                            &mut rtc_host,
                            &emit_event,
                            &mut pending_turn,
                        );
                        continue;
                    }
                    if msg.get("type").and_then(Value::as_str) == Some("gamepad")
                        && !accept_gamepad_seq(
                            &mut last_gamepad_seq,
                            msg.get("seq")
                                .or_else(|| msg.get("s"))
                                .and_then(Value::as_u64),
                        )
                    {
                        continue;
                    }
                    handle_guest_control_message(
                        &msg,
                        &arbiter,
                        &submit_input,
                        &emit_event,
                        signaling,
                        &mut rtc_host,
                        &mut turn,
                        &mut rtt_ms,
                        mode,
                        &host_name,
                        &guest_name,
                        &host_char,
                        &guest_char,
                        &game_title,
                        &video_mode,
                        allow_guest_kb_mouse,
                        &build_state_msg,
                    );
                }
            }
        } else {
            // Drain media tap so queue stays fresh if WebRTC isn't active
            let _ = media_sub.drain_pending();
        }

        #[cfg(target_os = "macos")]
        if let Some(status) = auto.status() {
            if let Some(rtc) = rtc_host.as_mut() {
                rtc.send_text(
                    &json!({"type":"duo_quality","state":status["state"],"kbps":status["kbps"]})
                        .to_string(),
                );
            }
            emit_event(status);
        }
        // 4. Watchdog & periodic RTT ping
        let now = Instant::now();
        if session_log.is_enabled() && now.duration_since(last_stats_at) >= Duration::from_secs(2) {
            let secs = now.duration_since(last_stats_at).as_secs_f64();
            last_stats_at = now;
            let mut sample = media_window.to_json(secs);
            if let Some(obj) = sample.as_object_mut() {
                obj.insert("guestConnected".into(), json!(guest_connected));
                obj.insert("draining".into(), json!(congestion.is_draining(now)));
                obj.insert("congestionReports".into(), json!(congestion.reports()));
                obj.insert("dcRttMs".into(), json!(rtt_ms));
                if let Some(rtc) = rtc_host.as_ref() {
                    obj.insert("iceConnected".into(), json!(rtc.is_ice_connected()));
                    obj.insert("link".into(), link_stats_json(rtc.link_stats()));
                }
            }
            session_log.write("stats", sample);
            media_window = MediaWindow::default();
        }
        if now.duration_since(last_watchdog_at) >= Duration::from_millis(120) {
            last_watchdog_at = now;
            for rel in arbiter.watchdog_tick(now) {
                submit_input(rel);
            }
        }
        if guest_connected && now.duration_since(last_ping_at) >= Duration::from_secs(2) {
            last_ping_at = now;
            send_duo_control(
                signaling,
                &mut rtc_host,
                &json!({ "type": "ping", "ts": now_epoch_ms() }),
            );
        }

        // Sleep briefly or wake immediately when the next media frame arrives (without dropping it!)
        media_sub.wait_for_frame(Duration::from_millis(4));
    }

    for rel in arbiter.deactivate() {
        submit_input(rel);
    }
    emit_status(
        &emit_event,
        false,
        false,
        "",
        DuoMode::Relay,
        DuoTurn::Host,
        "",
        "",
        &video_mode,
        false,
        None,
        false,
    );
}

fn start_webrtc_offer(
    is_lan: bool,
    signaling: &mut SignalingSocket,
    rtc_slot: &mut Option<ValkyrDuoRtcHost>,
) {
    match ValkyrDuoRtcHost::create_offer(!is_lan) {
        Ok((host, offer_sdp)) => {
            *rtc_slot = Some(host);
            duo_tap::request_keyframe();
            signaling.send_json(&json!({
                "type": "sdp_offer",
                "sdp": offer_sdp,
            }));
        }
        Err(_) => {
            *rtc_slot = None;
        }
    }
}

fn apply_dice_effects(
    fx: DiceEffects,
    signaling: &mut SignalingSocket,
    rtc_host: &mut Option<ValkyrDuoRtcHost>,
    emit_event: &DuoEventCallback,
    pending_turn: &mut Option<DuoTurn>,
) {
    for msg in &fx.to_guest {
        send_duo_control(signaling, rtc_host, msg);
    }
    for ev in fx.to_host_ui {
        emit_event(ev);
    }
    if fx.turn.is_some() {
        *pending_turn = fx.turn;
    }
}

fn send_duo_control(
    signaling: &mut SignalingSocket,
    rtc_host: &mut Option<ValkyrDuoRtcHost>,
    payload: &Value,
) {
    let text = payload.to_string();
    if let Some(rtc) = rtc_host.as_mut()
        && rtc.send_text(&text)
    {
        return;
    }
    signaling.send_json(payload);
}

#[allow(clippy::too_many_arguments)]
fn handle_guest_control_message<F>(
    msg: &Value,
    arbiter: &Arc<DuoInputArbiter>,
    submit_input: &DuoInputSubmitter,
    emit_event: &DuoEventCallback,
    signaling: &mut SignalingSocket,
    rtc_host: &mut Option<ValkyrDuoRtcHost>,
    turn: &mut DuoTurn,
    rtt_ms: &mut Option<u64>,
    mode: DuoMode,
    host_name: &str,
    guest_name: &str,
    host_char: &str,
    guest_char: &str,
    game_title: &str,
    video_mode: &str,
    allow_guest_kb_mouse: bool,
    build_state_msg: &F,
) where
    F: Fn(DuoMode, DuoTurn, &str, &str, &str, &str, &str, &str, bool) -> Value,
{
    let Some(kind) = msg.get("type").and_then(Value::as_str) else {
        return;
    };
    let now = Instant::now();
    match kind {
        "gamepad" => {
            let pad = DuoGamepadState {
                buttons: msg.get("buttons").and_then(Value::as_u64).unwrap_or(0) as u16,
                left_trigger: msg.get("lt").and_then(Value::as_u64).unwrap_or(0).min(255) as u8,
                right_trigger: msg.get("rt").and_then(Value::as_u64).unwrap_or(0).min(255) as u8,
                left_stick_x: msg
                    .get("lx")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .clamp(-32767, 32767) as i16,
                left_stick_y: msg
                    .get("ly")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .clamp(-32767, 32767) as i16,
                right_stick_x: msg
                    .get("rx")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .clamp(-32767, 32767) as i16,
                right_stick_y: msg
                    .get("ry")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .clamp(-32767, 32767) as i16,
            };
            if let Some(input) = arbiter.submit_guest_gamepad(pad, now) {
                submit_input(input);
            }
        }
        "key" => {
            let vk = msg.get("vk").and_then(Value::as_u64).unwrap_or(0) as u16;
            let mods = msg.get("mods").and_then(Value::as_u64).unwrap_or(0) as u16;
            let down = msg.get("down").and_then(Value::as_bool).unwrap_or(false);
            if let Some(input) = arbiter.submit_guest_key(vk, mods, down, now) {
                submit_input(input);
            }
        }
        "mouse_rel" => {
            let dx = msg
                .get("dx")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(-32767, 32767) as i16;
            let dy = msg
                .get("dy")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(-32767, 32767) as i16;
            arbiter.note_guest_alive(now);
            if let Some(input) = arbiter.submit_guest_mouse_rel(dx, dy) {
                submit_input(input);
            }
        }
        "mouse_abs" => {
            let field = |k: &str| msg.get(k).and_then(Value::as_u64).unwrap_or(0).min(65535) as u16;
            let (x, y, width, height) = (field("x"), field("y"), field("w"), field("h"));
            arbiter.note_guest_alive(now);
            if width > 0
                && height > 0
                && let Some(input) = arbiter.submit_guest_mouse_abs(x, y, width, height)
            {
                submit_input(input);
            }
        }
        // Sent by the guest every few hundred ms while it holds a key or mouse button.
        "kbm_hold" => arbiter.note_guest_alive(now),
        "mouse_btn" => {
            let button = msg.get("button").and_then(Value::as_u64).unwrap_or(0) as u8;
            let down = msg.get("down").and_then(Value::as_bool).unwrap_or(false);
            if let Some(input) = arbiter.submit_guest_mouse_btn(button, down, now) {
                submit_input(input);
            }
        }
        "mouse_wheel" => {
            let dx = msg
                .get("dx")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(-32767, 32767) as i16;
            let dy = msg
                .get("dy")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(-32767, 32767) as i16;
            if let Some(input) = arbiter.submit_guest_mouse_wheel(dx, dy) {
                submit_input(input);
            }
        }
        crate::handoff::HANDOFF_MESSAGE_TYPE => {
            if let Some(ev) = crate::handoff::ui_event(msg, "valkyr-duo-event") {
                emit_event(ev);
            }
        }
        "request_control" => {
            let message = msg
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("pide el mando");
            emit_event(json!({
                "type": "valkyr-duo-event",
                "event": "control-request",
                "guestName": guest_name,
                "message": message,
            }));
        }
        "panic_handoff" => {
            *turn = DuoTurn::Host;
            for rel in arbiter.panic_handoff() {
                submit_input(rel);
            }
            let state_msg = build_state_msg(
                mode,
                *turn,
                host_name,
                guest_name,
                host_char,
                guest_char,
                game_title,
                video_mode,
                allow_guest_kb_mouse,
            );
            send_duo_control(signaling, rtc_host, &state_msg);
            emit_event(json!({
                "type": "valkyr-duo-event",
                "event": "panic-handoff",
                "guestName": guest_name,
                "reason": msg.get("reason").and_then(Value::as_str).unwrap_or("salvame"),
            }));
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
                .unwrap_or("#38BDF8");
            let label = msg
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or(guest_name);
            emit_event(json!({
                "type": "valkyr-duo-event",
                "event": "laser-ping",
                "x": x,
                "y": y,
                "color": color,
                "label": label,
                "sender": "guest",
            }));
        }
        "ping" => {
            arbiter.note_guest_alive(now);
            let ts = msg
                .get("ts")
                .and_then(Value::as_u64)
                .unwrap_or_else(now_epoch_ms);
            send_duo_control(signaling, rtc_host, &json!({ "type": "pong", "ts": ts }));
        }
        "pong" => {
            if let Some(ts) = msg.get("ts").and_then(Value::as_u64) {
                let elapsed = now_epoch_ms().saturating_sub(ts).max(1);
                *rtt_ms = Some(elapsed);
                emit_event(json!({
                    "type": "valkyr-duo-event",
                    "event": "rtt",
                    "rttMs": elapsed,
                }));
            }
        }
        _ => {}
    }
}

/// `{"type":"congestion","excessMs":N}` from the guest: N ms of video are queued on its path
/// (0 = the queue emptied). See [`crate::latency`].
fn apply_congestion_report(
    msg: &Value,
    congestion: &mut CongestionDrain,
    emit_event: &DuoEventCallback,
) {
    let Some(excess_ms) = msg.get("excessMs").and_then(Value::as_u64) else {
        return;
    };
    if congestion.on_report(Instant::now(), excess_ms) {
        emit_event(json!({
            "type": "valkyr-duo-event",
            "event": "guest-congestion",
            "excessMs": excess_ms,
            "reports": congestion.reports(),
        }));
    }
}

/// Gamepad states travel on an unordered channel and each carries the full pad, so a state older than
/// the last one applied is stale. A large jump back means the guest restarted its counter.
fn accept_gamepad_seq(last: &mut Option<u64>, seq: Option<u64>) -> bool {
    const RESTART_GAP: u64 = 256;
    let Some(seq) = seq else { return true };
    match *last {
        Some(prev) if seq <= prev && prev - seq < RESTART_GAP => false,
        _ => {
            *last = Some(seq);
            true
        }
    }
}

/// Paces keyframe (IDR) requests to GFN: guest PLIs can arrive in bursts on lossy Wi-Fi, and while
/// video is held back waiting for a keyframe we ask again if none came.
struct KeyframeGate {
    last: Option<Instant>,
}

impl KeyframeGate {
    const MIN_INTERVAL: Duration = Duration::from_millis(300);
    const RETRY_AFTER: Duration = Duration::from_millis(1000);

    fn new() -> Self {
        Self { last: None }
    }

    /// Returns true when a request should be sent now.
    fn request(&mut self, now: Instant) -> bool {
        if self
            .last
            .is_some_and(|t| now.duration_since(t) < Self::MIN_INTERVAL)
        {
            return false;
        }
        self.last = Some(now);
        true
    }

    fn retry_if_stalled(&mut self, now: Instant, waiting_for_keyframe: bool) -> bool {
        if !waiting_for_keyframe
            || self
                .last
                .is_some_and(|t| now.duration_since(t) < Self::RETRY_AFTER)
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_ids_are_sanitized() {
        assert_eq!(sanitize_avatar_id("zorro-2"), "zorro-2");
        assert_eq!(sanitize_avatar_id(" mago-3 "), "mago-3");
        assert_eq!(sanitize_avatar_id("Zorro"), "");
        assert_eq!(sanitize_avatar_id("<img src=x>"), "");
        assert_eq!(sanitize_avatar_id(&"a".repeat(33)), "");
        assert_eq!(avatar_field(&json!({"avatar": "oso-1"}), "avatar"), "oso-1");
        assert_eq!(avatar_field(&json!({"avatar": 7}), "avatar"), "");
    }

    #[test]
    fn gamepad_seq_drops_stale_reordered_states() {
        let mut last = None;
        assert!(accept_gamepad_seq(&mut last, Some(1)));
        assert!(accept_gamepad_seq(&mut last, Some(3)));
        assert!(
            !accept_gamepad_seq(&mut last, Some(2)),
            "an older state arriving late must be ignored"
        );
        assert!(
            !accept_gamepad_seq(&mut last, Some(3)),
            "duplicates are ignored"
        );
        assert!(
            accept_gamepad_seq(&mut last, None),
            "old guests without seq still work"
        );
        last = Some(5000);
        assert!(
            accept_gamepad_seq(&mut last, Some(1)),
            "a big jump back means the guest reconnected and restarted"
        );
        assert!(accept_gamepad_seq(&mut last, Some(2)));
    }

    #[test]
    fn keyframe_gate_rate_limits_guest_requests() {
        let t0 = Instant::now();
        let mut gate = KeyframeGate::new();
        assert!(gate.request(t0), "first request goes through");
        assert!(
            !gate.request(t0 + Duration::from_millis(100)),
            "a PLI storm must not flood GFN"
        );
        assert!(gate.request(t0 + Duration::from_millis(350)));
    }

    #[test]
    fn keyframe_gate_retries_while_video_is_held() {
        let t0 = Instant::now();
        let mut gate = KeyframeGate::new();
        assert!(gate.request(t0));
        assert!(!gate.retry_if_stalled(t0 + Duration::from_millis(500), true));
        assert!(
            gate.retry_if_stalled(t0 + Duration::from_millis(1100), true),
            "no keyframe after 1 s: ask again"
        );
        assert!(
            !gate.retry_if_stalled(t0 + Duration::from_millis(5000), false),
            "not waiting: nothing to do"
        );
    }

    #[test]
    fn build_relay_urls_normalizes_https_and_wss() {
        let (ws, invite) = build_relay_urls("https://duo.valkyr.workers.dev/", "VK492X");
        assert_eq!(ws, "wss://duo.valkyr.workers.dev/ws/VK492X");
        assert_eq!(invite, "https://duo.valkyr.workers.dev/join/VK492X");

        let (ws2, invite2) = build_relay_urls("http://192.168.1.50:47820", "AB34CD");
        assert_eq!(ws2, "ws://192.168.1.50:47820/ws/AB34CD");
        assert_eq!(invite2, "http://192.168.1.50:47820/join/AB34CD");
    }

    #[test]
    fn generate_room_code_uses_unambiguous_6_char_alphabet() {
        for _ in 0..32 {
            let code = generate_room_code();
            assert_eq!(code.len(), 6);
            assert!(code.bytes().all(|b| ROOM_ALPHABET.contains(&b)));
        }
    }
}
