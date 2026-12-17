//! Stream handoff ("pasar la transmisión original").
//!
//! The person who started Duo stays its owner, but the original GeForce NOW stream can move to the
//! other computer when both are signed in to the same account: the holder sends `offer` with the
//! cloud session to claim, the other side claims it, starts its own Duo host in the room named in
//! the offer, and the old holder joins that room as the guest. Either side can ask for the stream
//! back (`request`), which is the same move the other way round.
//!
//! The Duo crate only carries the messages; claiming the GFN session and swapping host/guest are
//! done by the app (the cloud session API lives in the app core, not here).
//!
//! Ops: `caps` (this side can hold the stream), `offer`, `claiming`, `claimed`, `failed`,
//! `request`.

use serde_json::{Map, Value, json};

pub const HANDOFF_MESSAGE_TYPE: &str = "stream_handoff";

const OPS: &[&str] = &["caps", "offer", "claiming", "claimed", "failed", "request"];

/// Fields an offer may carry. Everything else is dropped so the channel never forwards
/// arbitrary app state (or tokens) to the other side.
const STRING_FIELDS: &[&str] = &[
    "handoffId",
    "sessionId",
    "streamingBaseUrl",
    "serverIp",
    "appId",
    "gameTitle",
    "roomCode",
    "relayUrl",
    "mode",
    "turn",
    "hostChar",
    "guestChar",
    "ownerName",
    "reason",
    "platform",
];
const BOOL_FIELDS: &[&str] = &["canHold", "toOwner"];
const MAX_FIELD_LEN: usize = 512;

fn sanitize(source: &Value) -> Option<Map<String, Value>> {
    let op = source.get("op").and_then(Value::as_str)?;
    if !OPS.contains(&op) {
        return None;
    }
    let mut out = Map::new();
    out.insert("op".to_owned(), json!(op));
    for key in STRING_FIELDS {
        if let Some(value) = source.get(*key).and_then(Value::as_str)
            && value.len() <= MAX_FIELD_LEN
        {
            out.insert((*key).to_owned(), json!(value));
        }
    }
    for key in BOOL_FIELDS {
        if let Some(value) = source.get(*key).and_then(Value::as_bool) {
            out.insert((*key).to_owned(), json!(value));
        }
    }
    if op == "offer"
        && ["sessionId", "roomCode"]
            .iter()
            .any(|key| out.get(*key).and_then(Value::as_str).is_none_or(str::is_empty))
    {
        return None;
    }
    Some(out)
}

/// A UI command (`{"action":"stream-handoff","op":...}`) turned into the wire message.
pub fn wire_message(command: &Value) -> Option<Value> {
    let mut msg = sanitize(command)?;
    msg.insert("type".to_owned(), json!(HANDOFF_MESSAGE_TYPE));
    Some(Value::Object(msg))
}

/// A wire message from the peer turned into the app event (`event_type` is the host or guest
/// event envelope).
pub fn ui_event(msg: &Value, event_type: &str) -> Option<Value> {
    let data = sanitize(msg)?;
    Some(json!({
        "type": event_type,
        "event": "stream-handoff",
        "data": Value::Object(data),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offer_requires_session_and_room() {
        assert!(wire_message(&json!({"op":"offer","sessionId":"s"})).is_none());
        let msg = wire_message(&json!({
            "action":"stream-handoff","op":"offer","sessionId":"s","roomCode":"ABC234",
            "accessToken":"secret","mode":"relay"
        }))
        .unwrap();
        assert_eq!(msg["type"], HANDOFF_MESSAGE_TYPE);
        assert_eq!(msg["sessionId"], "s");
        assert!(msg.get("accessToken").is_none());
        assert!(msg.get("action").is_none());
    }

    #[test]
    fn unknown_ops_are_dropped() {
        assert!(wire_message(&json!({"op":"steal"})).is_none());
        let ev = ui_event(
            &json!({"type":HANDOFF_MESSAGE_TYPE,"op":"claimed"}),
            "valkyr-duo-event",
        )
        .unwrap();
        assert_eq!(ev["event"], "stream-handoff");
        assert_eq!(ev["data"]["op"], "claimed");
    }
}
