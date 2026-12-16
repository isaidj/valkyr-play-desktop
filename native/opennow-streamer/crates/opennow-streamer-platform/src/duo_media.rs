//! Desktop implementation of the Valkyr Duo guest media traits on top of `MediaRuntime`.

use std::sync::mpsc::{Sender, channel};
use std::thread;

use opennow_duo::media::{
    GuestInputSource, GuestMediaFeedback, GuestMediaRuntime, GuestMediaSession, GuestVideoCodec,
    GuestVideoFormat,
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
        format: GuestVideoFormat,
        feedback: Sender<GuestMediaFeedback>,
    ) -> Result<Box<dyn GuestMediaSession>, String> {
        let (fb_tx, fb_rx) = channel();
        // The host's stream decides bit depth, chroma and HDR (read from its SPS); a host on a
        // 10-bit or HDR session no longer decodes as 8-bit SDR here.
        let color_quality = match (format.bit_depth >= 10, format.yuv444) {
            (true, true) => MediaColorQuality::TenBit444,
            (true, false) => MediaColorQuality::TenBit420,
            (false, true) => MediaColorQuality::EightBit444,
            (false, false) => MediaColorQuality::EightBit420,
        };
        let cfg = MediaStreamConfig {
            codec: match codec {
                GuestVideoCodec::H264 => MediaVideoCodec::H264,
                GuestVideoCodec::H265 => MediaVideoCodec::H265,
                GuestVideoCodec::Av1 => MediaVideoCodec::Av1,
            },
            color_quality,
            hdr: format.hdr_pq,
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
                        MediaFeedback::RequestKeyframe { .. } => {
                            GuestMediaFeedback::RequestKeyframe
                        }
                        MediaFeedback::PlaybackStarted { .. } => {
                            GuestMediaFeedback::PlaybackStarted
                        }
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
