//! Valkyr Duo dice: "who plays next?" decided by both players throwing a die.
//!
//! The host is the referee. Each player throws on their own screen; the die's value is chosen where
//! it is thrown and travels with the launch (position, velocity and spin) so the other screen replays
//! the same throw and shows the same number. When both values are in, the host compares them: a tie
//! opens a new round, otherwise the higher die wins and, in Relay mode, the winner gets the turn.
//!
//! Wire format, one control message type `dice` with an `action`:
//! - host → guest: `open`, `throw` (host's die), `peer-throw` is never sent back, `result`, `tie`,
//!   `close`.
//! - guest → host: `request` (open a round), `throw` (guest's die), `close`.
//! - both ways: `look` (`{skin, shape, faces}` ids of the die each player picked in their profile),
//!   re-sent by the host on every `open` so a screen that opens later still shows the other's die.
//!
//! [`DiceTable`] is pure: it returns what to send and what to tell the UI, the host loop applies it.

use serde_json::{Map, Value, json};

use crate::{DuoMode, DuoTurn};

pub const DICE_MESSAGE_TYPE: &str = "dice";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiceOutcome {
    Winner {
        winner: DuoTurn,
        host_value: u8,
        guest_value: u8,
    },
    Tie {
        value: u8,
    },
}

/// What the host loop must do after a dice event.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct DiceEffects {
    /// Control messages for the guest.
    pub to_guest: Vec<Value>,
    /// `valkyr-duo-event` payloads for the host UI.
    pub to_host_ui: Vec<Value>,
    /// Turn to hand over (Relay mode only).
    pub turn: Option<DuoTurn>,
}

impl DiceEffects {
    fn both(&mut self, msg: Value) {
        self.to_host_ui.push(host_ui_event(&msg));
        self.to_guest.push(msg);
    }
}

#[derive(Debug, Default, Clone)]
pub struct DiceTable {
    round: u32,
    open: bool,
    host_value: Option<u8>,
    guest_value: Option<u8>,
    decided: bool,
    host_look: Option<Value>,
    guest_look: Option<Value>,
}

impl DiceTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn round(&self) -> u32 {
        self.round
    }

    /// Opens a fresh round (also used to play again after a result).
    pub fn open(&mut self, opened_by: DuoTurn) -> DiceEffects {
        self.round = self.round.wrapping_add(1).max(1);
        self.open = true;
        self.host_value = None;
        self.guest_value = None;
        self.decided = false;
        let mut fx = DiceEffects::default();
        fx.both(json!({
            "type": DICE_MESSAGE_TYPE,
            "action": "open",
            "round": self.round,
            "openedBy": opened_by.as_str(),
        }));
        if let Some(look) = &self.host_look {
            fx.to_guest.push(look_message(DuoTurn::Host, look));
        }
        if let Some(look) = &self.guest_look {
            fx.to_host_ui
                .push(host_ui_event(&look_message(DuoTurn::Guest, look)));
        }
        fx
    }

    /// A player's die look (from their profile). Relayed to the other side and remembered.
    pub fn set_look(&mut self, who: DuoTurn, raw: Option<&Value>) -> DiceEffects {
        let mut fx = DiceEffects::default();
        let Some(look) = sanitize_look(raw) else {
            return fx;
        };
        let msg = look_message(who, &look);
        match who {
            DuoTurn::Host => {
                self.host_look = Some(look);
                fx.to_guest.push(msg);
            }
            DuoTurn::Guest => {
                self.guest_look = Some(look);
                fx.to_host_ui.push(host_ui_event(&msg));
            }
        }
        fx
    }

    pub fn close(&mut self) -> DiceEffects {
        let mut fx = DiceEffects::default();
        if !self.open {
            return fx;
        }
        self.open = false;
        fx.both(json!({ "type": DICE_MESSAGE_TYPE, "action": "close", "round": self.round }));
        fx
    }

    /// The guest left: forget the round without messaging it.
    pub fn reset(&mut self) -> DiceEffects {
        let mut fx = DiceEffects::default();
        if self.open {
            self.open = false;
            fx.to_host_ui.push(host_ui_event(
                &json!({ "type": DICE_MESSAGE_TYPE, "action": "close", "round": self.round }),
            ));
        }
        fx
    }

    /// A die landed (or was launched) for `who`. Ignored when the round is not the current open one,
    /// the value is not 1–6, or that player already threw.
    pub fn throw(
        &mut self,
        who: DuoTurn,
        round: u32,
        value: u8,
        launch: Value,
        mode: DuoMode,
    ) -> DiceEffects {
        let mut fx = DiceEffects::default();
        if !self.open || self.decided || round != self.round || !(1..=6).contains(&value) {
            return fx;
        }
        let slot = match who {
            DuoTurn::Host => &mut self.host_value,
            DuoTurn::Guest => &mut self.guest_value,
        };
        if slot.is_some() {
            return fx;
        }
        *slot = Some(value);
        let throw_msg = json!({
            "type": DICE_MESSAGE_TYPE,
            "action": "throw",
            "round": round,
            "who": who.as_str(),
            "value": value,
            "launch": launch,
        });
        match who {
            // The host's own UI already shows its die; only the guest needs the replay.
            DuoTurn::Host => fx.to_guest.push(throw_msg),
            DuoTurn::Guest => fx.to_host_ui.push(host_ui_event(&throw_msg)),
        }
        if let Some(outcome) = self.outcome() {
            self.decided = true;
            match outcome {
                DiceOutcome::Tie { value } => {
                    let next = self.round.wrapping_add(1).max(1);
                    fx.both(json!({
                        "type": DICE_MESSAGE_TYPE,
                        "action": "tie",
                        "round": self.round,
                        "value": value,
                        "next": next,
                    }));
                    self.round = next;
                    self.host_value = None;
                    self.guest_value = None;
                    self.decided = false;
                }
                DiceOutcome::Winner {
                    winner,
                    host_value,
                    guest_value,
                } => {
                    let hands_turn = mode == DuoMode::Relay;
                    fx.both(json!({
                        "type": DICE_MESSAGE_TYPE,
                        "action": "result",
                        "round": self.round,
                        "winner": winner.as_str(),
                        "host": host_value,
                        "guest": guest_value,
                        "handsTurn": hands_turn,
                    }));
                    if hands_turn {
                        fx.turn = Some(winner);
                    }
                }
            }
        }
        fx
    }

    fn outcome(&self) -> Option<DiceOutcome> {
        let (h, g) = (self.host_value?, self.guest_value?);
        Some(if h == g {
            DiceOutcome::Tie { value: h }
        } else {
            DiceOutcome::Winner {
                winner: if h > g { DuoTurn::Host } else { DuoTurn::Guest },
                host_value: h,
                guest_value: g,
            }
        })
    }

    /// `{"type":"dice",...}` from the guest.
    pub fn on_guest_message(&mut self, msg: &Value, mode: DuoMode) -> DiceEffects {
        match msg.get("action").and_then(Value::as_str) {
            Some("request") if !self.open || self.decided => self.open(DuoTurn::Guest),
            Some("throw") => {
                let (round, value) = round_and_value(msg);
                self.throw(
                    DuoTurn::Guest,
                    round,
                    value,
                    sanitize_launch(msg.get("launch")),
                    mode,
                )
            }
            Some("close") => self.close(),
            Some("look") => self.set_look(DuoTurn::Guest, msg.get("look")),
            _ => DiceEffects::default(),
        }
    }

    /// `{"action":"dice","op":...}` from the host's own UI.
    pub fn on_host_command(&mut self, raw: &Value, mode: DuoMode) -> DiceEffects {
        match raw.get("op").and_then(Value::as_str) {
            Some("open") => self.open(DuoTurn::Host),
            Some("throw") => {
                let (round, value) = round_and_value(raw);
                self.throw(
                    DuoTurn::Host,
                    round,
                    value,
                    sanitize_launch(raw.get("launch")),
                    mode,
                )
            }
            Some("close") => self.close(),
            Some("look") => self.set_look(DuoTurn::Host, raw.get("look")),
            _ => DiceEffects::default(),
        }
    }
}

fn look_message(who: DuoTurn, look: &Value) -> Value {
    json!({ "type": DICE_MESSAGE_TYPE, "action": "look", "who": who.as_str(), "look": look })
}

/// `{skin, shape, faces}` with short lowercase ids only (the dice screen ignores unknown ids).
pub fn sanitize_look(raw: Option<&Value>) -> Option<Value> {
    let obj = raw?.as_object()?;
    let mut out = Map::new();
    for key in ["skin", "shape", "faces"] {
        if let Some(id) = obj.get(key).and_then(Value::as_str).filter(|id| {
            !id.is_empty()
                && id.len() <= 24
                && id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        }) {
            out.insert(key.into(), Value::String(id.into()));
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

fn round_and_value(msg: &Value) -> (u32, u8) {
    let round = msg
        .get("round")
        .and_then(Value::as_u64)
        .and_then(|r| u32::try_from(r).ok())
        .unwrap_or(0);
    let value = msg
        .get("value")
        .and_then(Value::as_u64)
        .and_then(|v| u8::try_from(v).ok())
        .unwrap_or(0);
    (round, value)
}

fn host_ui_event(msg: &Value) -> Value {
    let mut out = Map::new();
    out.insert("type".into(), Value::String("valkyr-duo-event".into()));
    out.insert("event".into(), Value::String("dice".into()));
    if let Some(obj) = msg.as_object() {
        for (k, v) in obj {
            if k != "type" {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(out)
}

/// Keeps only the launch numbers the dice screen understands, clamped to sane ranges, so a peer
/// cannot push arbitrary data into the other UI.
pub fn sanitize_launch(raw: Option<&Value>) -> Value {
    let mut out = Map::new();
    let Some(obj) = raw.and_then(Value::as_object) else {
        return Value::Object(out);
    };
    for (key, len, limit) in [
        ("p", 3usize, 20.0f64),
        ("q", 4, 1.0),
        ("v", 3, 60.0),
        ("w", 3, 80.0),
    ] {
        let Some(arr) = obj.get(key).and_then(Value::as_array) else {
            continue;
        };
        if arr.len() != len {
            continue;
        }
        let nums: Option<Vec<f64>> = arr
            .iter()
            .map(|v| {
                v.as_f64()
                    .filter(|n| n.is_finite())
                    .map(|n| n.clamp(-limit, limit))
            })
            .collect();
        if let Some(nums) = nums {
            out.insert(key.into(), json!(nums));
        }
    }
    if let Some(p) = obj
        .get("power")
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
    {
        out.insert("power".into(), json!(p.clamp(0.0, 1.0)));
    }
    Value::Object(out)
}

/// Guest side: turns a host `dice` message into the guest UI event.
pub fn guest_ui_event(msg: &Value) -> Option<Value> {
    let action = msg.get("action").and_then(Value::as_str)?;
    if !matches!(
        action,
        "open" | "throw" | "result" | "tie" | "close" | "look"
    ) {
        return None;
    }
    let mut out = Map::new();
    out.insert(
        "type".into(),
        Value::String("valkyr-duo-guest-event".into()),
    );
    out.insert("event".into(), Value::String("dice".into()));
    out.insert("action".into(), Value::String(action.into()));
    for key in ["round", "next", "value", "host", "guest", "handsTurn"] {
        if let Some(v) = msg.get(key).filter(|v| v.is_number() || v.is_boolean()) {
            out.insert(key.into(), v.clone());
        }
    }
    for key in ["who", "winner", "openedBy"] {
        if let Some(v) = msg
            .get(key)
            .and_then(Value::as_str)
            .and_then(DuoTurn::from_wire)
        {
            out.insert(key.into(), Value::String(v.as_str().into()));
        }
    }
    if action == "throw" {
        out.insert("launch".into(), sanitize_launch(msg.get("launch")));
    }
    if action == "look" {
        out.insert("look".into(), sanitize_look(msg.get("look"))?);
    }
    Some(Value::Object(out))
}

/// Guest side: the message to send for a guest UI command (`op` = request | throw | close).
pub fn guest_command_message(raw: &Value) -> Option<Value> {
    match raw.get("op").and_then(Value::as_str)? {
        "request" => Some(json!({ "type": DICE_MESSAGE_TYPE, "action": "request" })),
        "close" => Some(json!({ "type": DICE_MESSAGE_TYPE, "action": "close" })),
        "look" => sanitize_look(raw.get("look"))
            .map(|look| json!({ "type": DICE_MESSAGE_TYPE, "action": "look", "look": look })),
        "throw" => {
            let (round, value) = round_and_value(raw);
            (1..=6).contains(&value).then(|| {
                json!({
                    "type": DICE_MESSAGE_TYPE,
                    "action": "throw",
                    "round": round,
                    "value": value,
                    "launch": sanitize_launch(raw.get("launch")),
                })
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn actions(msgs: &[Value]) -> Vec<String> {
        msgs.iter()
            .map(|m| m["action"].as_str().unwrap_or("").to_owned())
            .collect()
    }

    #[test]
    fn higher_die_wins_and_hands_the_turn_in_relay() {
        let mut t = DiceTable::new();
        let fx = t.open(DuoTurn::Host);
        assert_eq!(actions(&fx.to_guest), ["open"]);
        let r = t.round();
        let fx = t.throw(DuoTurn::Host, r, 2, json!({}), DuoMode::Relay);
        assert_eq!(actions(&fx.to_guest), ["throw"]);
        assert!(fx.to_host_ui.is_empty());
        assert_eq!(fx.turn, None);
        let fx = t.on_guest_message(
            &json!({"type":"dice","action":"throw","round":r,"value":5,"launch":{"p":[0,1,0]}}),
            DuoMode::Relay,
        );
        assert_eq!(actions(&fx.to_host_ui), ["throw", "result"]);
        assert_eq!(actions(&fx.to_guest), ["result"]);
        assert_eq!(fx.to_guest[0]["winner"], "guest");
        assert_eq!(fx.to_host_ui[0]["event"], "dice");
        assert_eq!(fx.turn, Some(DuoTurn::Guest));
        // Late or repeated throws change nothing.
        let fx = t.throw(DuoTurn::Host, r, 6, json!({}), DuoMode::Relay);
        assert_eq!(fx, DiceEffects::default());
    }

    #[test]
    fn other_modes_report_the_winner_without_moving_the_turn() {
        let mut t = DiceTable::new();
        t.open(DuoTurn::Guest);
        let r = t.round();
        t.throw(DuoTurn::Guest, r, 1, json!({}), DuoMode::CoPilot);
        let fx = t.throw(DuoTurn::Host, r, 6, json!({}), DuoMode::CoPilot);
        assert_eq!(fx.to_guest.last().unwrap()["winner"], "host");
        assert_eq!(fx.to_guest.last().unwrap()["handsTurn"], false);
        assert_eq!(fx.turn, None);
    }

    #[test]
    fn tie_moves_to_a_new_round() {
        let mut t = DiceTable::new();
        t.open(DuoTurn::Host);
        let r = t.round();
        t.throw(DuoTurn::Host, r, 4, json!({}), DuoMode::Relay);
        let fx = t.throw(DuoTurn::Guest, r, 4, json!({}), DuoMode::Relay);
        let tie = fx.to_guest.last().unwrap();
        assert_eq!(tie["action"], "tie");
        assert_eq!(tie["next"], r + 1);
        assert_eq!(fx.turn, None);
        assert_eq!(t.round(), r + 1);
        // Throws for the old round are stale now.
        let fx = t.throw(DuoTurn::Host, r, 3, json!({}), DuoMode::Relay);
        assert_eq!(fx, DiceEffects::default());
        let fx = t.throw(DuoTurn::Host, r + 1, 3, json!({}), DuoMode::Relay);
        assert_eq!(actions(&fx.to_guest), ["throw"]);
    }

    #[test]
    fn rejects_bad_values_and_closed_tables() {
        let mut t = DiceTable::new();
        assert_eq!(
            t.throw(DuoTurn::Host, 0, 3, json!({}), DuoMode::Relay),
            DiceEffects::default()
        );
        t.open(DuoTurn::Host);
        let r = t.round();
        assert_eq!(
            t.throw(DuoTurn::Host, r, 7, json!({}), DuoMode::Relay),
            DiceEffects::default()
        );
        assert_eq!(
            t.throw(DuoTurn::Host, r, 0, json!({}), DuoMode::Relay),
            DiceEffects::default()
        );
        let fx = t.close();
        assert_eq!(actions(&fx.to_guest), ["close"]);
        assert!(t.close().to_guest.is_empty());
        assert_eq!(
            t.throw(DuoTurn::Host, r, 3, json!({}), DuoMode::Relay),
            DiceEffects::default()
        );
    }

    #[test]
    fn guest_request_opens_only_when_idle_or_after_a_result() {
        let mut t = DiceTable::new();
        let fx = t.on_guest_message(&json!({"action":"request"}), DuoMode::Relay);
        assert_eq!(fx.to_guest[0]["openedBy"], "guest");
        let r = t.round();
        assert!(
            t.on_guest_message(&json!({"action":"request"}), DuoMode::Relay)
                .to_guest
                .is_empty()
        );
        t.throw(DuoTurn::Host, r, 6, json!({}), DuoMode::Relay);
        t.throw(DuoTurn::Guest, r, 1, json!({}), DuoMode::Relay);
        let fx = t.on_guest_message(&json!({"action":"request"}), DuoMode::Relay);
        assert_eq!(actions(&fx.to_guest), ["open"]);
        assert_eq!(t.round(), r + 1);
    }

    #[test]
    fn launch_is_sanitized() {
        let l = sanitize_launch(Some(&json!({
            "p": [1.0, 2.0, 999.0], "q": [0, 0, 0, 1], "v": [1, 2], "w": ["x", 1, 2],
            "power": 4.0, "evil": "<script>"
        })));
        assert_eq!(
            l,
            json!({"p":[1.0,2.0,20.0],"q":[0.0,0.0,0.0,1.0],"power":1.0})
        );
    }

    #[test]
    fn guest_side_helpers() {
        let ev = guest_ui_event(&json!({"type":"dice","action":"result","winner":"guest","host":2,"guest":5,"handsTurn":true,"x":"y"})).unwrap();
        assert_eq!(
            ev,
            json!({"type":"valkyr-duo-guest-event","event":"dice","action":"result","winner":"guest","host":2,"guest":5,"handsTurn":true})
        );
        assert!(guest_ui_event(&json!({"action":"request"})).is_none());
        assert!(guest_command_message(&json!({"op":"throw","round":1,"value":9})).is_none());
        let m = guest_command_message(
            &json!({"op":"throw","round":3,"value":6,"launch":{"power":0.5}}),
        )
        .unwrap();
        assert_eq!(
            m,
            json!({"type":"dice","action":"throw","round":3,"value":6,"launch":{"power":0.5}})
        );
    }

    #[test]
    fn looks_are_sanitized_relayed_and_resent_on_open() {
        let mut t = DiceTable::new();
        let fx = t.on_host_command(
            &json!({"op":"look","look":{"skin":"oro","shape":"<b>","faces":"puntos","x":1}}),
            DuoMode::Relay,
        );
        assert_eq!(fx.to_guest[0]["action"], "look");
        assert_eq!(fx.to_guest[0]["who"], "host");
        assert_eq!(
            fx.to_guest[0]["look"],
            json!({"skin":"oro","faces":"puntos"})
        );
        let fx = t.on_guest_message(
            &json!({"type":"dice","action":"look","look":{"skin":"galaxia"}}),
            DuoMode::Relay,
        );
        assert_eq!(fx.to_host_ui[0]["event"], "dice");
        assert_eq!(fx.to_host_ui[0]["who"], "guest");
        let fx = t.open(DuoTurn::Host);
        assert_eq!(actions(&fx.to_guest), ["open", "look"]);
        assert_eq!(actions(&fx.to_host_ui), ["open", "look"]);
        assert!(sanitize_look(Some(&json!({"skin":""}))).is_none());
        let ev = guest_ui_event(&fx.to_guest[1]).unwrap();
        assert_eq!(ev["look"]["skin"], "oro");
        let msg = guest_command_message(&json!({"op":"look","look":{"skin":"neon"}})).unwrap();
        assert_eq!(msg["action"], "look");
    }
}
