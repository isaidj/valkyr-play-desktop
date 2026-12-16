//! Live check against a real TURN server (ignored by default; needs network).
//! DUO_ICE_URL=https://<relay>/api/ice cargo test -p opennow-streamer-transport --release --test duo_turn_live -- --ignored --nocapture
use std::net::UdpSocket;
use std::time::Duration;

use opennow_streamer_transport::valkyr_duo_turn::{TurnClient, parse_turn_servers};

#[test]
#[ignore]
fn allocates_on_the_announced_turn_server() {
    let ice: serde_json::Value = serde_json::from_str(&std::env::var("DUO_ICE_JSON").expect("DUO_ICE_JSON")).unwrap();
    let servers = parse_turn_servers(&ice["iceServers"]);
    assert!(!servers.is_empty(), "no UDP turn: servers announced");
    let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
    let started = std::time::Instant::now();
    let turn = TurnClient::allocate(&socket, &servers, Duration::from_millis(1500)).expect("allocation");
    println!("relayed={} server={} in {:?}", turn.relayed(), turn.server(), started.elapsed());
}

/// Host and guest talking only through the TURN relay (no host/srflx candidates).
#[test]
#[ignore]
fn host_and_guest_connect_through_the_relay_only() {
    use opennow_streamer_transport::valkyr_duo_rtc::*;
    use opennow_streamer_transport::valkyr_duo_turn::set_announced_ice_servers;
    use std::time::Instant;
    let ice: serde_json::Value = serde_json::from_str(&std::env::var("DUO_ICE_JSON").expect("DUO_ICE_JSON")).unwrap();
    set_announced_ice_servers(&ice["iceServers"]);
    unsafe { std::env::set_var("VALKYR_DUO_FORCE_RELAY", "1") };
    let (mut host, offer) = ValkyrDuoRtcHost::create_offer(true).expect("offer");
    assert!(offer.contains("typ relay"), "offer must carry the relay candidate:\n{offer}");
    let (mut guest, answer) = ValkyrDuoRtcGuest::accept_offer(&offer, true).expect("answer");
    assert!(answer.contains("typ relay"));
    host.accept_answer(&answer).unwrap();
    let t0 = Instant::now();
    let mut sent_at = None;
    let mut rtt = None;
    let mut rtts = Vec::new();
    while t0.elapsed() < std::time::Duration::from_secs(20) && rtts.len() < 10 {
        for ev in host.poll() {
            if let DuoRtcEvent::DataChannelMessage(t) = ev
                && t == "pong"
            {
                rtt = sent_at.map(|s: Instant| s.elapsed());
                if let Some(r) = rtt { rtts.push(r.as_millis()); }
                host.send_text("ping");
                sent_at = Some(Instant::now());
            }
        }
        for ev in guest.poll() {
            if let DuoGuestRtcEvent::DataChannelMessage(t) = ev
                && t == "ping"
            {
                guest.send_text("pong");
            }
        }
        if sent_at.is_none() && host.is_data_channel_open() && guest.is_data_channel_open() {
            println!("data channel open through TURN after {:?}", t0.elapsed());
            host.send_text("ping");
            sent_at = Some(Instant::now());
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    println!("relay round trips ms: {rtts:?}");
    assert!(rtt.is_some(), "no data-channel round trip through the relay");
}
