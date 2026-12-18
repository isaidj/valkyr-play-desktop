//! JSON command protocol between an app's UI and the Valkyr Duo host/guest managers.
//! The desktop FFI and the Android JNI bridge both call these, so both UIs speak the same commands.

use opennow_streamer_protocol::error;
use serde_json::{Value, json};

use crate::guest::{DuoGuestCommand, DuoGuestStartConfig, ValkyrDuoGuestManager};
use crate::host::{DuoHostCommand, DuoStartConfig, ValkyrDuoHostManager};
use crate::{DuoMode, DuoTurn};

pub fn duo_reply(id: Option<&str>, kind: &str, data: Value) -> Value {
    let mut obj = json!({
        "type": kind,
        "data": data,
    });
    if let Some(id) = id
        && let Some(map) = obj.as_object_mut()
    {
        map.insert("id".to_owned(), Value::String(id.to_owned()));
    }
    obj
}

pub fn handle_host_command(duo: &mut ValkyrDuoHostManager, raw: &Value) -> Value {
    let id = raw.get("id").and_then(Value::as_str);
    let action = raw.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "start" => {
            let mode = raw
                .get("mode")
                .and_then(Value::as_str)
                .and_then(DuoMode::from_wire)
                .unwrap_or(DuoMode::Relay);
            let cfg = DuoStartConfig {
                relay_url: raw
                    .get("relayUrl")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                room_code: raw
                    .get("roomCode")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                host_name: raw
                    .get("hostName")
                    .and_then(Value::as_str)
                    .unwrap_or("Anfitrión")
                    .to_owned(),
                host_avatar: raw
                    .get("hostAvatar")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                game_title: raw
                    .get("gameTitle")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                host_char: raw
                    .get("hostChar")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                guest_char: raw
                    .get("guestChar")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                mode,
                video_mode: raw
                    .get("videoMode")
                    .and_then(Value::as_str)
                    .unwrap_or("webrtc")
                    .to_owned(),
                allow_guest_kb_mouse: raw
                    .get("allowGuestKbMouse")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
            match duo.start(cfg) {
                Ok(data) => duo_reply(id, "valkyr-duo-started", data),
                Err(msg) => error(id, "valkyr-duo-start-failed", msg),
            }
        }
        "stop" => {
            duo.stop();
            duo_reply(id, "valkyr-duo-stopped", json!({ "stopped": true }))
        }
        "set-mode" => {
            let Some(mode) = raw
                .get("mode")
                .and_then(Value::as_str)
                .and_then(DuoMode::from_wire)
            else {
                return error(id, "invalid-duo-mode", "Unsupported Valkyr Duo mode");
            };
            let ok = duo.send_command(DuoHostCommand::SetMode(mode));
            duo_reply(
                id,
                "valkyr-duo-updated",
                json!({ "ok": ok, "mode": mode.as_str() }),
            )
        }
        "set-turn" => {
            let Some(turn) = raw
                .get("turn")
                .and_then(Value::as_str)
                .and_then(DuoTurn::from_wire)
            else {
                return error(id, "invalid-duo-turn", "Unsupported Valkyr Duo turn");
            };
            let ok = duo.send_command(DuoHostCommand::SetTurn(turn));
            duo_reply(
                id,
                "valkyr-duo-updated",
                json!({ "ok": ok, "turn": turn.as_str() }),
            )
        }
        "set-characters" => {
            let host_char = raw
                .get("hostChar")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let guest_char = raw
                .get("guestChar")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let ok = duo.send_command(DuoHostCommand::SetCharacters {
                host_char,
                guest_char,
            });
            duo_reply(id, "valkyr-duo-updated", json!({ "ok": ok }))
        }
        "cursor" => {
            let data = raw.get("data").and_then(Value::as_str).unwrap_or("");
            // Cursor images are small PNGs; anything huge is not a cursor.
            let ok = !data.is_empty()
                && data.len() <= 256 * 1024
                && duo.send_command(DuoHostCommand::Cursor(data.to_owned()));
            duo_reply(id, "valkyr-duo-updated", json!({ "ok": ok }))
        }
        "set-allow-kb-mouse" => {
            let allow = raw.get("allow").and_then(Value::as_bool).unwrap_or(false);
            let ok = duo.send_command(DuoHostCommand::SetAllowGuestKbMouse(allow));
            duo_reply(id, "valkyr-duo-updated", json!({ "ok": ok }))
        }
        #[cfg(target_os = "macos")]
        "set-adaptive" => {
            let on = raw.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            let ok = duo.send_command(DuoHostCommand::SetAdaptive(on));
            duo_reply(id, "valkyr-duo-updated", json!({"ok":ok}))
        }
        "set-video-mode" => {
            let vm = raw
                .get("videoMode")
                .and_then(Value::as_str)
                .unwrap_or("webrtc")
                .to_owned();
            let ok = duo.send_command(DuoHostCommand::SetVideoMode(vm));
            duo_reply(id, "valkyr-duo-updated", json!({ "ok": ok }))
        }
        "respond-request" => {
            let accepted = raw
                .get("accepted")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let ok = duo.send_command(DuoHostCommand::RespondControlRequest { accepted });
            duo_reply(
                id,
                "valkyr-duo-updated",
                json!({ "ok": ok, "accepted": accepted }),
            )
        }
        "stream-handoff" => match crate::handoff::wire_message(raw) {
            Some(msg) => {
                let ok = duo.send_command(DuoHostCommand::StreamHandoff(msg));
                duo_reply(id, "valkyr-duo-updated", json!({ "ok": ok }))
            }
            None => error(id, "invalid-duo-handoff", "Invalid stream handoff message"),
        },
        "dice" => {
            let ok = duo.send_command(DuoHostCommand::Dice(raw.clone()));
            duo_reply(id, "valkyr-duo-updated", json!({ "ok": ok }))
        }
        "laser-ping" => {
            let x = raw.get("x").and_then(Value::as_f64).unwrap_or(0.5);
            let y = raw.get("y").and_then(Value::as_f64).unwrap_or(0.5);
            let color = raw
                .get("color")
                .and_then(Value::as_str)
                .unwrap_or("#FF3B5C")
                .to_owned();
            let label = raw
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let ok = duo.send_command(DuoHostCommand::SendLaserPing { x, y, color, label });
            duo_reply(id, "valkyr-duo-updated", json!({ "ok": ok }))
        }
        _ => error(
            id,
            "invalid-duo-action",
            format!("Unknown Valkyr Duo action: {action}"),
        ),
    }
}

pub fn handle_guest_command(
    duo_guest: &mut ValkyrDuoGuestManager,
    duo_host: &mut ValkyrDuoHostManager,
    raw: &Value,
) -> Value {
    let id = raw.get("id").and_then(Value::as_str);
    let action = raw.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "join" => {
            duo_host.stop();
            let cfg = DuoGuestStartConfig {
                code_or_invite: raw
                    .get("codeOrInvite")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                fallback_relay_url: raw
                    .get("relayUrl")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                nickname: raw
                    .get("nickname")
                    .and_then(Value::as_str)
                    .unwrap_or("Invitado")
                    .to_owned(),
                avatar: raw
                    .get("avatar")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                controller_only: raw
                    .get("controllerOnly")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
            match duo_guest.join(cfg) {
                Ok(data) => duo_reply(id, "valkyr-duo-guest-joined", data),
                Err(msg) => error(id, "valkyr-duo-guest-join-failed", msg),
            }
        }
        "leave" => {
            duo_guest.stop();
            duo_reply(id, "valkyr-duo-guest-left", json!({ "stopped": true }))
        }
        "request-control" => {
            let message = raw
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("pide el mando")
                .to_owned();
            let ok = duo_guest.send_command(DuoGuestCommand::RequestControl { message });
            duo_reply(id, "valkyr-duo-guest-updated", json!({ "ok": ok }))
        }
        "panic-handoff" => {
            let reason = raw
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("salvame")
                .to_owned();
            let ok = duo_guest.send_command(DuoGuestCommand::PanicHandoff { reason });
            duo_reply(id, "valkyr-duo-guest-updated", json!({ "ok": ok }))
        }
        "stream-handoff" => match crate::handoff::wire_message(raw) {
            Some(msg) => {
                let ok = duo_guest.send_command(DuoGuestCommand::StreamHandoff(msg));
                duo_reply(id, "valkyr-duo-guest-updated", json!({ "ok": ok }))
            }
            None => error(id, "invalid-duo-guest-handoff", "Invalid stream handoff message"),
        },
        "dice" => {
            let ok = duo_guest.send_command(DuoGuestCommand::Dice(raw.clone()));
            duo_reply(id, "valkyr-duo-guest-updated", json!({ "ok": ok }))
        }
        "laser-ping" => {
            let x = raw.get("x").and_then(Value::as_f64).unwrap_or(0.5);
            let y = raw.get("y").and_then(Value::as_f64).unwrap_or(0.5);
            let color = raw
                .get("color")
                .and_then(Value::as_str)
                .unwrap_or("#38BDF8")
                .to_owned();
            let label = raw
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let ok = duo_guest.send_command(DuoGuestCommand::SendLaserPing { x, y, color, label });
            duo_reply(id, "valkyr-duo-guest-updated", json!({ "ok": ok }))
        }
        _ => error(
            id,
            "invalid-duo-guest-action",
            format!("Unknown Valkyr Duo Guest action: {action}"),
        ),
    }
}
