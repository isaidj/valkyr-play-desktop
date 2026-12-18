use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};

use str0m::channel::ChannelId;
use str0m::channel::{ChannelConfig, Reliability};
use str0m::format::Codec;
use str0m::media::{Direction, Frequency, KeyframeRequestKind, MediaKind, MediaTime, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::rtp::Extension;
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc, RtcConfig};

use crate::valkyr_duo_turn::{TurnClient, announced_turn_servers};

/// Packets kept for NACK retransmission. The forwarded GFN stream can run at 50+ Mbps (~5k packets/s),
/// so the old 128-packet history covered <30 ms and Wi-Fi NACKs arrived after the packet was gone,
/// leaving the guest with permanent corruption. ~6000 packets keeps about one second.
const DUO_VIDEO_SEND_BUFFER: usize = 6000;
/// Opus frames the guest waits for a missing audio packet before going on (and concealing it).
const DUO_AUDIO_REORDER_FRAMES: usize = 2;
/// RTP header-extension id for playout-delay (not part of str0m's default map).
const PLAYOUT_DELAY_EXT_ID: u8 = 6;
/// Upper bound we ask the guest's jitter buffer to respect; WebRTC receivers otherwise grow it freely.
const DUO_MAX_PLAYOUT_DELAY_MS: u64 = 40;
/// Unordered, no-retransmit channel for continuous input (full gamepad states, relative mouse moves).
/// A lost packet is superseded by the next one, so it never stalls the inputs queued behind it the way
/// the reliable control channel does on lossy Wi-Fi.
pub const DUO_INPUT_CHANNEL: &str = "valkyr-input";
/// The input channel is negotiated out-of-band on this SCTP stream id: both peers create it themselves
/// and it is never announced, so older guests (which treat any announced channel as the control
/// channel) are unaffected. Guests only use it after the host confirms it with `host_caps`.
pub const DUO_INPUT_STREAM_ID: u16 = 42;

fn input_channel_config() -> ChannelConfig {
    ChannelConfig {
        label: DUO_INPUT_CHANNEL.to_owned(),
        ordered: false,
        reliability: Reliability::MaxRetransmits { retransmits: 0 },
        negotiated: Some(DUO_INPUT_STREAM_ID),
        ..Default::default()
    }
}

/// OS socket buffers for the Duo UDP socket. A GFN keyframe at high bitrate is hundreds of
/// packets that arrive back to back; the default buffers (a few hundred KB, or less) overflowed
/// while the loop slept between ticks, losing keyframes and forcing endless keyframe requests.
pub const DUO_SOCKET_BUFFER_BYTES: usize = 8 * 1024 * 1024;

/// Best effort. Linux silently caps the size at `rmem_max`; macOS refuses a size above
/// `kern.ipc.maxsockbuf` (8 MB by default, overhead included), so step down until one sticks.
fn tune_duo_socket(socket: &UdpSocket) {
    let sock = socket2::SockRef::from(socket);
    let sizes = [DUO_SOCKET_BUFFER_BYTES, 6 << 20, 4 << 20, 2 << 20, 1 << 20];
    let _ = sizes
        .iter()
        .find(|size| sock.set_recv_buffer_size(**size).is_ok());
    let _ = sizes
        .iter()
        .find(|size| sock.set_send_buffer_size(**size).is_ok());
}

/// How often str0m reports link stats (logged per Duo session for later analysis).
const DUO_STATS_INTERVAL: Duration = Duration::from_secs(1);

/// What str0m last reported about the Duo link, kept for the per-session log.
#[derive(Debug, Clone, Default)]
pub struct DuoLinkStats {
    /// Bytes on the wire (all packets, both directions) since the peer started.
    pub peer_bytes_tx: u64,
    pub peer_bytes_rx: u64,
    /// RTP payload bytes since the peer started.
    pub media_bytes_tx: u64,
    pub media_bytes_rx: u64,
    pub egress_loss: Option<f32>,
    pub ingress_loss: Option<f32>,
    /// RTT from RTCP, ms.
    pub rtt_ms: Option<u64>,
    /// RTT of the last ICE consent check on the selected pair, ms.
    pub ice_rtt_ms: Option<u64>,
    pub local_addr: Option<SocketAddr>,
    pub remote_addr: Option<SocketAddr>,
    /// The selected pair goes through our TURN relay.
    pub relayed: bool,
    /// Video RTP counters (sent on the host, received on the guest).
    pub video_bytes: u64,
    pub video_packets: u64,
    pub video_nacks: u64,
    pub video_plis: u64,
    pub video_firs: u64,
    pub video_loss: Option<f32>,
    /// Guest only: interarrival jitter of the video stream, RTP clock units.
    pub video_jitter: Option<u32>,
    pub updates: u64,
}

fn record_link_stats(
    stats: &mut DuoLinkStats,
    event: &Event,
    video_mid: Option<Mid>,
    turn: &Option<TurnClient>,
) {
    match event {
        Event::PeerStats(peer) => {
            stats.peer_bytes_tx = peer.peer_bytes_tx;
            stats.peer_bytes_rx = peer.peer_bytes_rx;
            stats.media_bytes_tx = peer.bytes_tx;
            stats.media_bytes_rx = peer.bytes_rx;
            stats.egress_loss = peer.egress_loss_fraction;
            stats.ingress_loss = peer.ingress_loss_fraction;
            stats.rtt_ms = peer.rtt.map(|d| d.as_millis() as u64);
            if let Some(pair) = peer.selected_candidate_pair.as_ref() {
                stats.local_addr = Some(pair.local.addr);
                stats.remote_addr = Some(pair.remote.addr);
                stats.ice_rtt_ms = pair.current_round_trip_time.map(|d| d.as_millis() as u64);
                stats.relayed = turn.as_ref().is_some_and(|t| t.relayed() == pair.local.addr);
            }
            stats.updates += 1;
        }
        Event::MediaEgressStats(media) if Some(media.mid) == video_mid => {
            stats.video_bytes = media.bytes;
            stats.video_packets = media.packets;
            stats.video_nacks = media.nacks;
            stats.video_plis = media.plis;
            stats.video_firs = media.firs;
            if media.loss.is_some() {
                stats.video_loss = media.loss;
            }
        }
        Event::MediaIngressStats(media) if Some(media.mid) == video_mid => {
            stats.video_bytes = media.bytes;
            stats.video_packets = media.packets;
            stats.video_nacks = media.nacks;
            stats.video_plis = media.plis;
            stats.video_firs = media.firs;
            stats.video_jitter = Some(media.jitter);
            if media.loss.is_some() {
                stats.video_loss = media.loss;
            }
        }
        _ => {}
    }
}

fn duo_rtc_config() -> RtcConfig {
    let mut config = RtcConfig::new()
        .enable_opus(true)
        .enable_h264(true)
        .enable_h265(true)
        .enable_av1(true)
        .set_send_buffer_video(DUO_VIDEO_SEND_BUFFER)
        .set_send_buffer_audio(64)
        // Audio has no retransmissions (no NACK for Opus), so waiting for a lost packet is pure
        // delay: str0m's default holds 15 frames (300 ms of silence, then a burst the output
        // queue partly drops). Two frames still absorb ordinary reordering.
        .set_reordering_size_audio(DUO_AUDIO_REORDER_FRAMES)
        .set_stats_interval(Some(DUO_STATS_INTERVAL));
    config
        .extension_map()
        .set(PLAYOUT_DELAY_EXT_ID, Extension::PlayoutDelay);
    config
}
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};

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

/// UDP port the Duo host uses in internet mode. Forwarding it on the home router to the host
/// machine gives mobile-data guests a direct path (lower latency than TURN).
pub const DUO_HOST_FIXED_PORT: u16 = 47999;

/// `VALKYR_DUO_FORCE_RELAY=1` offers only the TURN candidate: to check the relay path works
/// without needing a carrier-NAT network.
fn duo_force_relay() -> bool {
    std::env::var_os("VALKYR_DUO_FORCE_RELAY").is_some_and(|v| v == "1")
}

/// How long allocating a TURN relay may hold up creating a peer, per server tried.
const DUO_TURN_ALLOCATE_TIMEOUT: Duration = Duration::from_millis(700);

/// Allocates a TURN relay (internet mode only) and adds it as a `typ relay` candidate, so a peer
/// behind carrier-grade NAT (a phone on 4G/5G) can still be reached. The socket must be blocking.
fn add_turn_candidate(rtc: &mut Rtc, socket: &UdpSocket, local_addr: SocketAddr, enable: bool) -> Option<TurnClient> {
    if !enable {
        return None;
    }
    let servers = announced_turn_servers();
    if servers.is_empty() {
        return None;
    }
    let turn = TurnClient::allocate(socket, &servers, DUO_TURN_ALLOCATE_TIMEOUT)?;
    let candidate = Candidate::relayed(turn.relayed(), local_addr, "udp").ok()?;
    rtc.add_local_candidate(candidate);
    Some(turn)
}

/// Feeds one received datagram to str0m, unwrapping it first when it came through the TURN relay.
fn feed_datagram(
    rtc: &mut Rtc,
    turn: &mut Option<TurnClient>,
    local_addr: SocketAddr,
    source: SocketAddr,
    data: &[u8],
    now: Instant,
) {
    if let Some(turn) = turn.as_mut()
        && source == turn.server()
    {
        let relayed = turn.relayed();
        if let Some((peer, payload)) = turn.unwrap(data)
            && let Ok(receive) = Receive::new(Protocol::Udp, peer, relayed, payload)
        {
            let _ = rtc.handle_input(Input::Receive(now, receive));
        }
        return;
    }
    if let Ok(receive) = Receive::new(Protocol::Udp, source, local_addr, data) {
        let _ = rtc.handle_input(Input::Receive(now, receive));
    }
}

/// Sends what str0m wants sent: straight to the peer, or wrapped for the TURN relay when str0m
/// picked the relayed candidate as the source.
fn send_datagram(
    socket: &UdpSocket,
    turn: &mut Option<TurnClient>,
    source: SocketAddr,
    destination: SocketAddr,
    data: &[u8],
    now: Instant,
) {
    if let Some(turn) = turn.as_mut()
        && source == turn.relayed()
    {
        let server = turn.server();
        for packet in turn.wrap(destination, data, now) {
            let _ = socket.send_to(&packet, server);
        }
        return;
    }
    let _ = socket.send_to(data, destination);
}

fn turn_keepalive(socket: &UdpSocket, turn: &mut Option<TurnClient>, now: Instant) {
    if let Some(turn) = turn.as_mut()
        && let Some(packet) = turn.poll(now)
    {
        let _ = socket.send_to(&packet, turn.server());
    }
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
    input_channel_id: Option<ChannelId>,
    ice_connected: bool,
    waiting_for_keyframe: bool,
    video_base_ts: Option<u64>,
    audio_base_ts: Option<u64>,
    recv_buf: Vec<u8>,
    turn: Option<TurnClient>,
    link_stats: DuoLinkStats,
}

impl ValkyrDuoRtcHost {
    /// Creates a new WebRTC Host peer and returns `(host, offer_sdp)`.
    pub fn create_offer(enable_stun: bool) -> Result<(Self, String), String> {
        crate::install_crypto();
        let lan_ip = discover_lan_ipv4();
        // Internet mode: a fixed port, so a port forward on the home router (UDP
        // DUO_HOST_FIXED_PORT -> this machine) lets guests behind carrier NAT connect directly
        // instead of through TURN. Falls back to any port if it is busy (a second host).
        let socket = enable_stun
            .then(|| UdpSocket::bind(("0.0.0.0", DUO_HOST_FIXED_PORT)).ok())
            .flatten()
            .map_or_else(|| UdpSocket::bind("0.0.0.0:0"), Ok)
            .map_err(|e| format!("failed to bind Valkyr Duo UDP socket: {e}"))?;
        let bound_port = socket
            .local_addr()
            .map_err(|e| format!("failed to query UDP socket address: {e}"))?
            .port();
        let local_addr = SocketAddr::new(IpAddr::V4(lan_ip), bound_port);

        let srflx = if enable_stun && !lan_ip.is_loopback() {
            probe_stun_reflexive(&socket, "stun.cloudflare.com:3478")
                .or_else(|| probe_stun_reflexive(&socket, "stun.l.google.com:19302"))
        } else {
            None
        };

        socket
            .set_nonblocking(true)
            .map_err(|e| format!("failed to set UDP socket nonblocking: {e}"))?;
        tune_duo_socket(&socket);

        let now = Instant::now();
        let mut rtc = duo_rtc_config().build(now);

        if !duo_force_relay() && let Ok(host_cand) = Candidate::host(local_addr, "udp") {
            rtc.add_local_candidate(host_cand);
        }
        // The socket is nonblocking by now; allocating TURN needs blocking reads with a timeout.
        let _ = socket.set_nonblocking(false);
        let turn = add_turn_candidate(&mut rtc, &socket, local_addr, enable_stun);
        socket
            .set_nonblocking(true)
            .map_err(|e| format!("failed to set UDP socket nonblocking: {e}"))?;
        if !duo_force_relay() && let Some(public_addr) = srflx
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
            // With a port forward the public side of the fixed port is the same port number,
            // even when the NAT mapped this socket's STUN probe to another one.
            if bound_port == DUO_HOST_FIXED_PORT && public_addr.port() != DUO_HOST_FIXED_PORT {
                let forwarded = format!(
                    "candidate:3 1 udp 1694498814 {} {} typ srflx raddr {} rport {}",
                    public_addr.ip(),
                    DUO_HOST_FIXED_PORT,
                    local_addr.ip(),
                    local_addr.port()
                );
                if let Ok(candidate) = Candidate::from_sdp_string(&forwarded) {
                    rtc.add_local_candidate(candidate);
                }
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
        let input_channel_id = rtc.direct_api().create_data_channel(input_channel_config());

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
                input_channel_id: Some(input_channel_id),
                ice_connected: false,
                waiting_for_keyframe: true,
                video_base_ts: None,
                audio_base_ts: None,
                recv_buf: vec![0u8; 65_536],
                turn,
                link_stats: DuoLinkStats::default(),
            },
            offer.to_sdp_string(),
        ))
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// What str0m last reported about the link (updated about once a second).
    pub fn link_stats(&self) -> &DuoLinkStats {
        &self.link_stats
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

    /// True while video is held back until the next keyframe (after a loss or a guest PLI).
    pub fn is_waiting_for_keyframe(&self) -> bool {
        self.waiting_for_keyframe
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

    /// Check the first H264 payload, which is what resolve_video_pt will select.
    pub fn supports_duo_baseline(&mut self) -> bool {
        let Some(writer) = self.rtc.writer(self.video_mid) else {
            return false;
        };
        for p in writer.payload_params() {
            let spec = p.spec();
            if spec.codec == Codec::H264 {
                return spec.format.packetization_mode == Some(1)
                    && matches!(spec.format.profile_level_id, Some(0x42001f | 0x42e01f));
            }
        }
        false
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
                let rate = if clock_rate_hz > 0 {
                    clock_rate_hz
                } else {
                    48_000
                };
                let media_time = MediaTime::new(
                    rel_ts,
                    Frequency::new(rate).unwrap_or(Frequency::FORTY_EIGHT_KHZ),
                );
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
                let rate = if clock_rate_hz > 0 {
                    clock_rate_hz
                } else {
                    90_000
                };
                let media_time = MediaTime::new(
                    rel_ts,
                    Frequency::new(rate).unwrap_or(Frequency::NINETY_KHZ),
                );
                if let Some(writer) = self.rtc.writer(self.video_mid) {
                    let _ = writer
                        .playout_delay(
                            MediaTime::ZERO,
                            MediaTime::from_millis(DUO_MAX_PLAYOUT_DELAY_MS),
                        )
                        .write(pt, now, media_time, data);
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
                    feed_datagram(&mut self.rtc, &mut self.turn, self.local_addr, source, &self.recv_buf[..len], now);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }

        // Advance str0m timeout and flush outbound packets & events
        let _ = self.rtc.handle_input(Input::Timeout(now));
        turn_keepalive(&self.socket, &mut self.turn, now);

        for _ in 0..256 {
            let Ok(output) = self.rtc.poll_output() else {
                break;
            };
            match output {
                Output::Transmit(tx) => {
                    send_datagram(&self.socket, &mut self.turn, tx.source, tx.destination, &tx.contents, now);
                }
                Output::Timeout(_) => break,
                Output::Event(ev) => match {
                    record_link_stats(&mut self.link_stats, &ev, Some(self.video_mid), &self.turn);
                    ev
                } {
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
                    Event::ChannelOpen(cid, label) => {
                        if self.input_channel_id == Some(cid) || label == DUO_INPUT_CHANNEL {
                            self.input_channel_id = Some(cid);
                        } else {
                            self.channel_id = Some(cid);
                            self.channel_open = true;
                            events.push(DuoRtcEvent::DataChannelOpen);
                        }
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

#[derive(Debug, Clone)]
pub struct DuoGuestMediaFrame {
    pub mid: String,
    pub codec: DuoMediaCodec,
    pub data: Arc<[u8]>,
    pub timestamp: u64,
    pub clock_rate_hz: u32,
    pub channels: u8,
    pub keyframe: bool,
    pub contiguous: bool,
    /// When the host sent it (RTP abs-send-time mapped onto this device's clock, up to an
    /// unknown constant offset), if the host sent the extension.
    pub sent_at: Option<Instant>,
    /// When this device handed it out.
    pub received_at: Instant,
}

#[derive(Debug, Clone)]
pub enum DuoGuestRtcEvent {
    IceConnected,
    IceDisconnected,
    DataChannelOpen,
    DataChannelMessage(String),
    MediaFrame(DuoGuestMediaFrame),
}

/// WebRTC Guest peer backed by `str0m 0.23` for Valkyr Duo native in-app playback.
/// Receives H.264/H.265/AV1 video + Opus audio frames and sends input over `"valkyr-duo"`.
pub struct ValkyrDuoRtcGuest {
    socket: UdpSocket,
    local_addr: SocketAddr,
    rtc: Rtc,
    video_mid: Option<Mid>,
    channel_id: Option<ChannelId>,
    channel_open: bool,
    input_channel_id: Option<ChannelId>,
    input_confirmed: bool,
    ice_connected: bool,
    video_reference_ready: bool,
    last_keyframe_req: Option<Instant>,
    recv_buf: Vec<u8>,
    turn: Option<TurnClient>,
    link_stats: DuoLinkStats,
}

impl ValkyrDuoRtcGuest {
    /// Accepts a Host SDP offer and returns `(guest, answer_sdp)`.
    pub fn accept_offer(offer_sdp: &str, enable_stun: bool) -> Result<(Self, String), String> {
        crate::install_crypto();
        let lan_ip = discover_lan_ipv4();
        let socket = UdpSocket::bind("0.0.0.0:0")
            .map_err(|e| format!("failed to bind Valkyr Duo Guest UDP socket: {e}"))?;
        let bound_port = socket
            .local_addr()
            .map_err(|e| format!("failed to query Guest UDP socket address: {e}"))?
            .port();
        let local_addr = SocketAddr::new(IpAddr::V4(lan_ip), bound_port);

        let srflx = if enable_stun && !lan_ip.is_loopback() {
            probe_stun_reflexive(&socket, "stun.cloudflare.com:3478")
                .or_else(|| probe_stun_reflexive(&socket, "stun.l.google.com:19302"))
        } else {
            None
        };

        socket
            .set_nonblocking(true)
            .map_err(|e| format!("failed to set Guest UDP socket nonblocking: {e}"))?;
        tune_duo_socket(&socket);

        let now = Instant::now();
        let mut rtc = duo_rtc_config().build(now);

        if !duo_force_relay() && let Ok(host_cand) = Candidate::host(local_addr, "udp") {
            rtc.add_local_candidate(host_cand);
        }
        // The socket is nonblocking by now; allocating TURN needs blocking reads with a timeout.
        let _ = socket.set_nonblocking(false);
        let turn = add_turn_candidate(&mut rtc, &socket, local_addr, enable_stun);
        socket
            .set_nonblocking(true)
            .map_err(|e| format!("failed to set UDP socket nonblocking: {e}"))?;
        if !duo_force_relay() && let Some(public_addr) = srflx
            && public_addr != local_addr
        {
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

        let offer = SdpOffer::from_sdp_string(offer_sdp)
            .map_err(|e| format!("invalid Host SDP offer: {e}"))?;
        let answer = rtc
            .sdp_api()
            .accept_offer(offer)
            .map_err(|e| format!("failed to create Guest SDP answer: {e}"))?;
        let input_channel_id = Some(rtc.direct_api().create_data_channel(input_channel_config()));

        Ok((
            Self {
                socket,
                local_addr,
                rtc,
                video_mid: None,
                channel_id: None,
                channel_open: false,
                input_channel_id,
                input_confirmed: false,
                ice_connected: false,
                video_reference_ready: false,
                last_keyframe_req: None,
                recv_buf: vec![0u8; 65_536],
                turn,
                link_stats: DuoLinkStats::default(),
            },
            answer.to_sdp_string(),
        ))
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// What str0m last reported about the link (updated about once a second).
    pub fn link_stats(&self) -> &DuoLinkStats {
        &self.link_stats
    }

    pub fn is_data_channel_open(&self) -> bool {
        self.channel_open
    }

    pub fn is_ice_connected(&self) -> bool {
        self.ice_connected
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

    /// Sends continuous input on the unordered channel when it is open; falls back to the control
    /// channel (older hosts don't create it).
    /// The host said it listens on the input channel (`host_caps`); until then input stays reliable.
    pub fn confirm_input_channel(&mut self) {
        self.input_confirmed = true;
    }

    pub fn send_input(&mut self, text: &str) -> bool {
        if self.input_confirmed
            && let Some(cid) = self.input_channel_id
            && let Some(mut chan) = self.rtc.channel(cid)
            && chan.write(false, text.as_bytes()).is_ok()
        {
            return true;
        }
        self.send_text(text)
    }

    pub fn request_keyframe(&mut self) {
        let Some(mid) = self.video_mid else {
            return;
        };
        let now = Instant::now();
        if self
            .last_keyframe_req
            .is_some_and(|last| now.duration_since(last) < Duration::from_millis(450))
        {
            return;
        }
        if let Some(mut writer) = self.rtc.writer(mid) {
            let kind = [KeyframeRequestKind::Pli, KeyframeRequestKind::Fir]
                .into_iter()
                .find(|k| writer.is_request_keyframe_possible(*k));
            if let Some(kind) = kind
                && writer.request_keyframe(None, kind).is_ok()
            {
                self.last_keyframe_req = Some(now);
            }
        }
    }

    pub fn poll(&mut self) -> Vec<DuoGuestRtcEvent> {
        let mut events = Vec::new();

        loop {
            match self.socket.recv_from(&mut self.recv_buf) {
                Ok((len, source)) => {
                    // Per packet: a backlog drained in one go must not look like it all arrived
                    // at the start of the tick.
                    let now = Instant::now();
                    feed_datagram(&mut self.rtc, &mut self.turn, self.local_addr, source, &self.recv_buf[..len], now);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }

        let now = Instant::now();
        let _ = self.rtc.handle_input(Input::Timeout(now));
        turn_keepalive(&self.socket, &mut self.turn, now);

        for _ in 0..256 {
            let Ok(output) = self.rtc.poll_output() else {
                break;
            };
            match output {
                Output::Transmit(tx) => {
                    send_datagram(&self.socket, &mut self.turn, tx.source, tx.destination, &tx.contents, now);
                }
                Output::Timeout(_) => break,
                Output::Event(ev) => match {
                    record_link_stats(&mut self.link_stats, &ev, self.video_mid, &self.turn);
                    ev
                } {
                    Event::IceConnectionStateChange(state) => match state {
                        IceConnectionState::Connected | IceConnectionState::Completed => {
                            if !self.ice_connected {
                                self.ice_connected = true;
                                self.video_reference_ready = false;
                                events.push(DuoGuestRtcEvent::IceConnected);
                            }
                        }
                        IceConnectionState::Disconnected => {
                            if self.ice_connected {
                                self.ice_connected = false;
                                events.push(DuoGuestRtcEvent::IceDisconnected);
                            }
                        }
                        _ => {}
                    },
                    Event::MediaAdded(added) => {
                        if added.kind == MediaKind::Video {
                            self.video_mid = Some(added.mid);
                        }
                    }
                    Event::ChannelOpen(cid, label) => {
                        if self.input_channel_id == Some(cid) || label == DUO_INPUT_CHANNEL {
                            self.input_channel_id = Some(cid);
                        } else {
                            self.channel_id = Some(cid);
                            self.channel_open = true;
                            events.push(DuoGuestRtcEvent::DataChannelOpen);
                        }
                    }
                    Event::ChannelClose(cid) => {
                        if self.channel_id == Some(cid) {
                            self.channel_open = false;
                        }
                        if self.input_channel_id == Some(cid) {
                            self.input_channel_id = None;
                        }
                    }
                    Event::ChannelData(data) => {
                        if let Ok(text) = std::str::from_utf8(&data.data) {
                            events.push(DuoGuestRtcEvent::DataChannelMessage(text.to_owned()));
                        }
                    }
                    Event::MediaData(data) => {
                        let spec = data.params.spec();
                        let codec = match spec.codec {
                            Codec::H264 => DuoMediaCodec::H264,
                            Codec::H265 => DuoMediaCodec::H265,
                            Codec::Av1 => DuoMediaCodec::Av1,
                            Codec::Opus => DuoMediaCodec::Opus,
                            _ => continue,
                        };
                        let is_video = codec != DuoMediaCodec::Opus;
                        let keyframe = data.is_keyframe();
                        if is_video {
                            self.video_mid = Some(data.mid);
                            if !data.contiguous {
                                self.video_reference_ready = false;
                            }
                            if !self.video_reference_ready && !keyframe {
                                self.request_keyframe();
                                continue;
                            }
                            self.video_reference_ready |= keyframe;
                        }
                        events.push(DuoGuestRtcEvent::MediaFrame(DuoGuestMediaFrame {
                            mid: data.mid.to_string(),
                            codec,
                            data: Arc::from(data.data),
                            timestamp: data.time.numer() & u64::from(u32::MAX),
                            clock_rate_hz: data.time.denom(),
                            channels: spec.channels.unwrap_or(2),
                            keyframe,
                            contiguous: data.contiguous,
                            sent_at: data.ext_vals.abs_send_time,
                            received_at: now,
                        }));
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
    fn duo_rtc_input_channel_carries_pad_states_after_host_confirms() {
        let (mut host, offer) = ValkyrDuoRtcHost::create_offer(false).expect("offer");
        let (mut guest, answer) = ValkyrDuoRtcGuest::accept_offer(&offer, false).expect("answer");
        host.accept_answer(&answer).expect("accept answer");

        let deadline = Instant::now() + Duration::from_secs(5);
        let (mut control_ok, mut input_ok, mut sent_control, mut sent_input) =
            (false, false, false, false);
        while Instant::now() < deadline && !(control_ok && input_ok) {
            for ev in host.poll() {
                if let DuoRtcEvent::DataChannelMessage(txt) = ev {
                    if txt == "control" {
                        control_ok = true;
                    }
                    if txt == "pad-1" {
                        input_ok = true;
                    }
                }
            }
            let _ = guest.poll();
            if guest.is_data_channel_open() && !sent_control {
                sent_control = guest.send_text("control");
                guest.confirm_input_channel();
            }
            if sent_control && host.is_data_channel_open() && !input_ok {
                sent_input = guest.send_input("pad-1") || sent_input;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(control_ok, "the reliable control channel must keep working");
        assert!(
            sent_input && input_ok,
            "a pad state sent on the pre-negotiated input channel must reach the host"
        );
        // The host must still send control messages on the control channel, not the input one.
        assert!(host.send_text("still-control"));
    }

    #[test]
    fn duo_rtc_host_and_guest_complete_sdp_and_datachannel_handshake() {
        let (mut host, offer) = ValkyrDuoRtcHost::create_offer(false).expect("offer");
        assert!(offer.contains("m=video"));
        assert!(offer.contains("m=audio"));
        assert!(offer.contains("m=application"));
        assert!(host.local_addr().port() > 0);

        let (mut guest, answer) = ValkyrDuoRtcGuest::accept_offer(&offer, false).expect("answer");
        assert!(answer.contains("m=video"));
        assert!(answer.contains("m=audio"));
        assert!(answer.contains("m=application"));
        host.accept_answer(&answer).expect("accept answer");

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut guest_got_msg = false;
        let mut host_got_msg = false;
        let mut host_sent = false;
        let mut guest_sent = false;

        while Instant::now() < deadline && !(guest_got_msg && host_got_msg) {
            for ev in host.poll() {
                if let DuoRtcEvent::DataChannelMessage(txt) = ev
                    && txt == "hello-host"
                {
                    host_got_msg = true;
                }
            }
            for ev in guest.poll() {
                if let DuoGuestRtcEvent::DataChannelMessage(txt) = ev
                    && txt == "hello-guest"
                {
                    guest_got_msg = true;
                }
            }
            if host.is_data_channel_open() && !host_sent {
                host_sent = host.send_text("hello-guest");
            }
            if guest.is_data_channel_open() && !guest_sent {
                guest_sent = guest.send_text("hello-host");
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        assert!(host.is_ice_connected());
        assert!(guest.is_ice_connected());
        let rcvbuf = socket2::SockRef::from(&guest.socket)
            .recv_buffer_size()
            .unwrap_or(0);
        assert!(
            rcvbuf > 256 * 1024,
            "guest socket buffer was raised: {rcvbuf}"
        );
        assert!(guest_got_msg);
        assert!(host_got_msg);

        // Now verify real H.264 IDR keyframe delivery Host -> Guest over WebRTC RTP
        let h264_idr: Arc<[u8]> = Arc::from([
            0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xe0, 0x1f, 0x8d, 0x8d, 0x40, 0x28, 0x02, 0xdd,
            0x00, 0xf0, 0x88, 0x45, 0x38, 0x00, 0x00, 0x00, 0x01, 0x68, 0xce, 0x3c, 0x80, 0x00,
            0x00, 0x00, 0x01, 0x65, 0x88, 0x84, 0x00, 0x33, 0xff, 0xfe, 0xf6, 0xf0,
        ]);
        host.write_media_frame(
            DuoMediaCodec::H264,
            Arc::clone(&h264_idr),
            90_000,
            90_000,
            true,
        );
        let video_deadline = Instant::now() + Duration::from_secs(3);
        let mut guest_got_video = false;
        while Instant::now() < video_deadline && !guest_got_video {
            let _ = host.poll();
            for ev in guest.poll() {
                if let DuoGuestRtcEvent::MediaFrame(frame) = ev
                    && frame.codec == DuoMediaCodec::H264
                    && !frame.data.is_empty()
                {
                    guest_got_video = true;
                    // The guest's congestion detector needs the host's send time.
                    let sent_at = frame.sent_at.expect("host sends abs-send-time");
                    let one_way = frame
                        .received_at
                        .checked_duration_since(sent_at)
                        .unwrap_or_default();
                    assert!(
                        one_way < Duration::from_secs(2),
                        "loopback one-way {one_way:?}"
                    );
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            guest_got_video,
            "Host H.264 keyframe must reach Guest over WebRTC"
        );
    }
}
