//! Valkyr Duo: sharing one GeForce NOW session with a second person.
//!
//! Platform-neutral on purpose: the desktop engine and the Android engine both build it.
//! `tap` carries encoded frames from the GFN session to the Duo host; `arbiter` decides whose
//! input reaches the game.

#[cfg(target_os = "macos")]
mod adaptive;
pub mod arbiter;
pub mod commands;
#[cfg(target_os = "macos")]
pub mod encoder;
pub mod dice;
pub mod guest;
pub mod handoff;
pub mod host;
pub mod input_packet;
pub mod latency;
pub mod media;
pub mod session_log;
pub mod tap;
pub mod video_format;

pub use arbiter::{
    DUO_GUEST_WATCHDOG_TIMEOUT, DuoGamepadState, DuoInputArbiter, DuoMode, DuoTurn,
    fuse_copilot_gamepads, fuse_stick_pair, is_dangerous_guest_key,
};
pub use tap::{DuoEncodedFrame, DuoMediaSubscription};
