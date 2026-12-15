//! GFN input packets (the NVST/WebRTC input channel wire format) built from captured input.
//! Shared so the desktop and the Android engine send byte-identical input.

use std::sync::OnceLock;

use opennow_media_types::CapturedInput;

/// Encodes one input event; meta inputs (guide, screenshot, recording, shortcuts) encode to nothing.
pub fn captured_input_packet(input: CapturedInput, timestamp_us: u64) -> Vec<u8> {
    match input {
        CapturedInput::Text(_) => unreachable!("text uses typed transport submission"),
        CapturedInput::Key {
            virtual_key,
            modifiers,
            pressed,
        } => {
            let mut packet = Vec::with_capacity(18);
            packet.extend_from_slice(&(if pressed { 3_u32 } else { 4_u32 }).to_le_bytes());
            packet.extend_from_slice(&virtual_key.to_be_bytes());
            packet.extend_from_slice(&modifiers.to_be_bytes());
            packet.extend_from_slice(&0_u16.to_be_bytes());
            packet.extend_from_slice(&timestamp_us.to_be_bytes());
            packet
        }
        CapturedInput::MouseMove { delta_x, delta_y } => {
            let (delta_x, delta_y) = tune_relative_mouse(delta_x, delta_y, input_tuning());
            let mut packet = Vec::with_capacity(22);
            packet.extend_from_slice(&7_u32.to_le_bytes());
            packet.extend_from_slice(&delta_x.to_be_bytes());
            packet.extend_from_slice(&delta_y.to_be_bytes());
            packet.extend_from_slice(&[0; 6]);
            packet.extend_from_slice(&timestamp_us.to_be_bytes());
            packet
        }
        CapturedInput::MouseAbsolute {
            x,
            y,
            width,
            height,
        } => {
            let mut packet = Vec::with_capacity(26);
            packet.extend_from_slice(&5_u32.to_le_bytes());
            packet.extend_from_slice(&x.to_be_bytes());
            packet.extend_from_slice(&y.to_be_bytes());
            packet.extend_from_slice(&0_u16.to_be_bytes());
            packet.extend_from_slice(&width.to_be_bytes());
            packet.extend_from_slice(&height.to_be_bytes());
            packet.extend_from_slice(&0_u32.to_be_bytes());
            packet.extend_from_slice(&timestamp_us.to_be_bytes());
            packet
        }
        CapturedInput::MouseButton { button, pressed } => {
            let mut packet = Vec::with_capacity(18);
            packet.extend_from_slice(&(if pressed { 8_u32 } else { 9_u32 }).to_le_bytes());
            packet.extend_from_slice(&[button, 0]);
            packet.extend_from_slice(&[0; 4]);
            packet.extend_from_slice(&timestamp_us.to_be_bytes());
            packet
        }
        CapturedInput::MouseWheel { delta_x, delta_y } => {
            let mut packet = Vec::with_capacity(22);
            packet.extend_from_slice(&10_u32.to_le_bytes());
            packet.extend_from_slice(&delta_x.to_be_bytes());
            packet.extend_from_slice(&delta_y.to_be_bytes());
            packet.extend_from_slice(&[0; 6]);
            packet.extend_from_slice(&timestamp_us.to_be_bytes());
            packet
        }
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
            let mut packet = Vec::with_capacity(38);
            packet.extend_from_slice(&12_u32.to_le_bytes());
            packet.extend_from_slice(&26_u16.to_le_bytes());
            packet.extend_from_slice(&u16::from(controller_id & 0x03).to_le_bytes());
            packet.extend_from_slice(&bitmap.to_le_bytes());
            packet.extend_from_slice(&20_u16.to_le_bytes());
            packet.extend_from_slice(&buttons.to_le_bytes());
            packet.extend_from_slice(
                &(u16::from(left_trigger) | (u16::from(right_trigger) << 8)).to_le_bytes(),
            );
            packet.extend_from_slice(&left_stick_x.to_le_bytes());
            packet.extend_from_slice(&left_stick_y.to_le_bytes());
            packet.extend_from_slice(&right_stick_x.to_le_bytes());
            packet.extend_from_slice(&right_stick_y.to_le_bytes());
            packet.extend_from_slice(&0_u16.to_le_bytes());
            packet.extend_from_slice(&85_u16.to_le_bytes());
            packet.extend_from_slice(&0_u16.to_le_bytes());
            packet.extend_from_slice(&timestamp_us.to_le_bytes());
            packet
        }
        CapturedInput::Guide
        | CapturedInput::Screenshot
        | CapturedInput::RecordingToggle
        | CapturedInput::Shortcut(_) => Vec::new(),
    }
}

#[derive(Debug, Clone, Copy)]
pub struct InputTuning {
    pub sensitivity: f64,
    pub acceleration_percent: f64,
}

pub fn input_tuning() -> InputTuning {
    static TUNING: OnceLock<InputTuning> = OnceLock::new();
    *TUNING.get_or_init(|| InputTuning {
        sensitivity: std::env::var("OPENNOW_MOUSE_SENSITIVITY")
            .ok()
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(1.0)
            .clamp(0.1, 3.0),
        acceleration_percent: std::env::var("OPENNOW_MOUSE_ACCELERATION")
            .ok()
            .and_then(|value| value.parse::<f64>().ok())
            .unwrap_or(1.0)
            .clamp(1.0, 150.0),
    })
}

pub fn tune_relative_mouse(delta_x: i16, delta_y: i16, tuning: InputTuning) -> (i16, i16) {
    let mut x = f64::from(delta_x) * tuning.sensitivity;
    let mut y = f64::from(delta_y) * tuning.sensitivity;
    if tuning.acceleration_percent > 1.0 {
        let speed = x.hypot(y);
        let strength = (tuning.acceleration_percent - 1.0) / 149.0;
        // Match the legacy client curve: preserve low-speed precision and cap
        // the maximum turn boost at 60% for the 150% setting.
        let factor = 1.0 + (0.6 * strength).min(speed / 50.0 * strength);
        x *= factor;
        y *= factor;
    }
    let clamp = |value: f64| {
        value
            .round()
            .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
    };
    (clamp(x), clamp(y))
}
