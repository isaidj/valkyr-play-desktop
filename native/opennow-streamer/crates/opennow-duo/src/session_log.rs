//! One JSON-lines file per Duo session, on the host and on the guest, so a bad session can be
//! analysed afterwards: every Duo event with its payload, plus a stats sample every 2 s (what the
//! host forwarded, what the guest received, the link as str0m sees it).
//!
//! The guest also sends its samples to the host over the data channel (`guest_stats`), so the
//! host's file holds both sides of the session on one clock.
//!
//! Files: `<log dir>/duo-<role>-<YYYYMMDD-HHMMSS>.jsonl`; the oldest are deleted past
//! [`KEEP_FILES`]. Nothing is written until the app calls [`set_log_dir`].

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use opennow_streamer_transport::valkyr_duo_rtc::DuoLinkStats;
use serde_json::{Value, json};

use crate::host::DuoEventCallback;

/// Session files kept per directory (host and guest files together).
const KEEP_FILES: usize = 40;

/// Wire `type` of the guest's periodic stats sample, logged by the host.
pub const GUEST_STATS_MESSAGE_TYPE: &str = "guest_stats";

fn log_dir_slot() -> &'static Mutex<Option<PathBuf>> {
    static DIR: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
    DIR.get_or_init(|| Mutex::new(None))
}

/// Where session files go. Called once by the app (desktop: next to native-streamer.log;
/// Android: the app's files dir).
pub fn set_log_dir(dir: impl Into<PathBuf>) {
    if let Ok(mut slot) = log_dir_slot().lock() {
        *slot = Some(dir.into());
    }
}

pub fn log_dir() -> Option<PathBuf> {
    log_dir_slot().lock().ok().and_then(|slot| slot.clone())
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `YYYYMMDD-HHMMSS` in UTC, without a date crate.
fn utc_stamp(unix_s: u64) -> String {
    let days = (unix_s / 86_400) as i64;
    let secs = unix_s % 86_400;
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        secs / 3600,
        (secs / 60) % 60,
        secs % 60
    )
}

fn prune(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("duo-") && n.ends_with(".jsonl"))
        })
        .collect();
    if files.len() <= KEEP_FILES {
        return;
    }
    // Names embed the start time, so name order is age order.
    files.sort();
    let excess = files.len() - KEEP_FILES;
    for old in files.into_iter().take(excess) {
        let _ = fs::remove_file(old);
    }
}

struct Inner {
    out: BufWriter<File>,
    lines_since_flush: u32,
}

/// A session's log file. Cheap to clone; all clones write to the same file.
#[derive(Clone)]
pub struct DuoSessionLog {
    inner: Option<Arc<Mutex<Inner>>>,
    started: Instant,
}

impl DuoSessionLog {
    /// A log that writes nothing (no directory configured, or the file could not be opened).
    pub fn disabled() -> Self {
        Self {
            inner: None,
            started: Instant::now(),
        }
    }

    /// Opens `duo-<role>-<stamp>.jsonl` in the configured directory.
    pub fn open(role: &str) -> Self {
        let Some(dir) = log_dir() else {
            return Self::disabled();
        };
        if fs::create_dir_all(&dir).is_err() {
            return Self::disabled();
        }
        prune(&dir);
        let stamp = utc_stamp(unix_ms() / 1000);
        let mut path = dir.join(format!("duo-{role}-{stamp}.jsonl"));
        let mut n = 1;
        while path.exists() {
            n += 1;
            path = dir.join(format!("duo-{role}-{stamp}-{n}.jsonl"));
        }
        let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) else {
            return Self::disabled();
        };
        let log = Self {
            inner: Some(Arc::new(Mutex::new(Inner {
                out: BufWriter::new(file),
                lines_since_flush: 0,
            }))),
            started: Instant::now(),
        };
        log.write(
            "session-start",
            json!({
                "role": role,
                "os": std::env::consts::OS,
                "engineVersion": env!("CARGO_PKG_VERSION"),
                "file": path.display().to_string(),
            }),
        );
        log
    }

    pub fn is_enabled(&self) -> bool {
        self.inner.is_some()
    }

    /// Appends one line: `{"t":unix_ms,"el":ms_since_start,"k":kind, ...fields}`.
    pub fn write(&self, kind: &str, fields: Value) {
        let Some(inner) = self.inner.as_ref() else {
            return;
        };
        let mut line = json!({
            "t": unix_ms(),
            "el": self.started.elapsed().as_millis() as u64,
            "k": kind,
        });
        if let (Some(obj), Value::Object(extra)) = (line.as_object_mut(), fields) {
            for (key, value) in extra {
                obj.insert(key, value);
            }
        }
        let Ok(mut inner) = inner.lock() else {
            return;
        };
        let _ = serde_json::to_writer(&mut inner.out, &line);
        let _ = inner.out.write_all(b"\n");
        inner.lines_since_flush += 1;
        // Flush often enough that a crash or a killed app still leaves the useful part.
        if inner.lines_since_flush >= 8 || kind != "stats" {
            let _ = inner.out.flush();
            inner.lines_since_flush = 0;
        }
    }

    /// Wraps an event callback so every event is also logged (kind `event`).
    pub fn wrap_events(&self, emit: DuoEventCallback) -> DuoEventCallback {
        if !self.is_enabled() {
            return emit;
        }
        let log = self.clone();
        Arc::new(move |event: Value| {
            log.write("event", json!({ "event": event }));
            emit(event);
        })
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let _ = self.out.flush();
    }
}

/// str0m's view of the link, for a stats line.
pub fn link_stats_json(stats: &DuoLinkStats) -> Value {
    json!({
        "route": if stats.relayed { "relay" } else { "direct" },
        "local": stats.local_addr.map(|a| a.to_string()),
        "remote": stats.remote_addr.map(|a| a.to_string()),
        "rttMs": stats.rtt_ms,
        "iceRttMs": stats.ice_rtt_ms,
        "egressLoss": stats.egress_loss,
        "ingressLoss": stats.ingress_loss,
        "peerBytesTx": stats.peer_bytes_tx,
        "peerBytesRx": stats.peer_bytes_rx,
        "videoBytes": stats.video_bytes,
        "videoPackets": stats.video_packets,
        "videoNacks": stats.video_nacks,
        "videoPlis": stats.video_plis,
        "videoFirs": stats.video_firs,
        "videoLoss": stats.video_loss,
        "videoJitter": stats.video_jitter,
    })
}

/// Counters over one stats window, reset after each sample.
#[derive(Debug, Default, Clone)]
pub struct MediaWindow {
    pub video_frames: u64,
    pub video_bytes: u64,
    pub keyframes: u64,
    /// Host: video frames not sent because the guest's path was draining.
    /// Guest: video frames that arrived after a gap (not contiguous).
    pub video_skipped: u64,
    pub audio_frames: u64,
    pub max_frame_bytes: u64,
}

impl MediaWindow {
    pub fn video(&mut self, bytes: usize, keyframe: bool) {
        self.video_frames += 1;
        self.video_bytes += bytes as u64;
        self.max_frame_bytes = self.max_frame_bytes.max(bytes as u64);
        if keyframe {
            self.keyframes += 1;
        }
    }

    /// Fields for a stats line over a window of `secs` seconds.
    pub fn to_json(&self, secs: f64) -> Value {
        let secs = secs.max(0.001);
        json!({
            "fps": (self.video_frames as f64 / secs * 10.0).round() / 10.0,
            "videoMbps": (self.video_bytes as f64 * 8.0 / secs / 1e5).round() / 10.0,
            "videoKbps": (self.video_bytes as f64 * 8.0 / secs / 1000.0).round() as u64,
            "videoFrames": self.video_frames,
            "keyframes": self.keyframes,
            "videoSkipped": self.video_skipped,
            "audioFrames": self.audio_frames,
            "maxFrameKB": self.max_frame_bytes / 1024,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_is_civil_utc() {
        assert_eq!(utc_stamp(0), "19700101-000000");
        // 2026-12-17 03:05:09 UTC
        assert_eq!(utc_stamp(1_797_476_709), "20261217-030509");
    }

    #[test]
    fn writes_lines_and_prunes_old_files() {
        let dir = std::env::temp_dir().join(format!("duo-log-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for i in 0..(KEEP_FILES + 3) {
            fs::write(dir.join(format!("duo-host-20000101-0000{i:02}.jsonl")), b"").unwrap();
        }
        set_log_dir(&dir);
        let log = DuoSessionLog::open("host");
        assert!(log.is_enabled());
        log.write("stats", json!({ "fps": 60 }));
        drop(log);
        let count = fs::read_dir(&dir).unwrap().count();
        assert!(count <= KEEP_FILES + 1, "{count}");
        let newest = fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .max()
            .unwrap();
        let text = fs::read_to_string(newest).unwrap();
        let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines[0]["k"], "session-start");
        assert_eq!(lines[1]["k"], "stats");
        assert_eq!(lines[1]["fps"], 60);
        let _ = fs::remove_dir_all(&dir);
    }
}
