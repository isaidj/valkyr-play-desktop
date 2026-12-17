use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use opennow_media_types::CapturedInput;

pub const DUO_GUEST_WATCHDOG_TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuoMode {
    Relay,
    CoPilot,
    Player2,
}

impl DuoMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Relay => "relay",
            Self::CoPilot => "copilot",
            Self::Player2 => "player2",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "relay" => Some(Self::Relay),
            "copilot" => Some(Self::CoPilot),
            "player2" => Some(Self::Player2),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuoTurn {
    Host,
    Guest,
}

impl DuoTurn {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Guest => "guest",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "host" => Some(Self::Host),
            "guest" => Some(Self::Guest),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DuoGamepadState {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_stick_x: i16,
    pub left_stick_y: i16,
    pub right_stick_x: i16,
    pub right_stick_y: i16,
}

impl DuoGamepadState {
    pub const NEUTRAL: Self = Self {
        buttons: 0,
        left_trigger: 0,
        right_trigger: 0,
        left_stick_x: 0,
        left_stick_y: 0,
        right_stick_x: 0,
        right_stick_y: 0,
    };

    pub fn is_neutral(self) -> bool {
        self == Self::NEUTRAL
    }

    pub fn to_captured_input(self, controller_id: u8, bitmap: u16) -> CapturedInput {
        CapturedInput::Gamepad {
            controller_id,
            bitmap,
            buttons: self.buttons,
            left_trigger: self.left_trigger,
            right_trigger: self.right_trigger,
            left_stick_x: self.left_stick_x,
            left_stick_y: self.left_stick_y,
            right_stick_x: self.right_stick_x,
            right_stick_y: self.right_stick_y,
        }
    }
}

/// Dominant-vector stick fusion for Co-Pilot mode (matches Web & Android implementations).
pub fn fuse_stick_pair(host_x: i16, host_y: i16, guest_x: i16, guest_y: i16) -> (i16, i16) {
    let h_mag = f64::from(host_x).hypot(f64::from(host_y));
    let g_mag = f64::from(guest_x).hypot(f64::from(guest_y));
    if h_mag >= g_mag {
        (host_x, host_y)
    } else {
        (guest_x, guest_y)
    }
}

pub fn fuse_copilot_gamepads(host: DuoGamepadState, guest: DuoGamepadState) -> DuoGamepadState {
    let (lx, ly) = fuse_stick_pair(
        host.left_stick_x,
        host.left_stick_y,
        guest.left_stick_x,
        guest.left_stick_y,
    );
    let (rx, ry) = fuse_stick_pair(
        host.right_stick_x,
        host.right_stick_y,
        guest.right_stick_x,
        guest.right_stick_y,
    );
    DuoGamepadState {
        buttons: host.buttons | guest.buttons,
        left_trigger: host.left_trigger.max(guest.left_trigger),
        right_trigger: host.right_trigger.max(guest.right_trigger),
        left_stick_x: lx,
        left_stick_y: ly,
        right_stick_x: rx,
        right_stick_y: ry,
    }
}

/// Blocks dangerous remote keyboard chords (Alt+F4, Win/Meta, Ctrl+Shift+Q, Ctrl+Alt+Del, Alt+Tab).
pub fn is_dangerous_guest_key(virtual_key: u16, modifiers: u16) -> bool {
    const SHIFT: u16 = 0x01;
    const CTRL: u16 = 0x02;
    const ALT: u16 = 0x04;
    const META: u16 = 0x08;
    if virtual_key == 0x5b || virtual_key == 0x5c || (modifiers & META) != 0 {
        return true;
    }
    if virtual_key == 0x73 && (modifiers & ALT) != 0 {
        return true;
    }
    if virtual_key == 0x51 && (modifiers & CTRL) != 0 && (modifiers & SHIFT) != 0 {
        return true;
    }
    if virtual_key == 0x2e && (modifiers & CTRL) != 0 && (modifiers & ALT) != 0 {
        return true;
    }
    if virtual_key == 0x09 && (modifiers & ALT) != 0 {
        return true;
    }
    false
}

#[derive(Debug)]
struct ArbiterState {
    mode: DuoMode,
    turn: DuoTurn,
    guest_connected: bool,
    allow_guest_kb_mouse: bool,
    host_bitmap: u16,
    host_gamepad: DuoGamepadState,
    guest_gamepad: DuoGamepadState,
    guest_last_seen: Option<Instant>,
    guest_held_keys: HashSet<u16>,
    guest_held_mouse_buttons: HashSet<u8>,
}

impl Default for ArbiterState {
    fn default() -> Self {
        Self {
            mode: DuoMode::Relay,
            turn: DuoTurn::Host,
            guest_connected: false,
            allow_guest_kb_mouse: false,
            host_bitmap: 0x0001,
            host_gamepad: DuoGamepadState::NEUTRAL,
            guest_gamepad: DuoGamepadState::NEUTRAL,
            guest_last_seen: None,
            guest_held_keys: HashSet::new(),
            guest_held_mouse_buttons: HashSet::new(),
        }
    }
}

impl ArbiterState {
    fn can_guest_control(&self) -> bool {
        if !self.guest_connected {
            return false;
        }
        match self.mode {
            DuoMode::Relay => self.turn == DuoTurn::Guest,
            DuoMode::CoPilot | DuoMode::Player2 => true,
        }
    }

    /// Something of the guest's is held down (pad, key or mouse button), so silence must release it.
    fn guest_holds_anything(&self) -> bool {
        !self.guest_gamepad.is_neutral()
            || !self.guest_held_keys.is_empty()
            || !self.guest_held_mouse_buttons.is_empty()
    }

    fn effective_bitmap(&self) -> u16 {
        let base = self.host_bitmap | 0x0001;
        if self.guest_connected && self.mode == DuoMode::Player2 {
            base | 0x0003
        } else {
            base
        }
    }

    fn drain_guest_releases(&mut self) -> Vec<CapturedInput> {
        let mut out = Vec::new();
        let bitmap = self.effective_bitmap();
        let was_active = !self.guest_gamepad.is_neutral();
        self.guest_gamepad = DuoGamepadState::NEUTRAL;
        self.guest_last_seen = None;

        if was_active {
            match self.mode {
                DuoMode::Relay => {
                    out.push(DuoGamepadState::NEUTRAL.to_captured_input(0, bitmap));
                }
                DuoMode::CoPilot => {
                    out.push(self.host_gamepad.to_captured_input(0, bitmap));
                }
                DuoMode::Player2 => {
                    out.push(DuoGamepadState::NEUTRAL.to_captured_input(1, bitmap));
                }
            }
        }

        for vk in self.guest_held_keys.drain() {
            out.push(CapturedInput::Key {
                virtual_key: vk,
                modifiers: 0,
                pressed: false,
            });
        }
        for button in self.guest_held_mouse_buttons.drain() {
            out.push(CapturedInput::MouseButton {
                button,
                pressed: false,
            });
        }
        out
    }
}

/// Thread-safe input arbiter shared between local Host inputs (`EmbeddedInputCapture`)
/// and remote Valkyr Duo Guest inputs.
#[derive(Debug, Default)]
pub struct DuoInputArbiter {
    active: AtomicBool,
    state: Mutex<ArbiterState>,
}

impl DuoInputArbiter {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub fn activate(&self, mode: DuoMode, turn: DuoTurn, allow_guest_kb_mouse: bool) {
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        s.mode = mode;
        s.turn = turn;
        s.allow_guest_kb_mouse = allow_guest_kb_mouse;
        s.guest_gamepad = DuoGamepadState::NEUTRAL;
        s.guest_last_seen = None;
        s.guest_held_keys.clear();
        s.guest_held_mouse_buttons.clear();
        self.active.store(true, Ordering::Release);
    }

    pub fn deactivate(&self) -> Vec<CapturedInput> {
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let releases = s.drain_guest_releases();
        s.guest_connected = false;
        s.turn = DuoTurn::Host;
        s.mode = DuoMode::Relay;
        self.active.store(false, Ordering::Release);
        releases
    }

    pub fn set_guest_connected(&self, connected: bool) -> Vec<CapturedInput> {
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        s.guest_connected = connected;
        if !connected {
            let releases = s.drain_guest_releases();
            s.turn = DuoTurn::Host;
            return releases;
        }
        Vec::new()
    }

    pub fn set_mode(&self, mode: DuoMode) -> Vec<CapturedInput> {
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if s.mode == mode {
            return Vec::new();
        }
        let releases = s.drain_guest_releases();
        s.mode = mode;
        releases
    }

    pub fn set_turn(&self, turn: DuoTurn) -> Vec<CapturedInput> {
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if s.turn == turn {
            return Vec::new();
        }
        let mut out = Vec::new();
        if turn == DuoTurn::Host {
            out.extend(s.drain_guest_releases());
        } else {
            // Release Host slot-0 neutral before Guest takes over in Relay mode
            if s.mode == DuoMode::Relay && !s.host_gamepad.is_neutral() {
                s.host_gamepad = DuoGamepadState::NEUTRAL;
                out.push(DuoGamepadState::NEUTRAL.to_captured_input(0, s.effective_bitmap()));
            }
        }
        s.turn = turn;
        out
    }

    pub fn set_allow_guest_kb_mouse(&self, allow: bool) -> Vec<CapturedInput> {
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        s.allow_guest_kb_mouse = allow;
        if !allow {
            let mut out = Vec::new();
            for vk in s.guest_held_keys.drain() {
                out.push(CapturedInput::Key {
                    virtual_key: vk,
                    modifiers: 0,
                    pressed: false,
                });
            }
            for button in s.guest_held_mouse_buttons.drain() {
                out.push(CapturedInput::MouseButton {
                    button,
                    pressed: false,
                });
            }
            return out;
        }
        Vec::new()
    }

    pub fn panic_handoff(&self) -> Vec<CapturedInput> {
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let releases = s.drain_guest_releases();
        s.turn = DuoTurn::Host;
        releases
    }

    /// Filter local Host inputs from Qt/SDL before submitting to GFN.
    pub fn filter_host_input(&self, input: CapturedInput) -> Option<CapturedInput> {
        if !self.is_active() {
            return Some(input);
        }
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match input {
            CapturedInput::Gamepad {
                controller_id,
                bitmap,
                buttons,
                left_trigger,
                right_trigger,
                left_stick_x,
                left_stick_y,
                right_stick_x,
                right_stick_y,
            } => {
                if controller_id == 0 {
                    s.host_bitmap = bitmap | 0x0001;
                    s.host_gamepad = DuoGamepadState {
                        buttons,
                        left_trigger,
                        right_trigger,
                        left_stick_x,
                        left_stick_y,
                        right_stick_x,
                        right_stick_y,
                    };
                }
                match s.mode {
                    DuoMode::Relay => {
                        if s.turn == DuoTurn::Guest && s.guest_connected {
                            // Suppress Host gamepad while Guest owns the controller
                            None
                        } else {
                            Some(CapturedInput::Gamepad {
                                controller_id,
                                bitmap,
                                buttons,
                                left_trigger,
                                right_trigger,
                                left_stick_x,
                                left_stick_y,
                                right_stick_x,
                                right_stick_y,
                            })
                        }
                    }
                    DuoMode::CoPilot => {
                        if controller_id == 0 && s.guest_connected {
                            let fused = fuse_copilot_gamepads(s.host_gamepad, s.guest_gamepad);
                            Some(fused.to_captured_input(0, s.effective_bitmap()))
                        } else {
                            Some(CapturedInput::Gamepad {
                                controller_id,
                                bitmap,
                                buttons,
                                left_trigger,
                                right_trigger,
                                left_stick_x,
                                left_stick_y,
                                right_stick_x,
                                right_stick_y,
                            })
                        }
                    }
                    DuoMode::Player2 => Some(CapturedInput::Gamepad {
                        controller_id,
                        bitmap: s.effective_bitmap(),
                        buttons,
                        left_trigger,
                        right_trigger,
                        left_stick_x,
                        left_stick_y,
                        right_stick_x,
                        right_stick_y,
                    }),
                }
            }
            CapturedInput::Key { .. }
            | CapturedInput::MouseMove { .. }
            | CapturedInput::MouseAbsolute { .. }
            | CapturedInput::MouseButton { .. }
            | CapturedInput::MouseWheel { .. } => {
                if s.mode == DuoMode::Relay && s.turn == DuoTurn::Guest && s.guest_connected {
                    // Prevent accidental Host keyboard/mouse bumps while Guest plays
                    None
                } else {
                    Some(input)
                }
            }
            // Local actions (Guide, Screenshot, Recording, Shortcuts, Text) always pass
            other => Some(other),
        }
    }

    pub fn submit_guest_gamepad(
        &self,
        pad: DuoGamepadState,
        now: Instant,
    ) -> Option<CapturedInput> {
        if !self.is_active() {
            return None;
        }
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !s.can_guest_control() {
            return None;
        }
        s.guest_gamepad = pad;
        s.guest_last_seen = if s.guest_holds_anything() {
            Some(now)
        } else {
            None
        };
        let bitmap = s.effective_bitmap();
        match s.mode {
            DuoMode::Relay => Some(pad.to_captured_input(0, bitmap)),
            DuoMode::CoPilot => {
                let fused = fuse_copilot_gamepads(s.host_gamepad, pad);
                Some(fused.to_captured_input(0, bitmap))
            }
            DuoMode::Player2 => Some(pad.to_captured_input(1, bitmap)),
        }
    }

    pub fn submit_guest_key(
        &self,
        virtual_key: u16,
        modifiers: u16,
        pressed: bool,
        now: Instant,
    ) -> Option<CapturedInput> {
        if !self.is_active() || is_dangerous_guest_key(virtual_key, modifiers) {
            return None;
        }
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !s.allow_guest_kb_mouse || !s.can_guest_control() {
            return None;
        }
        if pressed {
            s.guest_held_keys.insert(virtual_key);
            s.guest_last_seen = Some(now);
        } else {
            s.guest_held_keys.remove(&virtual_key);
        }
        Some(CapturedInput::Key {
            virtual_key,
            modifiers,
            pressed,
        })
    }

    pub fn submit_guest_mouse_rel(&self, dx: i16, dy: i16) -> Option<CapturedInput> {
        if !self.is_active() {
            return None;
        }
        let s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !s.allow_guest_kb_mouse || !s.can_guest_control() {
            return None;
        }
        Some(CapturedInput::MouseMove {
            delta_x: dx,
            delta_y: dy,
        })
    }

    pub fn submit_guest_mouse_btn(
        &self,
        button: u8,
        pressed: bool,
        now: Instant,
    ) -> Option<CapturedInput> {
        if !self.is_active() || !(1..=5).contains(&button) {
            return None;
        }
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !s.allow_guest_kb_mouse || !s.can_guest_control() {
            return None;
        }
        if pressed {
            s.guest_held_mouse_buttons.insert(button);
            s.guest_last_seen = Some(now);
        } else {
            s.guest_held_mouse_buttons.remove(&button);
        }
        Some(CapturedInput::MouseButton { button, pressed })
    }

    /// Absolute pointer (the game shows its cursor); width/height are the guest's video size.
    pub fn submit_guest_mouse_abs(
        &self,
        x: u16,
        y: u16,
        width: u16,
        height: u16,
    ) -> Option<CapturedInput> {
        if !self.is_active() {
            return None;
        }
        let s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !s.allow_guest_kb_mouse || !s.can_guest_control() {
            return None;
        }
        Some(CapturedInput::MouseAbsolute {
            x,
            y,
            width,
            height,
        })
    }

    pub fn submit_guest_mouse_wheel(&self, dx: i16, dy: i16) -> Option<CapturedInput> {
        if !self.is_active() {
            return None;
        }
        let s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !s.allow_guest_kb_mouse || !s.can_guest_control() {
            return None;
        }
        Some(CapturedInput::MouseWheel {
            delta_x: dx,
            delta_y: dy,
        })
    }

    /// Any sign of life from the guest (ping, keep-alive, mouse motion) keeps its held keys and
    /// buttons down; without it the watchdog would let go of a key held longer than its timeout.
    pub fn note_guest_alive(&self, now: Instant) {
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if s.guest_holds_anything() {
            s.guest_last_seen = Some(now);
        }
    }

    /// Safety watchdog: releases held Guest sticks/buttons/keys if Guest goes silent >1.5s.
    pub fn watchdog_tick(&self, now: Instant) -> Vec<CapturedInput> {
        if !self.is_active() {
            return Vec::new();
        }
        let mut s = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let expired = s
            .guest_last_seen
            .is_some_and(|seen| now.saturating_duration_since(seen) >= DUO_GUEST_WATCHDOG_TIMEOUT);
        if expired {
            s.drain_guest_releases()
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_mode_enforces_exclusive_turn_and_panic_resets_guest() {
        let arbiter = DuoInputArbiter::new();
        let t0 = Instant::now();
        arbiter.activate(DuoMode::Relay, DuoTurn::Host, false);
        arbiter.set_guest_connected(true);

        // Host turn: Guest ignored
        let guest_pad = DuoGamepadState {
            buttons: 0x1000,
            left_stick_y: 32000,
            ..Default::default()
        };
        assert!(arbiter.submit_guest_gamepad(guest_pad, t0).is_none());

        // Pass turn to Guest
        arbiter.set_turn(DuoTurn::Guest);
        // Host input suppressed
        assert!(
            arbiter
                .filter_host_input(
                    DuoGamepadState {
                        buttons: 0x2000,
                        ..Default::default()
                    }
                    .to_captured_input(0, 1)
                )
                .is_none()
        );
        // Guest input delivered to slot 0
        let delivered = arbiter.submit_guest_gamepad(guest_pad, t0).unwrap();
        assert_eq!(delivered, guest_pad.to_captured_input(0, 1));

        // Panic handoff immediately zeroes slot 0 and restores Host turn
        let releases = arbiter.panic_handoff();
        assert_eq!(
            releases,
            vec![DuoGamepadState::NEUTRAL.to_captured_input(0, 1)]
        );
        assert!(arbiter.submit_guest_gamepad(guest_pad, t0).is_none());
    }

    #[test]
    fn copilot_mode_fuses_host_and_guest_into_slot_0() {
        let arbiter = DuoInputArbiter::new();
        let t0 = Instant::now();
        arbiter.activate(DuoMode::CoPilot, DuoTurn::Host, false);
        arbiter.set_guest_connected(true);

        let host_pad = DuoGamepadState {
            buttons: 0x1000,
            left_trigger: 100,
            left_stick_x: 20_000,
            ..Default::default()
        };
        let guest_pad = DuoGamepadState {
            buttons: 0x4000,
            right_trigger: 240,
            right_stick_y: 30_000,
            ..Default::default()
        };

        let _ = arbiter.filter_host_input(host_pad.to_captured_input(0, 1));
        let fused = arbiter.submit_guest_gamepad(guest_pad, t0).unwrap();
        assert_eq!(
            fused,
            DuoGamepadState {
                buttons: 0x5000,
                left_trigger: 100,
                right_trigger: 240,
                left_stick_x: 20_000,
                left_stick_y: 0,
                right_stick_x: 0,
                right_stick_y: 30_000,
            }
            .to_captured_input(0, 1)
        );
    }

    #[test]
    fn player2_mode_routes_guest_to_slot_1_with_dual_bitmap() {
        let arbiter = DuoInputArbiter::new();
        let t0 = Instant::now();
        arbiter.activate(DuoMode::Player2, DuoTurn::Host, false);
        arbiter.set_guest_connected(true);

        let guest_pad = DuoGamepadState {
            buttons: 0x8000,
            ..Default::default()
        };
        let p2 = arbiter.submit_guest_gamepad(guest_pad, t0).unwrap();
        assert_eq!(p2, guest_pad.to_captured_input(1, 0x0003));
    }

    #[test]
    fn watchdog_releases_stuck_guest_keys_and_gamepad_after_timeout() {
        let arbiter = DuoInputArbiter::new();
        let t0 = Instant::now();
        arbiter.activate(DuoMode::Relay, DuoTurn::Guest, true);
        arbiter.set_guest_connected(true);

        // Dangerous chords blocked
        assert!(arbiter.submit_guest_key(0x73, 0x04, true, t0).is_none()); // Alt+F4
        assert!(arbiter.submit_guest_key(0x57, 0x00, true, t0).is_some()); // W
        assert!(
            arbiter
                .submit_guest_gamepad(
                    DuoGamepadState {
                        buttons: 0x1000,
                        ..Default::default()
                    },
                    t0
                )
                .is_some()
        );

        assert!(
            arbiter
                .watchdog_tick(t0 + Duration::from_millis(500))
                .is_empty()
        );
        let releases = arbiter.watchdog_tick(t0 + Duration::from_millis(1600));
        assert!(releases.contains(&DuoGamepadState::NEUTRAL.to_captured_input(0, 1)));
        assert!(releases.contains(&CapturedInput::Key {
            virtual_key: 0x57,
            modifiers: 0,
            pressed: false,
        }));
    }

    #[test]
    fn guest_keep_alive_keeps_a_held_key_down_past_the_watchdog() {
        let arbiter = DuoInputArbiter::new();
        let t0 = Instant::now();
        arbiter.activate(DuoMode::CoPilot, DuoTurn::Host, true);
        arbiter.set_guest_connected(true);
        assert!(arbiter.submit_guest_key(0x57, 0, true, t0).is_some()); // hold W
        // A neutral pad from the guest's idle controller must not cancel the key's watchdog.
        assert!(
            arbiter
                .submit_guest_gamepad(DuoGamepadState::NEUTRAL, t0)
                .is_some()
        );
        for step in 1..=10_u64 {
            let t = t0 + Duration::from_millis(350 * step);
            arbiter.note_guest_alive(t);
            assert!(arbiter.watchdog_tick(t).is_empty(), "released at {step}");
        }
        // Silence after the last keep-alive still lets go of the key.
        let releases = arbiter.watchdog_tick(t0 + Duration::from_millis(3500 + 1600));
        assert!(releases.contains(&CapturedInput::Key {
            virtual_key: 0x57,
            modifiers: 0,
            pressed: false,
        }));
        // Nothing held: keep-alives do not arm the watchdog.
        arbiter.note_guest_alive(t0 + Duration::from_secs(6));
        assert!(
            arbiter
                .watchdog_tick(t0 + Duration::from_secs(9))
                .is_empty()
        );
    }
}
