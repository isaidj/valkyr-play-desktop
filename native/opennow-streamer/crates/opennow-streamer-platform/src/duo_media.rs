//! Desktop implementation of the Valkyr Duo guest media traits on top of `MediaRuntime`.

use std::sync::mpsc::{Sender, channel};
use std::thread;

use opennow_duo::media::{
    GuestInputSource, GuestMediaFeedback, GuestMediaRuntime, GuestMediaSession, GuestVideoCodec,
};
use opennow_media_types::{CapturedInput, EncodedFrame};

use crate::{
    CapturedInputQueue, MediaColorQuality, MediaFeedback, MediaRuntime, MediaSession,
    MediaStreamConfig, MediaVideoCodec, StreamShortcutBindings,
};

impl GuestMediaRuntime for MediaRuntime {
    fn start(
        &self,
        codec: GuestVideoCodec,
        feedback: Sender<GuestMediaFeedback>,
    ) -> Result<Box<dyn GuestMediaSession>, String> {
        let (fb_tx, fb_rx) = channel();
        // Same stream shape the guest always asked the desktop runtime for.
        let cfg = MediaStreamConfig {
            codec: match codec {
                GuestVideoCodec::H264 => MediaVideoCodec::H264,
                GuestVideoCodec::H265 => MediaVideoCodec::H265,
                GuestVideoCodec::Av1 => MediaVideoCodec::Av1,
            },
            color_quality: MediaColorQuality::EightBit420,
            hdr: false,
            width: 1920,
            height: 1080,
            fps: 60,
            bitrate_bps: 25_000_000,
            cloud_gsync: false,
            shortcuts: StreamShortcutBindings::default(),
        };
        let session = MediaRuntime::start(self, fb_tx, cfg)?;
        // Ends when the session drops its sender or the guest stops listening.
        let _ = thread::Builder::new()
            .name("valkyr-duo-guest-feedback".to_owned())
            .spawn(move || {
                while let Ok(fb) = fb_rx.recv() {
                    let mapped = match fb {
                        MediaFeedback::RequestKeyframe { .. } => GuestMediaFeedback::RequestKeyframe,
                        MediaFeedback::PlaybackStarted { .. } => GuestMediaFeedback::PlaybackStarted,
                        _ => continue,
                    };
                    if feedback.send(mapped).is_err() {
                        break;
                    }
                }
            });
        Ok(Box::new(session))
    }
}

impl GuestMediaSession for MediaSession {
    fn push(&self, frame: EncodedFrame) {
        let _ = self.sink().push(frame);
    }

    fn stop(self: Box<Self>) {
        MediaSession::stop(*self);
    }
}

impl GuestInputSource for CapturedInputQueue {
    fn take(&self) -> Option<CapturedInput> {
        CapturedInputQueue::take(self)
    }

    fn clear(&self) {
        CapturedInputQueue::clear(self);
    }
}
