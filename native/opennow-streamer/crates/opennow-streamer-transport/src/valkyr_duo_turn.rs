//! Minimal TURN-over-UDP client (RFC 8656) for Valkyr Duo.
//!
//! str0m does ICE but no TURN: it accepts a relayed local candidate and leaves moving the bytes
//! to us. This module allocates a relay on the TURN server the Duo relay hands out (Cloudflare),
//! wraps str0m's packets for peers in Send indications and unwraps Data indications back into
//! plain datagrams. Allocation happens once, blocking, while the peer is being created (like the
//! STUN probe); after that everything is sans-IO on the peer's own socket.
//!
//! Without this, two peers behind carrier-grade NAT (a phone on 4G/5G) never connect.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use hmac::{Hmac, Mac};
use sha1::Sha1;

const MAGIC_COOKIE: u32 = 0x2112_A442;

const ALLOCATE_REQUEST: u16 = 0x0003;
const ALLOCATE_SUCCESS: u16 = 0x0103;
const ALLOCATE_ERROR: u16 = 0x0113;
const REFRESH_REQUEST: u16 = 0x0004;
const REFRESH_ERROR: u16 = 0x0114;
const CREATE_PERMISSION_REQUEST: u16 = 0x0008;
const CREATE_PERMISSION_ERROR: u16 = 0x0118;
const SEND_INDICATION: u16 = 0x0016;
const DATA_INDICATION: u16 = 0x0017;

const ATTR_USERNAME: u16 = 0x0006;
const ATTR_MESSAGE_INTEGRITY: u16 = 0x0008;
const ATTR_ERROR_CODE: u16 = 0x0009;
const ATTR_LIFETIME: u16 = 0x000D;
const ATTR_XOR_PEER_ADDRESS: u16 = 0x0012;
const ATTR_DATA: u16 = 0x0013;
const ATTR_REALM: u16 = 0x0014;
const ATTR_NONCE: u16 = 0x0015;
const ATTR_XOR_RELAYED_ADDRESS: u16 = 0x0016;
const ATTR_REQUESTED_TRANSPORT: u16 = 0x0019;
const ATTR_DONT_FRAGMENT: u16 = 0x001A;

/// Permissions last 5 minutes on the server; refresh well before.
const PERMISSION_REFRESH: Duration = Duration::from_secs(240);
const REQUESTED_LIFETIME_SECS: u32 = 600;

/// One `turn:` URL (UDP) with its credentials, as WebRTC `iceServers` carry them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnServer {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub credential: String,
}

/// TURN servers the signaling relay announced (`room_ready.iceServers`). Set by the Duo host or
/// guest when the room is ready and read when the WebRTC peer is created.
static ANNOUNCED: Mutex<Vec<TurnServer>> = Mutex::new(Vec::new());

pub fn set_announced_ice_servers(ice_servers: &serde_json::Value) {
    *ANNOUNCED.lock().unwrap_or_else(|e| e.into_inner()) = parse_turn_servers(ice_servers);
}

pub fn announced_turn_servers() -> Vec<TurnServer> {
    ANNOUNCED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Keeps the UDP `turn:` entries (TCP/TLS need a different transport), in the order given.
pub fn parse_turn_servers(ice_servers: &serde_json::Value) -> Vec<TurnServer> {
    let mut out = Vec::new();
    let Some(list) = ice_servers.as_array() else { return out };
    for server in list {
        let (Some(username), Some(credential)) = (
            server.get("username").and_then(serde_json::Value::as_str),
            server.get("credential").and_then(serde_json::Value::as_str),
        ) else {
            continue;
        };
        let urls: Vec<&str> = match server.get("urls") {
            Some(serde_json::Value::String(u)) => vec![u.as_str()],
            Some(serde_json::Value::Array(a)) => a.iter().filter_map(serde_json::Value::as_str).collect(),
            _ => continue,
        };
        for url in urls {
            let Some(rest) = url.strip_prefix("turn:") else { continue };
            let (hostport, query) = rest.split_once('?').unwrap_or((rest, ""));
            if !query.is_empty() && !query.contains("transport=udp") {
                continue;
            }
            let (host, port) = match hostport.rsplit_once(':') {
                Some((h, p)) => (h, p.parse().unwrap_or(3478)),
                None => (hostport, 3478),
            };
            let entry = TurnServer {
                host: host.to_owned(),
                port,
                username: username.to_owned(),
                credential: credential.to_owned(),
            };
            if !out.contains(&entry) {
                out.push(entry);
            }
        }
    }
    out
}

/// A live allocation on one TURN server.
pub struct TurnClient {
    server: SocketAddr,
    username: String,
    realm: String,
    nonce: Vec<u8>,
    key: [u8; 16],
    password: String,
    relayed: SocketAddr,
    lifetime: Duration,
    refreshed_at: Instant,
    permissions: HashMap<IpAddr, Instant>,
}

impl TurnClient {
    /// Allocates a relay, blocking up to about `timeout` per server, on the peer's socket (which
    /// must still be blocking). Tries the servers in order and returns the first that works.
    pub fn allocate(socket: &UdpSocket, servers: &[TurnServer], timeout: Duration) -> Option<Self> {
        for server in servers {
            let Some(addr) = (server.host.as_str(), server.port)
                .to_socket_addrs()
                .ok()
                .and_then(|mut a| a.find(SocketAddr::is_ipv4))
            else {
                continue;
            };
            if let Some(client) = Self::allocate_on(socket, addr, server, timeout) {
                return Some(client);
            }
        }
        None
    }

    fn allocate_on(socket: &UdpSocket, server: SocketAddr, creds: &TurnServer, timeout: Duration) -> Option<Self> {
        let _ = socket.set_read_timeout(Some(timeout));
        // 1st Allocate without credentials: the server answers 401 with realm + nonce.
        let tx = new_tx_id();
        let mut msg = StunWriter::new(ALLOCATE_REQUEST, tx);
        msg.attr(ATTR_REQUESTED_TRANSPORT, &[17, 0, 0, 0]);
        msg.attr(ATTR_DONT_FRAGMENT, &[]);
        socket.send_to(&msg.finish(None), server).ok()?;
        let reply = recv_reply(socket, server, &tx)?;
        let (realm, nonce) = match reply.msg_type {
            ALLOCATE_ERROR if reply.error_code() == Some(401) => {
                (String::from_utf8_lossy(reply.attr(ATTR_REALM)?).into_owned(), reply.attr(ATTR_NONCE)?.to_vec())
            }
            _ => return None,
        };
        let key = long_term_key(&creds.username, &realm, &creds.credential);
        let mut client = Self {
            server,
            username: creds.username.clone(),
            realm,
            nonce,
            key,
            password: creds.credential.clone(),
            relayed: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
            lifetime: Duration::from_secs(u64::from(REQUESTED_LIFETIME_SECS)),
            refreshed_at: Instant::now(),
            permissions: HashMap::new(),
        };
        // 2nd Allocate, authenticated. One retry if the nonce went stale (438).
        for _ in 0..2 {
            let tx = new_tx_id();
            let mut msg = StunWriter::new(ALLOCATE_REQUEST, tx);
            msg.attr(ATTR_REQUESTED_TRANSPORT, &[17, 0, 0, 0]);
            msg.attr(ATTR_LIFETIME, &REQUESTED_LIFETIME_SECS.to_be_bytes());
            client.authenticate(&mut msg);
            socket.send_to(&msg.finish(Some(&client.key)), server).ok()?;
            let reply = recv_reply(socket, server, &tx)?;
            match reply.msg_type {
                ALLOCATE_SUCCESS => {
                    client.relayed = reply.xor_address(ATTR_XOR_RELAYED_ADDRESS, &tx)?;
                    if let Some(l) = reply.attr(ATTR_LIFETIME).filter(|v| v.len() == 4) {
                        client.lifetime = Duration::from_secs(u64::from(u32::from_be_bytes([l[0], l[1], l[2], l[3]])));
                    }
                    client.refreshed_at = Instant::now();
                    return Some(client);
                }
                ALLOCATE_ERROR if reply.error_code() == Some(438) => {
                    client.nonce = reply.attr(ATTR_NONCE)?.to_vec();
                }
                _ => return None,
            }
        }
        None
    }

    /// The server's address: datagrams from it are TURN traffic, not peer traffic.
    pub fn server(&self) -> SocketAddr {
        self.server
    }

    /// The relayed transport address, advertised to the peer as a `typ relay` candidate.
    pub fn relayed(&self) -> SocketAddr {
        self.relayed
    }

    fn authenticate(&self, msg: &mut StunWriter) {
        msg.attr(ATTR_USERNAME, self.username.as_bytes());
        msg.attr(ATTR_REALM, self.realm.as_bytes());
        msg.attr(ATTR_NONCE, &self.nonce);
    }

    fn create_permission(&self, peer: IpAddr) -> Vec<u8> {
        let tx = new_tx_id();
        let mut msg = StunWriter::new(CREATE_PERMISSION_REQUEST, tx);
        msg.attr(ATTR_XOR_PEER_ADDRESS, &xor_address_value(SocketAddr::new(peer, 0), &tx));
        self.authenticate(&mut msg);
        msg.finish(Some(&self.key))
    }

    /// Wraps a datagram for `peer`. Returns the packets to send to [`Self::server`]: a
    /// CreatePermission first the first time a peer IP is seen (or when it is due), then the
    /// Send indication. The very first packets may be dropped until the permission lands; ICE
    /// retransmits its checks, so that only costs a few milliseconds.
    pub fn wrap(&mut self, peer: SocketAddr, data: &[u8], now: Instant) -> Vec<Vec<u8>> {
        let mut out = Vec::with_capacity(2);
        let due = self
            .permissions
            .get(&peer.ip())
            .is_none_or(|at| now.duration_since(*at) >= PERMISSION_REFRESH);
        if due {
            self.permissions.insert(peer.ip(), now);
            out.push(self.create_permission(peer.ip()));
        }
        let tx = new_tx_id();
        let mut msg = StunWriter::new(SEND_INDICATION, tx);
        msg.attr(ATTR_XOR_PEER_ADDRESS, &xor_address_value(peer, &tx));
        msg.attr(ATTR_DATA, data);
        out.push(msg.finish(None));
        out
    }

    /// Keep-alive: refreshes the allocation before it expires. Returns a packet to send to the
    /// server when one is due.
    pub fn poll(&mut self, now: Instant) -> Option<Vec<u8>> {
        let margin = Duration::from_secs(60).min(self.lifetime / 2);
        if now.duration_since(self.refreshed_at) + margin < self.lifetime {
            return None;
        }
        self.refreshed_at = now;
        let tx = new_tx_id();
        let mut msg = StunWriter::new(REFRESH_REQUEST, tx);
        msg.attr(ATTR_LIFETIME, &REQUESTED_LIFETIME_SECS.to_be_bytes());
        self.authenticate(&mut msg);
        Some(msg.finish(Some(&self.key)))
    }

    /// Handles a datagram from the server. A Data indication yields `(peer, payload)`; responses
    /// only update state (a stale nonce is picked up so the next request is accepted).
    pub fn unwrap<'a>(&mut self, packet: &'a [u8]) -> Option<(SocketAddr, &'a [u8])> {
        let msg = StunMessage::parse(packet)?;
        match msg.msg_type {
            DATA_INDICATION => {
                let peer = msg.xor_address(ATTR_XOR_PEER_ADDRESS, &msg.tx_id)?;
                let data = msg.attr(ATTR_DATA)?;
                Some((peer, data))
            }
            REFRESH_ERROR | CREATE_PERMISSION_ERROR => {
                if msg.error_code() == Some(438)
                    && let Some(nonce) = msg.attr(ATTR_NONCE)
                {
                    self.nonce = nonce.to_vec();
                    // Ask again with the new nonce on the next send / poll.
                    self.permissions.clear();
                    self.refreshed_at = Instant::now() - self.lifetime;
                }
                None
            }
            _ => None,
        }
    }

    #[cfg(test)]
    fn password(&self) -> &str {
        &self.password
    }
}

fn new_tx_id() -> [u8; 12] {
    let mut tx = [0u8; 12];
    let _ = getrandom::fill(&mut tx);
    tx
}

fn recv_reply(socket: &UdpSocket, server: SocketAddr, tx: &[u8; 12]) -> Option<StunMessage<'static>> {
    let mut buf = [0u8; 1500];
    let deadline = Instant::now() + socket.read_timeout().ok().flatten().unwrap_or(Duration::from_millis(800));
    while Instant::now() < deadline {
        let (len, from) = socket.recv_from(&mut buf).ok()?;
        if from != server {
            continue;
        }
        let owned: &'static [u8] = Box::leak(buf[..len].to_vec().into_boxed_slice());
        if let Some(msg) = StunMessage::parse(owned)
            && &msg.tx_id == tx
        {
            return Some(msg);
        }
    }
    None
}

fn long_term_key(username: &str, realm: &str, password: &str) -> [u8; 16] {
    md5(format!("{username}:{realm}:{password}").as_bytes())
}

fn xor_address_value(addr: SocketAddr, _tx: &[u8; 12]) -> Vec<u8> {
    match addr {
        SocketAddr::V4(v4) => {
            let port = v4.port() ^ (MAGIC_COOKIE >> 16) as u16;
            let ip = u32::from(*v4.ip()) ^ MAGIC_COOKIE;
            let mut v = vec![0, 0x01];
            v.extend_from_slice(&port.to_be_bytes());
            v.extend_from_slice(&ip.to_be_bytes());
            v
        }
        // Duo binds IPv4 sockets only.
        SocketAddr::V6(_) => vec![0, 0x01, 0, 0, 0, 0, 0, 0],
    }
}

struct StunWriter {
    buf: Vec<u8>,
}

impl StunWriter {
    fn new(msg_type: u16, tx: [u8; 12]) -> Self {
        let mut buf = Vec::with_capacity(1300);
        buf.extend_from_slice(&msg_type.to_be_bytes());
        buf.extend_from_slice(&[0, 0]);
        buf.extend_from_slice(&MAGIC_COOKIE.to_be_bytes());
        buf.extend_from_slice(&tx);
        Self { buf }
    }

    fn attr(&mut self, kind: u16, value: &[u8]) {
        self.buf.extend_from_slice(&kind.to_be_bytes());
        self.buf.extend_from_slice(&(value.len() as u16).to_be_bytes());
        self.buf.extend_from_slice(value);
        while self.buf.len() % 4 != 0 {
            self.buf.push(0);
        }
    }

    /// Sets the length and, with a key, appends MESSAGE-INTEGRITY (HMAC-SHA1).
    fn finish(mut self, key: Option<&[u8; 16]>) -> Vec<u8> {
        if let Some(key) = key {
            let len_with_mi = (self.buf.len() - 20 + 24) as u16;
            self.buf[2..4].copy_from_slice(&len_with_mi.to_be_bytes());
            let mut mac = Hmac::<Sha1>::new_from_slice(key).expect("hmac accepts any key length");
            mac.update(&self.buf);
            let tag = mac.finalize().into_bytes();
            self.attr(ATTR_MESSAGE_INTEGRITY, &tag);
        } else {
            let len = (self.buf.len() - 20) as u16;
            self.buf[2..4].copy_from_slice(&len.to_be_bytes());
        }
        self.buf
    }
}

struct StunMessage<'a> {
    msg_type: u16,
    tx_id: [u8; 12],
    attrs: Vec<(u16, &'a [u8])>,
}

impl<'a> StunMessage<'a> {
    fn parse(packet: &'a [u8]) -> Option<Self> {
        if packet.len() < 20 || packet[0] & 0xC0 != 0 {
            return None;
        }
        let msg_type = u16::from_be_bytes([packet[0], packet[1]]);
        let len = u16::from_be_bytes([packet[2], packet[3]]) as usize;
        if u32::from_be_bytes([packet[4], packet[5], packet[6], packet[7]]) != MAGIC_COOKIE || 20 + len > packet.len() {
            return None;
        }
        let mut tx_id = [0u8; 12];
        tx_id.copy_from_slice(&packet[8..20]);
        let mut attrs = Vec::new();
        let mut off = 20;
        while off + 4 <= 20 + len {
            let kind = u16::from_be_bytes([packet[off], packet[off + 1]]);
            let alen = u16::from_be_bytes([packet[off + 2], packet[off + 3]]) as usize;
            off += 4;
            if off + alen > 20 + len {
                break;
            }
            attrs.push((kind, &packet[off..off + alen]));
            off += (alen + 3) & !3;
        }
        Some(Self { msg_type, tx_id, attrs })
    }

    fn attr(&self, kind: u16) -> Option<&'a [u8]> {
        self.attrs.iter().find(|(k, _)| *k == kind).map(|(_, v)| *v)
    }

    fn error_code(&self) -> Option<u16> {
        let v = self.attr(ATTR_ERROR_CODE)?;
        (v.len() >= 4).then(|| u16::from(v[2] & 0x07) * 100 + u16::from(v[3]))
    }

    fn xor_address(&self, kind: u16, _tx: &[u8; 12]) -> Option<SocketAddr> {
        let v = self.attr(kind)?;
        if v.len() < 8 || v[1] != 0x01 {
            return None;
        }
        let port = u16::from_be_bytes([v[2], v[3]]) ^ (MAGIC_COOKIE >> 16) as u16;
        let ip = u32::from_be_bytes([v[4], v[5], v[6], v[7]]) ^ MAGIC_COOKIE;
        Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(ip)), port))
    }
}

/// MD5 (RFC 1321), only for the TURN long-term credential key.
fn md5(input: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14,
        20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6,
        10, 15, 21,
    ];
    let k: [u32; 64] = std::array::from_fn(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32);
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) = (0x6745_2301u32, 0xefcd_ab89u32, 0x98ba_dcfeu32, 0x1032_5476u32);
    for chunk in msg.chunks(64) {
        let m: [u32; 16] = std::array::from_fn(|i| u32::from_le_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]));
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..].copy_from_slice(&d0.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn md5_matches_rfc1321_vectors() {
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            hex(&md5(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890")),
            "57edf4a22be3c955ac49da2e2107b67a"
        );
    }

    #[test]
    fn parses_cloudflare_ice_servers_keeping_udp_turn_only() {
        let v = serde_json::json!([
            {"urls": ["stun:stun.cloudflare.com:3478"]},
            {"urls": [
                "turn:turn.cloudflare.com:3478?transport=udp",
                "turn:turn.cloudflare.com:3478?transport=tcp",
                "turns:turn.cloudflare.com:5349?transport=tcp",
                "turn:turn.cloudflare.com:443?transport=udp"
            ], "username": "u", "credential": "p"}
        ]);
        let servers = parse_turn_servers(&v);
        assert_eq!(servers.len(), 2);
        assert_eq!((servers[0].host.as_str(), servers[0].port), ("turn.cloudflare.com", 3478));
        assert_eq!(servers[1].port, 443);
        assert_eq!(servers[0].username, "u");
    }

    #[test]
    fn message_integrity_is_hmac_over_the_message_with_its_length() {
        // RFC 5769 2.4 style check: the HMAC covers the header with a length that already counts
        // MESSAGE-INTEGRITY, so a verifier recomputing it over buf[..len-24] gets the same tag.
        let key = long_term_key("user", "realm", "pass");
        let mut w = StunWriter::new(REFRESH_REQUEST, [7; 12]);
        w.attr(ATTR_USERNAME, b"user");
        let buf = w.finish(Some(&key));
        let len = u16::from_be_bytes([buf[2], buf[3]]) as usize;
        assert_eq!(buf.len(), 20 + len);
        let mut mac = Hmac::<Sha1>::new_from_slice(&key).unwrap();
        mac.update(&buf[..buf.len() - 24]);
        assert_eq!(&buf[buf.len() - 20..], mac.finalize().into_bytes().as_slice());
    }

    /// A fake TURN server on loopback: answers the two Allocates and relays Send/Data indications
    /// to a "peer" socket, so the client's wrap/unwrap is exercised end to end.
    #[test]
    fn allocates_and_relays_through_a_fake_turn_server() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let server_addr = server.local_addr().unwrap();
        let relay_port = UdpSocket::bind("127.0.0.1:0").unwrap(); // the "relayed" address
        let relayed = relay_port.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let mut buf = [0u8; 1500];
            // 1) unauthenticated Allocate -> 401
            let (n, from) = server.recv_from(&mut buf).unwrap();
            let req = StunMessage::parse(&buf[..n]).unwrap();
            assert_eq!(req.msg_type, ALLOCATE_REQUEST);
            let mut w = StunWriter::new(ALLOCATE_ERROR, req.tx_id);
            w.attr(ATTR_ERROR_CODE, &[0, 0, 4, 1]);
            w.attr(ATTR_REALM, b"example.org");
            w.attr(ATTR_NONCE, b"nonce-1");
            server.send_to(&w.finish(None), from).unwrap();
            // 2) authenticated Allocate -> success with XOR-RELAYED-ADDRESS
            let (n, from) = server.recv_from(&mut buf).unwrap();
            let req = StunMessage::parse(&buf[..n]).unwrap();
            assert!(req.attr(ATTR_MESSAGE_INTEGRITY).is_some());
            assert_eq!(req.attr(ATTR_USERNAME), Some(&b"user"[..]));
            let mut w = StunWriter::new(ALLOCATE_SUCCESS, req.tx_id);
            w.attr(ATTR_XOR_RELAYED_ADDRESS, &xor_address_value(relayed, &req.tx_id));
            w.attr(ATTR_LIFETIME, &600u32.to_be_bytes());
            server.send_to(&w.finish(None), from).unwrap();
            // 3) CreatePermission + Send indication -> answer with a Data indication echo
            let mut got_send = None;
            while got_send.is_none() {
                let (n, from) = server.recv_from(&mut buf).unwrap();
                let req = StunMessage::parse(&buf[..n]).unwrap();
                if req.msg_type == SEND_INDICATION {
                    let peer = req.xor_address(ATTR_XOR_PEER_ADDRESS, &req.tx_id).unwrap();
                    got_send = Some((peer, req.attr(ATTR_DATA).unwrap().to_vec(), from));
                }
            }
            let (peer, data, from) = got_send.unwrap();
            let mut w = StunWriter::new(DATA_INDICATION, [9; 12]);
            w.attr(ATTR_XOR_PEER_ADDRESS, &xor_address_value(peer, &[9; 12]));
            w.attr(ATTR_DATA, &[data.as_slice(), b"-echo"].concat());
            server.send_to(&w.finish(None), from).unwrap();
        });

        let client_sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let creds = TurnServer { host: "127.0.0.1".into(), port: server_addr.port(), username: "user".into(), credential: "pass".into() };
        let mut turn = TurnClient::allocate(&client_sock, &[creds], Duration::from_millis(800)).expect("allocation");
        assert_eq!(turn.relayed(), relayed);
        assert_eq!(turn.password(), "pass");
        let peer: SocketAddr = "198.51.100.7:5000".parse().unwrap();
        for pkt in turn.wrap(peer, b"hello", Instant::now()) {
            client_sock.send_to(&pkt, server_addr).unwrap();
        }
        let mut buf = [0u8; 1500];
        let (n, from) = client_sock.recv_from(&mut buf).unwrap();
        assert_eq!(from, turn.server());
        let (from_peer, data) = turn.unwrap(&buf[..n]).expect("data indication");
        assert_eq!(from_peer, peer);
        assert_eq!(data, b"hello-echo");
        handle.join().unwrap();
    }
}
