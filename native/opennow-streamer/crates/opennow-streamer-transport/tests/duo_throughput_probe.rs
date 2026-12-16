//! Diagnostic probe (ignored by default): host -> guest throughput, frame latency and DC RTT
//! with the same loop shape as opennow-duo host/guest.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use opennow_streamer_transport::valkyr_duo_rtc::*;

fn frame(size: usize, key: bool) -> Arc<[u8]> {
    let mut v = vec![0u8, 0, 0, 1, 0x67, 0x42, 0xe0, 0x1f, 0x8d, 0x8d, 0x40, 0x28, 0x02, 0xdd];
    v.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80]);
    v.extend_from_slice(&[0, 0, 0, 1, if key { 0x65 } else { 0x41 }]);
    while v.len() < size {
        v.push(0xAB);
    }
    Arc::from(v)
}

fn epoch_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

#[test]
#[ignore]
fn duo_probe() {
    let mbps: f64 = std::env::var("PROBE_MBPS").ok().and_then(|v| v.parse().ok()).unwrap_or(40.0);
    let fps: f64 = std::env::var("PROBE_FPS").ok().and_then(|v| v.parse().ok()).unwrap_or(120.0);
    let secs: u64 = std::env::var("PROBE_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    let frame_bytes = (mbps * 1e6 / 8.0 / fps) as usize;

    let (mut host, offer) = ValkyrDuoRtcHost::create_offer(false).unwrap();
    let (mut guest, answer) = ValkyrDuoRtcGuest::accept_offer(&offer, false).unwrap();
    host.accept_answer(&answer).unwrap();

    // handshake
    let t0 = Instant::now();
    while !(host.is_data_channel_open() && guest.is_data_channel_open()) {
        let _ = host.poll();
        let _ = guest.poll();
        std::thread::sleep(Duration::from_millis(2));
        assert!(t0.elapsed() < Duration::from_secs(5));
    }
    println!("connected; frame_bytes={frame_bytes} fps={fps}");

    let stop = Arc::new(AtomicBool::new(false));
    let stop_g = stop.clone();
    let start_ref = Instant::now();
    let guest_thread = std::thread::spawn(move || {
        let mut lat: Vec<u64> = Vec::new();
        let mut frames = 0u64;
        let mut bytes = 0u64;
        let mut non_contig = 0u64;
        let mut rtts: Vec<u64> = Vec::new();
        while !stop_g.load(Ordering::Relaxed) {
            for ev in guest.poll() {
                match ev {
                    DuoGuestRtcEvent::MediaFrame(f) => {
                        let stall: u64 = std::env::var("PROBE_STALL_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
                        if stall > 0 && f.codec != DuoMediaCodec::Opus { std::thread::sleep(Duration::from_millis(stall)); }
                        if f.codec != DuoMediaCodec::Opus {
                            let sent_at = Duration::from_secs_f64(f.timestamp as f64 / 90_000.0);
                            lat.push(start_ref.elapsed().saturating_sub(sent_at).as_millis() as u64);
                        }
                        frames += 1;
                        bytes += f.data.len() as u64;
                        if !f.contiguous { non_contig += 1; }
                    }
                    DuoGuestRtcEvent::DataChannelMessage(t) => {
                        if let Some(ts) = t.strip_prefix("ping:") {
                            let _ = guest.send_text(&format!("pong:{ts}"));
                        }
                    }
                    _ => {}
                }
            }
            rtts.len();
            std::thread::sleep(Duration::from_millis(4));
        }
        let n = lat.len().max(1);
        let q = |a: usize, b: usize| { let sl = &lat[a.min(lat.len())..b.min(lat.len())]; if sl.is_empty() {0} else { sl.iter().sum::<u64>() / sl.len() as u64 } };
        println!("frame latency ms: first10%={} mid={} last10%={} max={}", q(0, n/10), q(n*45/100, n*55/100), q(n*9/10, n), lat.iter().max().copied().unwrap_or(0));
        (frames, bytes, non_contig)
    });

    let start = start_ref;
    let interval = Duration::from_secs_f64(1.0 / fps);
    let mut next_frame = start;
    let mut sent = 0u64;
    let mut ts: u64 = 0;
    let mut last_ping = start;
    let mut rtts = Vec::new();
    let mut polls = 0u64;
    while start.elapsed() < Duration::from_secs(secs) {
        let now = Instant::now();
        if now >= next_frame {
            let key = sent % (fps as u64 * 2) == 0;
            host.write_media_frame(DuoMediaCodec::H264, frame(if key { frame_bytes * 6 } else { frame_bytes }, key), ts, 90_000, key);
            ts += (90_000.0 / fps) as u64;
            sent += 1;
            next_frame += interval;
        }
        for ev in host.poll() {
            if let DuoRtcEvent::DataChannelMessage(t) = ev
                && let Some(v) = t.strip_prefix("pong:")
            {
                rtts.push(epoch_ms() - v.parse::<u64>().unwrap());
            }
        }
        polls += 1;
        if now.duration_since(last_ping) >= Duration::from_secs(1) {
            last_ping = now;
            host.send_text(&format!("ping:{}", epoch_ms()));
        }
        let wait = next_frame.saturating_duration_since(Instant::now()).min(Duration::from_millis(4));
        std::thread::sleep(wait);
    }
    // drain
    let drain_start = Instant::now();
    while drain_start.elapsed() < Duration::from_secs(2) {
        let _ = host.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    stop.store(true, Ordering::Relaxed);
    let (frames, bytes, nc) = guest_thread.join().unwrap();
    println!(
        "sent={sent} host_polls={polls} recv_frames={frames} recv_mbps={:.1} non_contiguous={nc} rtts_ms={:?}",
        bytes as f64 * 8.0 / 1e6 / secs as f64,
        rtts
    );
}
