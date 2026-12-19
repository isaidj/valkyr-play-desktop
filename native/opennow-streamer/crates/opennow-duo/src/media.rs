//! What the Duo guest needs from the platform to show the host's video and read local input.
//! The desktop implements these on top of its media runtime; Android on top of MediaCodec.

use std::sync::mpsc::Sender;

use opennow_media_types::{CapturedInput, EncodedFrame};

pub use crate::video_format::GuestVideoFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestVideoCodec {
    H264,
    H265,
    Av1,
}

impl GuestVideoCodec {
    pub const fn label(self) -> &'static str {
        match self {
            Self::H264 => "h264",
            Self::H265 => "h265",
            Self::Av1 => "av1",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestMediaFeedback {
    /// The decoder lost its reference picture and needs a keyframe from the host.
    RequestKeyframe,
    /// The first picture reached the screen.
    PlaybackStarted,
}

/// Starts a decoder for the host's video. One session per codec and format; a change of either
/// starts a new one. `format` is read from the stream's parameter sets (see `video_format`).
pub trait GuestMediaRuntime: Send + Sync {
    fn start(
        &self,
        codec: GuestVideoCodec,
        format: GuestVideoFormat,
        feedback: Sender<GuestMediaFeedback>,
    ) -> Result<Box<dyn GuestMediaSession>, String>;
}

pub trait GuestMediaSession: Send {
    fn decoder_stats(&self) -> Option<serde_json::Value> { None }
    /// Video frames and Opus audio packets, in arrival order.
    fn push(&self, frame: EncodedFrame);
    /// Called for an in-room change of codec or parameter sets, never on handoff.
    fn reconfigure(self: Box<Self>) {
        self.stop();
    }
    fn stop(self: Box<Self>);
}

/// The guest's own controller, keyboard and mouse.
pub trait GuestInputSource: Send + Sync {
    fn take(&self) -> Option<CapturedInput>;
    fn clear(&self);
}
