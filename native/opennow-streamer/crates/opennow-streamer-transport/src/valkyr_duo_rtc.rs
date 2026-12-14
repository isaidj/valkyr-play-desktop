use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};

use str0m::channel::ChannelId;
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};
use str0m::change::{SdpAnswer, SdpPendingOffer};

const STUN_MAGIC_COOKIE: u32 = 0x2112_A442;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuoMediaCodec {
    H264,
    H265,
    Av1,
    Opus,
}

#[derive(Debug, Clone)]
pub enum DuoRtcEvent {
    IceConnected,
    IceDisconnected,
    DataChannelOpen,
    DataChannelMessage(String),
    KeyframeRequested,
}

/// Discover the primary outbound LAN IPv4 address without sending packets.
pub fn discover_lan_ipv4() -> Ipv4Addr {
    for target in ["1.1.1.1:80", "8.8.8.8:80"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
            && sock.connect(target).is_ok()
            && let Ok(SocketAddr::V4(v4)) = sock.local_addr()
            && !v4.ip().is_unspecified()
            && !v4.ip().is_loopback()
        {
            return *v4.ip();
        }
    }
    Ipv4Addr::LOCALHOST
}

/// Parse an RFC 5389 STUN Binding Success Response and extract XOR-MAPPED-ADDRESS (0x0020)
/// or MAPPED-ADDRESS (0x0001).
pub fn parse_stun_binding_response(packet: &[u8], expected_tx_id: &[u8; 12]) -> Option<SocketAddr> {
    if packet.len() < 20 {
        return None;
    }
    let msg_type = u16::from_be_bytes([packet[0], packet[1]]);
    let msg_len = u16::from_be_bytes([packet[2], packet[3]]) as usize;
    let cookie = u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]);
    if msg_type != 0x0101 || cookie != STUN_MAGIC_COOKIE {
        return None;
    }
    if &packet[8..20] != expected_tx_id {
        return None;
    }
    let end = (20 + msg_len).min(packet.len());
    let mut offset = 20;
    let mut mapped_fallback = None;

    while offset + 4 <= end {
        let attr_type = u16::from_be_bytes([packet[offset], packet[offset + 1]]);
        let attr_len = u16::from_be_bytes([packet[offset + 2], packet[offset + 3]]) as usize;
        offset += 4;
        if offset + attr_len > end {
            break;
        }
        let val = &packet[offset..offset + attr_len];
        if attr_type == 0x0020 && attr_len >= 8 && val[1] == 0x01 {
            let xport = u16::from_be_bytes([val[2], val[3]]) ^ ((STUN_MAGIC_COOKIE >> 16) as u16);
            let xip = u32::from_be_bytes([val[4], val[5], val[6], val[7]]) ^ STUN_MAGIC_COOKIE;
            return Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(xip)), xport));
        }
        if attr_type == 0x0001 && attr_len >= 8 && val[1] == 0x01 {
            let port = u16::from_be_bytes([val[2], val[3]]);
            let ip = Ipv4Addr::new(val[4], val[5], val[6], val[7]);
            mapped_fallback = Some(SocketAddr::new(IpAddr::V4(ip), port));
        }
        // STUN attributes are padded to 4-byte boundaries
        let padded = (attr_len + 3) & !3;
        offset = offset.saturating_add(padded);
    }
    mapped_fallback
}

/// Sends a lightweight RFC 5389 STUN Binding Request on `socket` to discover the host's
/// public server-reflexive IP:port for NAT traversal.
fn probe_stun_reflexive(socket: &UdpSocket, stun_host: &str) -> Option<SocketAddr> {
    let target = stun_host
        .to_socket_addrs()
        .ok()?
        .find(|addr| addr.is_ipv4())?;
    let mut tx_id = [0u8; 12];
    let _ = getrandom::fill(&mut tx_id);
    let mut req = [0u8; 20];
    req[0] = 0x00;
    req[1] = 0x01; // Binding Request
    req[2] = 0x00;
    req[3] = 0x00;
    req[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
    req[8..20].copy_from_slice(&tx_id);

    let _ = socket.set_read_timeout(Some(Duration::from_millis(220)));
    let _ = socket.send_to(&req, target);
    let mut buf = [0u8; 512];
    if let Ok((len, _)) = socket.recv_from(&mut buf) {
        return parse_stun_binding_response(&buf[..len], &tx_id);
    }
    None
}

/// WebRTC Host peer backed by `str0m 0.23` for Valkyr Duo.
/// Streams tapped GFN video (H.264/H.265/AV1) & Opus audio and runs the `"valkyr-duo"` DataChannel.
pub struct ValkyrDuoRtcHost {
    socket: UdpSocket,
    local_addr: SocketAddr,
    rtc: Rtc,
    pending_offer: Option<SdpPendingOffer>,
    video_mid: Mid,
    audio_mid: Mid,
    video_pt: Option<(DuoMediaCodec, Pt)>,
    audio_pt: Option<Pt>,
    channel_id: Option<ChannelId>,
    channel_open: bool,
    ice_connected: bool,
    waiting_for_keyframe: bool,
    video_base_ts: Option<u64>,
    audio_base_ts: Option<u64>,
    recv_buf: Vec<u8>,
}

impl ValkyrDuoRtcHost {
    /// Creates a new WebRTC Host peer and returns `(host, offer_sdp)`.
    pub fn create_offer(enable_stun: bool) -> Result<(Self, String), String> {
        crate::install_crypto();
        let lan_ip = discover_lan_ipv4();
        let bind_addr = SocketAddr::new(IpAddr::V4(lan_ip), 0);
        let socket = UdpSocket::bind(bind_addr)
            .or_else(|_| UdpSocket::bind("0.0.0.0:0"))
            .map_err(|e| format!("failed to bind Valkyr Duo UDP socket: {e}"))?;
        let local_addr = socket
            .local_addr()
            .map_err(|e| format!("failed to query UDP socket address: {e}"))?;

        let srflx = if enable_stun && !lan_ip.is_loopback() {
            probe_stun_reflexive(&socket, "stun.cloudflare.com:3478")
                .or_else(|| probe_stun_reflexive(&socket, "stun.l.google.com:19302"))
        } else {
            None
        };

        socket
            .set_nonblocking(true)
            .map_err(|e| format!("failed to set UDP socket nonblocking: {e}"))?;

        let now = Instant::now();
        let mut rtc = RtcConfig::new()
            .enable_opus(true)
            .enable_h264(true)
            .enable_h265(true)
            .enable_av1(true)
            .set_send_buffer_video(128)
            .set_send_buffer_audio(32)
            .build(now);

        if let Ok(host_cand) = Candidate::host(local_addr, "udp") {
            rtc.add_local_candidate(host_cand);
        }
        if let Some(public_addr) = srflx
            && public_addr != local_addr
        {
            // Add server-reflexive candidate so remote peers across NAT can punch through
            let cand_line = format!(
                "candidate:2 1 udp 1694498815 {} {} typ srflx raddr {} rport {}",
                public_addr.ip(),
                public_addr.port(),
                local_addr.ip(),
                local_addr.port()
            );
            if let Ok(srflx_cand) = Candidate::from_sdp_string(&cand_line) {
                rtc.add_local_candidate(srflx_cand);
            }
        }

        let mut changes = rtc.sdp_api();
        let video_mid = changes.add_media(
            MediaKind::Video,
            Direction::SendOnly,
            Some("valkyr-duo".to_owned()),
            Some("valkyr-video".to_owned()),
            None,
        );
        let audio_mid = changes.add_media(
            MediaKind::Audio,
            Direction::SendOnly,
            Some("valkyr-duo".to_owned()),
            Some("valkyr-audio".to_owned()),
            None,
        );
        let channel_id = changes.add_channel("valkyr-duo".to_owned());
        let (offer, pending) = changes
            .apply()
            .ok_or_else(|| "str0m failed to produce SDP offer".to_owned())?;

        Ok((
            Self {
                socket,
                local_addr,
                rtc,
                pending_offer: Some(pending),
                video_mid,
                audio_mid,
                video_pt: None,
                audio_pt: None,
                channel_id: Some(channel_id),
                channel_open: false,
                ice_connected: false,
                waiting_for_keyframe: true,
                video_base_ts: None,
                audio_base_ts: None,
                recv_buf: vec![0u8; 65_536],
            },
            offer.to_sdp_string(),
        ))
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn is_data_channel_open(&self) -> bool {
        self.channel_open
    }

    pub fn is_ice_connected(&self) -> bool {
        self.ice_connected
    }

    pub fn accept_answer(&mut self, answer_sdp: &str) -> Result<(), String> {
        let Some(pending) = self.pending_offer.take() else {
            return Err("no pending SDP offer".to_owned());
        };
        let answer = SdpAnswer::from_sdp_string(answer_sdp)
            .map_err(|e| format!("invalid remote SDP answer: {e}"))?;
        self.rtc
            .sdp_api()
            .accept_answer(pending, answer)
            .map_err(|e| format!("failed to accept SDP answer: {e}"))?;
        self.resolve_negotiated_payload_types();
        Ok(())
    }

    pub fn add_remote_candidate(&mut self, candidate_str: &str) {
        let trimmed = candidate_str.trim();
        if trimmed.is_empty() {
            return;
        }
        let cleaned = trimmed.strip_prefix("a=").unwrap_or(trimmed);
        if let Ok(candidate) = Candidate::from_sdp_string(cleaned) {
            self.rtc.add_remote_candidate(candidate);
        }
    }

    pub fn request_next_keyframe(&mut self) {
        self.waiting_for_keyframe = true;
    }

    pub fn send_text(&mut self, text: &str) -> bool {
        if !self.channel_open {
            return false;
        }
        let Some(cid) = self.channel_id else {
            return false;
        };
        if let Some(mut chan) = self.rtc.channel(cid) {
            chan.write(false, text.as_bytes()).is_ok()
        } else {
            false
        }
    }

    fn resolve_negotiated_payload_types(&mut self) {
        if let Some(writer) = self.rtc.writer(self.audio_mid) {
            for params in writer.payload_params() {
                if params.spec().codec == Codec::Opus {
                    self.audio_pt = Some(params.pt());
                    break;
                }
            }
        }
    }

    fn resolve_video_pt(&mut self, codec: DuoMediaCodec) -> Option<Pt> {
        if let Some((cached_codec, pt)) = self.video_pt
            && cached_codec == codec
        {
            return Some(pt);
        }
        let target = match codec {
            DuoMediaCodec::H264 => Codec::H264,
            DuoMediaCodec::H265 => Codec::H265,
            DuoMediaCodec::Av1 => Codec::Av1,
            DuoMediaCodec::Opus => return None,
        };
        let writer = self.rtc.writer(self.video_mid)?;
        for params in writer.payload_params() {
            if params.spec().codec == target {
                let pt = params.pt();
                self.video_pt = Some((codec, pt));
                return Some(pt);
            }
        }
        None
    }

    /// Writes a tapped encoded video or Opus audio frame into the WebRTC RTP stream.
    pub fn write_media_frame(
        &mut self,
        codec: DuoMediaCodec,
        data: Arc<[u8]>,
        timestamp: u64,
        clock_rate_hz: u32,
        keyframe: bool,
    ) {
        if !self.ice_connected || data.is_empty() {
            return;
        }
        let now = Instant::now();
        match codec {
            DuoMediaCodec::Opus => {
                if self.audio_pt.is_none() {
                    self.resolve_negotiated_payload_types();
                }
                let Some(pt) = self.audio_pt else {
                    return;
                };
                let base = *self.audio_base_ts.get_or_insert(timestamp);
                let rel_ts = timestamp.wrapping_sub(base);
                let rate = if clock_rate_hz > 0 { clock_rate_hz } else { 48_000 };
                let media_time = MediaTime::new(rel_ts, Frequency::new(rate).unwrap_or(Frequency::FORTY_EIGHT_KHZ));
                if let Some(writer) = self.rtc.writer(self.audio_mid) {
                    let _ = writer.write(pt, now, media_time, data);
                }
            }
            DuoMediaCodec::H264 | DuoMediaCodec::H265 | DuoMediaCodec::Av1 => {
                if self.waiting_for_keyframe {
                    if !keyframe {
                        return;
                    }
                    self.waiting_for_keyframe = false;
                }
                let Some(pt) = self.resolve_video_pt(codec) else {
                    return;
                };
                let base = *self.video_base_ts.get_or_insert(timestamp);
                let rel_ts = timestamp.wrapping_sub(base);
                let rate = if clock_rate_hz > 0 { clock_rate_hz } else { 90_000 };
                let media_time = MediaTime::new(rel_ts, Frequency::new(rate).unwrap_or(Frequency::NINETY_KHZ));
                if let Some(writer) = self.rtc.writer(self.video_mid) {
                    let _ = writer.write(pt, now, media_time, data);
                }
            }
        }
    }

    /// Drives UDP reads, timers, and `str0m` outputs; returns any high-level Valkyr Duo events.
    pub fn poll(&mut self) -> Vec<DuoRtcEvent> {
        let mut events = Vec::new();
        let now = Instant::now();

        // Drain incoming UDP packets
        loop {
            match self.socket.recv_from(&mut self.recv_buf) {
                Ok((len, source)) => {
                    if let Ok(receive) = Receive::new(
                        Protocol::Udp,
                        source,
                        self.local_addr,
                        &self.recv_buf[..len],
                    ) {
                        let _ = self.rtc.handle_input(Input::Receive(now, receive));
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }

        // Advance str0m timeout and flush outbound packets & events
        let _ = self.rtc.handle_input(Input::Timeout(now));

        for _ in 0..256 {
            let Ok(output) = self.rtc.poll_output() else {
                break;
            };
            match output {
                Output::Transmit(tx) => {
                    let _ = self.socket.send_to(&tx.contents, tx.destination);
                }
                Output::Timeout(_) => break,
                Output::Event(ev) => match ev {
                    Event::IceConnectionStateChange(state) => match state {
                        IceConnectionState::Connected | IceConnectionState::Completed => {
                            if !self.ice_connected {
                                self.ice_connected = true;
                                self.waiting_for_keyframe = true;
                                events.push(DuoRtcEvent::IceConnected);
                                events.push(DuoRtcEvent::KeyframeRequested);
                            }
                        }
                        IceConnectionState::Disconnected => {
                            if self.ice_connected {
                                self.ice_connected = false;
                                events.push(DuoRtcEvent::IceDisconnected);
                            }
                        }
                        _ => {}
                    },
                    Event::ChannelOpen(cid, _) => {
                        self.channel_id = Some(cid);
                        self.channel_open = true;
                        events.push(DuoRtcEvent::DataChannelOpen);
                    }
                    Event::ChannelClose(cid) => {
                        if self.channel_id == Some(cid) {
                            self.channel_open = false;
                        }
                    }
                    Event::ChannelData(data) => {
                        if let Ok(text) = std::str::from_utf8(&data.data) {
                            events.push(DuoRtcEvent::DataChannelMessage(text.to_owned()));
                        }
                    }
                    Event::KeyframeRequest(_) => {
                        self.waiting_for_keyframe = true;
                        events.push(DuoRtcEvent::KeyframeRequested);
                    }
                    _ => {}
                },
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stun_xor_mapped_address_parses_ipv4_and_port() {
        let tx_id = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let ip = Ipv4Addr::new(181, 52, 10, 44);
        let port: u16 = 54321;
        let xport = port ^ ((STUN_MAGIC_COOKIE >> 16) as u16);
        let xip = u32::from(ip) ^ STUN_MAGIC_COOKIE;

        let mut pkt = Vec::new();
        pkt.extend_from_slice(&0x0101u16.to_be_bytes());
        pkt.extend_from_slice(&12u16.to_be_bytes());
        pkt.extend_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
        pkt.extend_from_slice(&tx_id);
        pkt.extend_from_slice(&0x0020u16.to_be_bytes());
        pkt.extend_from_slice(&8u16.to_be_bytes());
        pkt.push(0);
        pkt.push(1);
        pkt.extend_from_slice(&xport.to_be_bytes());
        pkt.extend_from_slice(&xip.to_be_bytes());

        let parsed = parse_stun_binding_response(&pkt, &tx_id).unwrap();
        assert_eq!(parsed, SocketAddr::new(IpAddr::V4(ip), port));
    }

    #[test]
    fn duo_rtc_host_generates_valid_sdp_offer_with_video_audio_and_datachannel() {
        let (host, offer) = ValkyrDuoRtcHost::create_offer(false).expect("offer");
        assert!(offer.contains("m=video"));
        assert!(offer.contains("m=audio"));
        assert!(offer.contains("m=application"));
        assert!(host.local_addr().port() > 0);
    }
}
