//! A user-mode NAT for an emulated Ethernet card (in the spirit of QEMU's
//! "slirp"): the guest sees a small private network and reaches the
//! host's network through ordinary host sockets, with no drivers or
//! administrator rights.
//!
//! The network is 10.0.2.0/24: the guest gets 10.0.2.15 from the DHCP
//! server here, the gateway is 10.0.2.2 (which also stands for the host
//! itself: connections to it go to 127.0.0.1), the name server 10.0.2.3.
//! Handled here: ARP for the gateway and name server, DHCP (DISCOVER,
//! REQUEST, INFORM), ICMP echo to the gateway or name server, DNS A
//! queries (answered through the host's resolver, on worker threads),
//! UDP (each guest port gets a host socket) and TCP (each connection is
//! terminated here and carried on a host `TcpStream`: handshake, in-order
//! data with acknowledgements, retransmission by going back to the
//! oldest unacknowledged byte, FIN and RST). Not handled: ICMP to other
//! hosts (raw sockets need privileges), IP fragments, IPv6, inbound
//! connections (no port forwarding).
//!
//! Use: [`Nat::send`] every frame the guest transmits, then call
//! [`Nat::poll`] regularly (every video frame) and hand the frames it
//! returns to the guest's card.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

/// The gateway's (and host's) address on the guest network.
pub const GATEWAY: Ipv4Addr = Ipv4Addr::new(10, 0, 2, 2);
/// The name server's address.
pub const DNS: Ipv4Addr = Ipv4Addr::new(10, 0, 2, 3);
/// The address the DHCP server gives the guest.
pub const GUEST: Ipv4Addr = Ipv4Addr::new(10, 0, 2, 15);
/// The network mask.
pub const MASK: Ipv4Addr = Ipv4Addr::new(255, 255, 255, 0);
/// The hardware address the gateway and name server answer with.
pub const GATEWAY_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x35, 0x02];

const ETH_IP: u16 = 0x0800;
const ETH_ARP: u16 = 0x0806;
const PROTO_ICMP: u8 = 1;
const PROTO_TCP: u8 = 6;
const PROTO_UDP: u8 = 17;

const TCP_FIN: u8 = 0x01;
const TCP_SYN: u8 = 0x02;
const TCP_RST: u8 = 0x04;
const TCP_PSH: u8 = 0x08;
const TCP_ACK: u8 = 0x10;

/// Bytes kept from a host connection before the guest acknowledges them.
const TCP_BUFFER: usize = 256 * 1024;
/// The window advertised to the guest.
const TCP_WINDOW: u16 = 65_535;
/// Unacknowledged data is sent again after this long.
const RETRANSMIT: Duration = Duration::from_millis(1000);
/// A UDP mapping nobody used for this long is dropped.
const UDP_IDLE: Duration = Duration::from_secs(120);

/// What happened (for the status line and tests).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub frames_in: u64,
    pub frames_out: u64,
    /// Bytes of those frames (from the guest, to the guest).
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub arp_replies: u64,
    pub dhcp_offers: u64,
    pub dhcp_acks: u64,
    pub dns_queries: u64,
    pub pings: u64,
    pub udp_out: u64,
    pub tcp_connections: u64,
    pub tcp_bytes_out: u64,
    pub tcp_bytes_in: u64,
}

/// Where a guest flow goes on the host: the gateway means the host itself.
fn host_address(ip: Ipv4Addr, port: u16) -> SocketAddr {
    let ip = if ip == GATEWAY || ip == DNS {
        Ipv4Addr::LOCALHOST
    } else {
        ip
    };
    SocketAddr::from((ip, port))
}

/// The guest-side address a host address shows as.
fn guest_address(addr: SocketAddr) -> (Ipv4Addr, u16) {
    match addr {
        SocketAddr::V4(a) if a.ip().is_loopback() => (GATEWAY, a.port()),
        SocketAddr::V4(a) => (*a.ip(), a.port()),
        SocketAddr::V6(a) => (GATEWAY, a.port()),
    }
}

/// The ones' complement sum of `data` (16-bit big-endian words).
fn sum16(mut acc: u32, data: &[u8]) -> u32 {
    let (words, rest) = data.as_chunks::<2>();
    for c in words {
        acc += u32::from(u16::from_be_bytes(*c));
    }
    if let [b] = rest {
        acc += u32::from(*b) << 8;
    }
    acc
}

fn fold(mut acc: u32) -> u16 {
    while acc > 0xFFFF {
        acc = (acc & 0xFFFF) + (acc >> 16);
    }
    !(acc as u16)
}

/// The TCP/UDP checksum with the pseudo-header.
fn transport_checksum(src: Ipv4Addr, dst: Ipv4Addr, proto: u8, segment: &[u8]) -> u16 {
    let mut acc = sum16(0, &src.octets());
    acc = sum16(acc, &dst.octets());
    acc += u32::from(proto);
    acc += segment.len() as u32;
    fold(sum16(acc, segment))
}

/// An Ethernet frame carrying an IPv4 packet from `src` to `dst`.
fn ip_frame(dst_mac: [u8; 6], src: Ipv4Addr, dst: Ipv4Addr, proto: u8, payload: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(34 + payload.len());
    f.extend_from_slice(&dst_mac);
    f.extend_from_slice(&GATEWAY_MAC);
    f.extend_from_slice(&ETH_IP.to_be_bytes());
    let total = (20 + payload.len()) as u16;
    let mut h = [0u8; 20];
    h[0] = 0x45;
    h[2..4].copy_from_slice(&total.to_be_bytes());
    h[6] = 0x40; // don't fragment
    h[8] = 64;
    h[9] = proto;
    h[12..16].copy_from_slice(&src.octets());
    h[16..20].copy_from_slice(&dst.octets());
    let c = fold(sum16(0, &h));
    h[10..12].copy_from_slice(&c.to_be_bytes());
    f.extend_from_slice(&h);
    f.extend_from_slice(payload);
    f
}

fn udp_segment(src: Ipv4Addr, sport: u16, dst: Ipv4Addr, dport: u16, data: &[u8]) -> Vec<u8> {
    let mut u = Vec::with_capacity(8 + data.len());
    u.extend_from_slice(&sport.to_be_bytes());
    u.extend_from_slice(&dport.to_be_bytes());
    u.extend_from_slice(&((8 + data.len()) as u16).to_be_bytes());
    u.extend_from_slice(&[0, 0]);
    u.extend_from_slice(data);
    let c = transport_checksum(src, dst, PROTO_UDP, &u);
    u[6..8].copy_from_slice(&(if c == 0 { 0xFFFF } else { c }).to_be_bytes());
    u
}

/// One TCP connection, guest side terminated here.
struct Tcp {
    /// The guest's end and the remote end as the guest addresses it.
    guest: (Ipv4Addr, u16),
    remote: (Ipv4Addr, u16),
    stream: Option<TcpStream>,
    connecting: Option<Receiver<std::io::Result<TcpStream>>>,
    /// Next byte expected from the guest.
    rcv_nxt: u32,
    /// Our initial sequence number, oldest unacknowledged and next to send.
    iss: u32,
    snd_una: u32,
    snd_nxt: u32,
    /// Bytes from the host from `snd_una` on (sent or not).
    out: Vec<u8>,
    /// Bytes from the guest not yet written to the host.
    to_host: Vec<u8>,
    guest_window: u32,
    mss: usize,
    /// The guest closed its side (FIN taken).
    guest_fin: bool,
    /// The host closed its side; our FIN is sent once `out` is.
    host_eof: bool,
    fin_sent: bool,
    syn_acked: bool,
    last_progress: Instant,
    ack_due: bool,
    dead: bool,
}

/// The user-mode NAT.
pub struct Nat {
    /// The guest's hardware address, once seen.
    guest_mac: Option<[u8; 6]>,
    udp: HashMap<u16, (UdpSocket, Instant)>,
    tcp: HashMap<(u16, Ipv4Addr, u16), Tcp>,
    /// Finished DNS lookups: (guest port, query, addresses).
    dns_tx: Sender<(u16, Vec<u8>, Vec<Ipv4Addr>)>,
    dns_rx: Receiver<(u16, Vec<u8>, Vec<Ipv4Addr>)>,
    out: Vec<Vec<u8>>,
    next_iss: u32,
    pub stats: Stats,
    /// When `Some`, a line for every frame in and out (diagnostics).
    pub log: Option<Vec<String>>,
    /// Only the host itself is reachable (the gateway address): other
    /// destinations are refused and names resolve only to loopback
    /// addresses. For tests that must not touch the outside network.
    pub host_only: bool,
}

impl Default for Nat {
    fn default() -> Self {
        Nat::new()
    }
}

impl Nat {
    pub fn new() -> Nat {
        let (dns_tx, dns_rx) = channel();
        Nat {
            guest_mac: None,
            udp: HashMap::new(),
            tcp: HashMap::new(),
            dns_tx,
            dns_rx,
            out: Vec::new(),
            next_iss: 0x1000_0000,
            stats: Stats::default(),
            log: None,
            host_only: false,
        }
    }

    fn emit(&mut self, frame: Vec<u8>) {
        if let Some(log) = self.log.as_mut() {
            log.push(format!("out {}", describe(&frame)));
        }
        self.stats.frames_out += 1;
        self.stats.bytes_out += frame.len() as u64;
        self.out.push(frame);
    }

    fn guest_mac(&self) -> [u8; 6] {
        self.guest_mac.unwrap_or([0xFF; 6])
    }

    /// A frame the guest sent.
    pub fn send(&mut self, frame: &[u8]) {
        if frame.len() < 14 {
            return;
        }
        self.stats.frames_in += 1;
        self.stats.bytes_in += frame.len() as u64;
        if let Some(log) = self.log.as_mut() {
            log.push(format!("in  {}", describe(frame)));
        }
        let src: [u8; 6] = frame[6..12].try_into().unwrap();
        match u16::from_be_bytes([frame[12], frame[13]]) {
            ETH_ARP => self.arp(src, &frame[14..]),
            ETH_IP => {
                self.guest_mac = Some(src);
                self.ip(&frame[14..]);
            }
            _ => {}
        }
    }

    fn arp(&mut self, src_mac: [u8; 6], a: &[u8]) {
        // Ethernet/IPv4 requests only.
        if a.len() < 28 || a[0..8] != [0, 1, 8, 0, 6, 4, 0, 1] {
            return;
        }
        let sender_ip = &a[14..18];
        let target = Ipv4Addr::new(a[24], a[25], a[26], a[27]);
        if target == GUEST || target.octets()[..3] != [10, 0, 2] {
            return;
        }
        self.guest_mac = Some(src_mac);
        let mut f = Vec::with_capacity(42);
        f.extend_from_slice(&src_mac);
        f.extend_from_slice(&GATEWAY_MAC);
        f.extend_from_slice(&ETH_ARP.to_be_bytes());
        f.extend_from_slice(&[0, 1, 8, 0, 6, 4, 0, 2]);
        f.extend_from_slice(&GATEWAY_MAC);
        f.extend_from_slice(&target.octets());
        f.extend_from_slice(&src_mac);
        f.extend_from_slice(sender_ip);
        self.stats.arp_replies += 1;
        self.emit(f);
    }

    fn ip(&mut self, p: &[u8]) {
        if p.len() < 20 || p[0] >> 4 != 4 {
            return;
        }
        let ihl = usize::from(p[0] & 15) * 4;
        let total = usize::from(u16::from_be_bytes([p[2], p[3]])).min(p.len());
        if ihl < 20 || total < ihl {
            return;
        }
        // Fragments are not reassembled.
        if u16::from_be_bytes([p[6], p[7]]) & 0x3FFF != 0 {
            return;
        }
        let src = Ipv4Addr::new(p[12], p[13], p[14], p[15]);
        let dst = Ipv4Addr::new(p[16], p[17], p[18], p[19]);
        let body = &p[ihl..total];
        match p[9] {
            PROTO_ICMP => self.icmp(src, dst, body),
            PROTO_UDP => self.udp(src, dst, body),
            PROTO_TCP => self.tcp_segment(src, dst, body),
            _ => {}
        }
    }

    fn icmp(&mut self, src: Ipv4Addr, dst: Ipv4Addr, m: &[u8]) {
        // Echo requests to the gateway or name server are answered here.
        if m.len() < 8 || m[0] != 8 || (dst != GATEWAY && dst != DNS) {
            return;
        }
        let mut r = m.to_vec();
        r[0] = 0;
        r[2..4].fill(0);
        let c = fold(sum16(0, &r));
        r[2..4].copy_from_slice(&c.to_be_bytes());
        self.stats.pings += 1;
        let f = ip_frame(self.guest_mac(), dst, src, PROTO_ICMP, &r);
        self.emit(f);
    }

    fn udp(&mut self, src: Ipv4Addr, dst: Ipv4Addr, u: &[u8]) {
        if u.len() < 8 {
            return;
        }
        let sport = u16::from_be_bytes([u[0], u[1]]);
        let dport = u16::from_be_bytes([u[2], u[3]]);
        let len = usize::from(u16::from_be_bytes([u[4], u[5]])).clamp(8, u.len());
        let data = &u[8..len];
        if dport == 67 {
            self.dhcp(data);
            return;
        }
        if dst == DNS && dport == 53 {
            self.dns(sport, data);
            return;
        }
        if dst.is_broadcast() || dst.is_multicast() || dst.octets()[3] == 255 {
            return;
        }
        if self.host_only && dst != GATEWAY {
            return;
        }
        let _ = src;
        let now = Instant::now();
        let entry = match self.udp.entry(sport) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(v) => {
                let Ok(s) = UdpSocket::bind("0.0.0.0:0") else {
                    return;
                };
                if s.set_nonblocking(true).is_err() {
                    return;
                }
                v.insert((s, now))
            }
        };
        entry.1 = now;
        if entry.0.send_to(data, host_address(dst, dport)).is_ok() {
            self.stats.udp_out += 1;
        }
    }

    /// The DHCP server: one address, 10.0.2.15, for whoever asks.
    fn dhcp(&mut self, b: &[u8]) {
        if b.len() < 240 || b[0] != 1 || b[236..240] != [99, 130, 83, 99] {
            return;
        }
        let mut kind = 0u8;
        let mut i = 240;
        while i + 1 < b.len() && b[i] != 255 {
            if b[i] == 0 {
                i += 1;
                continue;
            }
            let len = usize::from(b[i + 1]);
            if b[i] == 53 && len >= 1 && i + 2 < b.len() {
                kind = b[i + 2];
            }
            i += 2 + len;
        }
        let reply = match kind {
            1 => 2, // DISCOVER -> OFFER
            3 => 5, // REQUEST -> ACK
            8 => 5, // INFORM -> ACK
            _ => return,
        };
        let mut r = vec![0u8; 240];
        r[0] = 2;
        r[1] = 1;
        r[2] = 6;
        r[4..8].copy_from_slice(&b[4..8]); // xid
        r[10..12].copy_from_slice(&b[10..12]); // flags
        if kind != 8 {
            r[16..20].copy_from_slice(&GUEST.octets());
        } else {
            r[12..16].copy_from_slice(&b[12..16]);
        }
        r[20..24].copy_from_slice(&GATEWAY.octets());
        r[28..44].copy_from_slice(&b[28..44]); // chaddr
        r[236..240].copy_from_slice(&[99, 130, 83, 99]);
        let mut opt = |code: u8, data: &[u8]| {
            r.push(code);
            r.push(data.len() as u8);
            r.extend_from_slice(data);
        };
        opt(53, &[reply]);
        opt(54, &GATEWAY.octets());
        if kind != 8 {
            opt(51, &86_400u32.to_be_bytes());
            opt(58, &43_200u32.to_be_bytes());
            opt(59, &75_600u32.to_be_bytes());
        }
        opt(1, &MASK.octets());
        opt(3, &GATEWAY.octets());
        opt(6, &DNS.octets());
        opt(28, &[10, 0, 2, 255]);
        r.push(255);
        if r.len() < 300 {
            r.resize(300, 0);
        }
        let mac: [u8; 6] = b[28..34].try_into().unwrap();
        self.guest_mac = Some(mac);
        // RFC 2131: with the broadcast flag clear, the reply goes to the
        // client's hardware address and the offered address. Mac OS 9's
        // Open Transport clears the flag and drops broadcast replies while
        // it has no address (it took one only after giving itself a
        // link-local address).
        let broadcast = b[10] & 0x80 != 0;
        let (dst_mac, dst_ip) = if broadcast {
            ([0xFF; 6], Ipv4Addr::BROADCAST)
        } else if kind == 8 {
            (mac, Ipv4Addr::new(b[12], b[13], b[14], b[15]))
        } else {
            (mac, GUEST)
        };
        let u = udp_segment(GATEWAY, 67, dst_ip, 68, &r);
        let f = ip_frame(dst_mac, GATEWAY, dst_ip, PROTO_UDP, &u);
        if reply == 2 {
            self.stats.dhcp_offers += 1;
        } else {
            self.stats.dhcp_acks += 1;
        }
        self.emit(f);
    }

    /// A DNS query to 10.0.2.3: A records through the host's resolver (on
    /// a worker thread); other kinds get an empty answer.
    fn dns(&mut self, sport: u16, q: &[u8]) {
        if q.len() < 12 || q[2] & 0x80 != 0 {
            return;
        }
        self.stats.dns_queries += 1;
        let Some((name, qtype, end)) = parse_question(q) else {
            return;
        };
        let query = q[..end].to_vec();
        let tx = self.dns_tx.clone();
        if qtype != 1 || name.is_empty() {
            let _ = tx.send((sport, query, Vec::new()));
            return;
        }
        let host_only = self.host_only;
        std::thread::spawn(move || {
            if host_only && !name.eq_ignore_ascii_case("localhost") {
                let _ = tx.send((sport, query, Vec::new()));
                return;
            }
            let addrs: Vec<Ipv4Addr> = (name.as_str(), 0)
                .to_socket_addrs()
                .map(|it| {
                    it.filter_map(|a| match a {
                        SocketAddr::V4(v) => Some(*v.ip()),
                        SocketAddr::V6(_) => None,
                    })
                    .collect()
                })
                .unwrap_or_default();
            let _ = tx.send((sport, query, addrs));
        });
    }

    fn dns_answer(&mut self, sport: u16, query: &[u8], addrs: &[Ipv4Addr]) {
        let mut r = query.to_vec();
        r[2] = 0x80 | (query[2] & 0x01); // response, recursion desired echoed
        r[3] = 0x80
            | if addrs.is_empty() && is_a_query(query) {
                3
            } else {
                0
            };
        r[6..8].copy_from_slice(&(addrs.len() as u16).to_be_bytes());
        r[8..12].fill(0);
        for a in addrs {
            r.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1]);
            r.extend_from_slice(&300u32.to_be_bytes());
            r.extend_from_slice(&[0, 4]);
            r.extend_from_slice(&a.octets());
        }
        let u = udp_segment(DNS, 53, GUEST, sport, &r);
        let f = ip_frame(self.guest_mac(), DNS, GUEST, PROTO_UDP, &u);
        self.emit(f);
    }

    fn tcp_segment(&mut self, src: Ipv4Addr, dst: Ipv4Addr, t: &[u8]) {
        if t.len() < 20 {
            return;
        }
        let sport = u16::from_be_bytes([t[0], t[1]]);
        let dport = u16::from_be_bytes([t[2], t[3]]);
        let seq = u32::from_be_bytes([t[4], t[5], t[6], t[7]]);
        let ack = u32::from_be_bytes([t[8], t[9], t[10], t[11]]);
        let off = usize::from(t[12] >> 4) * 4;
        let flags = t[13];
        let window = u32::from(u16::from_be_bytes([t[14], t[15]]));
        if off < 20 || off > t.len() {
            return;
        }
        let data = &t[off..];
        let key = (sport, dst, dport);
        if flags & TCP_SYN != 0 && flags & TCP_ACK == 0 {
            if self.tcp.contains_key(&key) {
                return; // a repeated SYN: the answer is on its way
            }
            let mut mss = 1460usize;
            let mut i = 20;
            while i < off {
                match t[i] {
                    0 => break,
                    1 => i += 1,
                    k => {
                        let len = usize::from(t.get(i + 1).copied().unwrap_or(2)).max(2);
                        if k == 2 && len == 4 && i + 4 <= off {
                            mss = usize::from(u16::from_be_bytes([t[i + 2], t[i + 3]]));
                        }
                        i += len;
                    }
                }
            }
            let (tx, rx) = channel();
            let target = host_address(dst, dport);
            let refused = self.host_only && dst != GATEWAY;
            std::thread::spawn(move || {
                let r = if refused {
                    Err(std::io::Error::from(ErrorKind::PermissionDenied))
                } else {
                    TcpStream::connect_timeout(&target, Duration::from_secs(10))
                };
                let _ = tx.send(r);
            });
            let iss = self.next_iss;
            self.next_iss = self.next_iss.wrapping_add(0x0100_0000);
            self.stats.tcp_connections += 1;
            self.tcp.insert(
                key,
                Tcp {
                    guest: (src, sport),
                    remote: (dst, dport),
                    stream: None,
                    connecting: Some(rx),
                    rcv_nxt: seq.wrapping_add(1),
                    iss,
                    snd_una: iss,
                    snd_nxt: iss,
                    out: Vec::new(),
                    to_host: Vec::new(),
                    guest_window: window,
                    mss: mss.clamp(536, 1460),
                    guest_fin: false,
                    host_eof: false,
                    fin_sent: false,
                    syn_acked: false,
                    last_progress: Instant::now(),
                    ack_due: false,
                    dead: false,
                },
            );
            return;
        }
        let Some(c) = self.tcp.get_mut(&key) else {
            if flags & TCP_RST == 0 {
                // Nothing known about it: reset.
                let reply_ack = seq.wrapping_add(data.len() as u32);
                let seg = tcp_bytes(
                    (dst, dport),
                    (src, sport),
                    ack,
                    reply_ack,
                    TCP_RST | TCP_ACK,
                    0,
                    &[],
                    None,
                );
                let f = ip_frame(self.guest_mac(), dst, src, PROTO_TCP, &seg);
                self.emit(f);
            }
            return;
        };
        if flags & TCP_RST != 0 {
            c.dead = true;
            if let Some(s) = &c.stream {
                let _ = s.shutdown(Shutdown::Both);
            }
            return;
        }
        c.guest_window = window;
        if flags & TCP_ACK != 0 {
            let acked = ack.wrapping_sub(c.snd_una);
            let in_flight = c.snd_nxt.wrapping_sub(c.snd_una);
            if acked > 0 && acked <= in_flight {
                let mut n = acked as usize;
                if !c.syn_acked {
                    c.syn_acked = true;
                    n -= 1;
                }
                let data_acked = n.min(c.out.len());
                c.out.drain(..data_acked);
                c.snd_una = ack;
                c.last_progress = Instant::now();
            }
        }
        if !data.is_empty() {
            if seq == c.rcv_nxt {
                c.to_host.extend_from_slice(data);
                c.rcv_nxt = c.rcv_nxt.wrapping_add(data.len() as u32);
                self.stats.tcp_bytes_out += data.len() as u64;
            }
            c.ack_due = true;
        }
        if flags & TCP_FIN != 0 && seq.wrapping_add(data.len() as u32) == c.rcv_nxt {
            c.rcv_nxt = c.rcv_nxt.wrapping_add(1);
            c.guest_fin = true;
            c.ack_due = true;
        }
    }

    /// Move data between the host and the guest; the frames for the guest.
    pub fn poll(&mut self) -> Vec<Vec<u8>> {
        while let Ok((port, query, addrs)) = self.dns_rx.try_recv() {
            self.dns_answer(port, &query, &addrs);
        }
        self.poll_udp();
        self.poll_tcp();
        std::mem::take(&mut self.out)
    }

    fn poll_udp(&mut self) {
        let mac = self.guest_mac();
        let mut buf = vec![0u8; 65_536];
        let mut frames = Vec::new();
        let now = Instant::now();
        self.udp
            .retain(|_, (_, last)| now.duration_since(*last) < UDP_IDLE);
        for (port, (sock, last)) in &mut self.udp {
            while let Ok((n, from)) = sock.recv_from(&mut buf) {
                *last = now;
                let (ip, sport) = guest_address(from);
                let u = udp_segment(ip, sport, GUEST, *port, &buf[..n]);
                frames.push(ip_frame(mac, ip, GUEST, PROTO_UDP, &u));
            }
        }
        for f in frames {
            self.emit(f);
        }
    }

    fn poll_tcp(&mut self) {
        let mac = self.guest_mac();
        let mut frames = Vec::new();
        let mut buf = vec![0u8; 65_536];
        for c in self.tcp.values_mut() {
            // The host connection.
            if let Some(rx) = &c.connecting {
                match rx.try_recv() {
                    Ok(Ok(s)) => {
                        let _ = s.set_nonblocking(true);
                        let _ = s.set_nodelay(true);
                        c.stream = Some(s);
                        c.connecting = None;
                        // SYN-ACK with our MSS.
                        let seg = tcp_bytes(
                            c.remote,
                            c.guest,
                            c.iss,
                            c.rcv_nxt,
                            TCP_SYN | TCP_ACK,
                            TCP_WINDOW,
                            &[],
                            Some(1460),
                        );
                        c.snd_nxt = c.iss.wrapping_add(1);
                        c.last_progress = Instant::now();
                        frames.push(ip_frame(mac, c.remote.0, c.guest.0, PROTO_TCP, &seg));
                    }
                    Ok(Err(_)) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        let seg = tcp_bytes(
                            c.remote,
                            c.guest,
                            0,
                            c.rcv_nxt,
                            TCP_RST | TCP_ACK,
                            0,
                            &[],
                            None,
                        );
                        frames.push(ip_frame(mac, c.remote.0, c.guest.0, PROTO_TCP, &seg));
                        c.dead = true;
                        c.connecting = None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
                continue;
            }
            let Some(stream) = c.stream.as_mut() else {
                continue;
            };
            // Guest to host.
            while !c.to_host.is_empty() {
                match stream.write(&c.to_host) {
                    Ok(0) => break,
                    Ok(n) => {
                        c.to_host.drain(..n);
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(_) => {
                        c.dead = true;
                        break;
                    }
                }
            }
            if c.guest_fin && c.to_host.is_empty() {
                let _ = stream.shutdown(Shutdown::Write);
            }
            // Host to guest: read while there is room.
            while !c.host_eof && c.out.len() < TCP_BUFFER {
                let room = (TCP_BUFFER - c.out.len()).min(buf.len());
                match stream.read(&mut buf[..room]) {
                    Ok(0) => c.host_eof = true,
                    Ok(n) => c.out.extend_from_slice(&buf[..n]),
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(_) => {
                        c.host_eof = true;
                        break;
                    }
                }
            }
            if !c.syn_acked {
                // Our SYN-ACK went unanswered: send it again.
                if c.last_progress.elapsed() > RETRANSMIT {
                    let seg = tcp_bytes(
                        c.remote,
                        c.guest,
                        c.iss,
                        c.rcv_nxt,
                        TCP_SYN | TCP_ACK,
                        TCP_WINDOW,
                        &[],
                        Some(1460),
                    );
                    c.last_progress = Instant::now();
                    frames.push(ip_frame(mac, c.remote.0, c.guest.0, PROTO_TCP, &seg));
                }
                continue;
            }
            // Retransmission: go back to the oldest unacknowledged byte.
            let in_flight = c.snd_nxt.wrapping_sub(c.snd_una);
            if in_flight > 0 && c.last_progress.elapsed() > RETRANSMIT {
                c.snd_nxt = c.snd_una;
                if c.fin_sent && c.out.is_empty() {
                    c.fin_sent = false;
                }
                c.last_progress = Instant::now();
            }
            // New data, as far as the guest's window goes.
            let window = c.guest_window.max(1) as usize;
            loop {
                let sent = c.snd_nxt.wrapping_sub(c.snd_una) as usize;
                let sent = sent.min(c.out.len());
                if sent >= c.out.len() || sent >= window {
                    break;
                }
                let n = (c.out.len() - sent).min(c.mss).min(window - sent);
                let seg = tcp_bytes(
                    c.remote,
                    c.guest,
                    c.snd_nxt,
                    c.rcv_nxt,
                    TCP_ACK | TCP_PSH,
                    TCP_WINDOW,
                    &c.out[sent..sent + n],
                    None,
                );
                c.snd_nxt = c.snd_nxt.wrapping_add(n as u32);
                c.ack_due = false;
                frames.push(ip_frame(mac, c.remote.0, c.guest.0, PROTO_TCP, &seg));
            }
            let all_sent = c.snd_nxt.wrapping_sub(c.snd_una) as usize >= c.out.len();
            if c.host_eof && all_sent && !c.fin_sent {
                let seg = tcp_bytes(
                    c.remote,
                    c.guest,
                    c.snd_nxt,
                    c.rcv_nxt,
                    TCP_FIN | TCP_ACK,
                    TCP_WINDOW,
                    &[],
                    None,
                );
                c.snd_nxt = c.snd_nxt.wrapping_add(1);
                c.fin_sent = true;
                c.ack_due = false;
                frames.push(ip_frame(mac, c.remote.0, c.guest.0, PROTO_TCP, &seg));
            }
            if c.ack_due {
                let seg = tcp_bytes(
                    c.remote,
                    c.guest,
                    c.snd_nxt,
                    c.rcv_nxt,
                    TCP_ACK,
                    TCP_WINDOW,
                    &[],
                    None,
                );
                c.ack_due = false;
                frames.push(ip_frame(mac, c.remote.0, c.guest.0, PROTO_TCP, &seg));
            }
            // Both sides closed and our FIN acknowledged: done.
            if c.guest_fin && c.fin_sent && c.snd_una == c.snd_nxt {
                c.dead = true;
            }
        }
        self.tcp.retain(|_, c| !c.dead);
        for f in frames {
            if let Some(payload) = f.get(54..) {
                self.stats.tcp_bytes_in += payload.len() as u64;
            }
            self.emit(f);
        }
    }
}

/// A TCP segment (header and data) with its checksum.
#[allow(clippy::too_many_arguments)] // the header's fields
fn tcp_bytes(
    src: (Ipv4Addr, u16),
    dst: (Ipv4Addr, u16),
    seq: u32,
    ack: u32,
    flags: u8,
    window: u16,
    data: &[u8],
    mss: Option<u16>,
) -> Vec<u8> {
    let hlen = if mss.is_some() { 24 } else { 20 };
    let mut t = vec![0u8; hlen];
    t[0..2].copy_from_slice(&src.1.to_be_bytes());
    t[2..4].copy_from_slice(&dst.1.to_be_bytes());
    t[4..8].copy_from_slice(&seq.to_be_bytes());
    t[8..12].copy_from_slice(&ack.to_be_bytes());
    t[12] = ((hlen / 4) as u8) << 4;
    t[13] = flags;
    t[14..16].copy_from_slice(&window.to_be_bytes());
    if let Some(m) = mss {
        t[20..24].copy_from_slice(&[2, 4, (m >> 8) as u8, m as u8]);
    }
    t.extend_from_slice(data);
    let c = transport_checksum(src.0, dst.0, PROTO_TCP, &t);
    t[16..18].copy_from_slice(&c.to_be_bytes());
    t
}

/// A frame in one line (diagnostics).
pub fn describe(f: &[u8]) -> String {
    if f.len() < 14 {
        return format!("runt {}", f.len());
    }
    let kind = u16::from_be_bytes([f[12], f[13]]);
    let head = format!(
        "{:02x?}->{:02x?} {kind:04x} len {}",
        &f[6..12],
        &f[0..6],
        f.len()
    );
    if kind != ETH_IP || f.len() < 34 {
        return format!("{head} {:02x?}", &f[14..f.len().min(42)]);
    }
    let p = &f[14..];
    let ihl = usize::from(p[0] & 15) * 4;
    let (src, dst) = (
        Ipv4Addr::new(p[12], p[13], p[14], p[15]),
        Ipv4Addr::new(p[16], p[17], p[18], p[19]),
    );
    let body = p.get(ihl..).unwrap_or(&[]);
    let port = |i: usize| {
        body.get(i..i + 2)
            .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
    };
    match p[9] {
        PROTO_UDP => {
            let extra = if port(2) == 67 || port(2) == 68 {
                let d = body.get(8..).unwrap_or(&[]);
                let kind = d
                    .windows(2)
                    .skip(240)
                    .find(|w| w[0] == 53)
                    .and_then(|_| d.get(242).copied())
                    .unwrap_or(0);
                format!(
                    " DHCP op {} type {kind} flags {:04x} ciaddr {:02x?} opts {:02x?}",
                    d.first().copied().unwrap_or(0),
                    d.get(10..12)
                        .map_or(0, |b| u16::from_be_bytes([b[0], b[1]])),
                    d.get(12..16).unwrap_or(&[]),
                    d.get(240..d.len().min(300)).unwrap_or(&[])
                )
            } else {
                String::new()
            };
            format!("{head} UDP {src}:{} -> {dst}:{}{extra}", port(0), port(2))
        }
        PROTO_TCP => format!(
            "{head} TCP {src}:{} -> {dst}:{} flags {:02x}",
            port(0),
            port(2),
            body.get(13).copied().unwrap_or(0)
        ),
        proto => format!("{head} IP {proto} {src} -> {dst}"),
    }
}

/// The first question of a DNS message: (name, type, end of the question).
fn parse_question(q: &[u8]) -> Option<(String, u16, usize)> {
    if u16::from_be_bytes([q[4], q[5]]) == 0 {
        return None;
    }
    let mut i = 12;
    let mut labels = Vec::new();
    loop {
        let len = usize::from(*q.get(i)?);
        if len == 0 {
            i += 1;
            break;
        }
        if len > 63 {
            return None;
        }
        labels.push(String::from_utf8_lossy(q.get(i + 1..i + 1 + len)?).into_owned());
        i += 1 + len;
    }
    let qtype = u16::from_be_bytes([*q.get(i)?, *q.get(i + 1)?]);
    Some((labels.join("."), qtype, i + 4))
}

fn is_a_query(q: &[u8]) -> bool {
    parse_question(q).is_some_and(|(_, t, _)| t == 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    const MAC: [u8; 6] = [0x02, 0x00, 0x47, 0x33, 0x00, 0x01];

    fn eth(dst: [u8; 6], kind: u16, payload: &[u8]) -> Vec<u8> {
        let mut f = dst.to_vec();
        f.extend_from_slice(&MAC);
        f.extend_from_slice(&kind.to_be_bytes());
        f.extend_from_slice(payload);
        f
    }

    fn guest_ip(dst: Ipv4Addr, proto: u8, payload: &[u8]) -> Vec<u8> {
        let mut f = ip_frame(GATEWAY_MAC, GUEST, dst, proto, payload);
        f[6..12].copy_from_slice(&MAC);
        f
    }

    /// Poll until a frame matching `want` comes, for up to two seconds.
    fn wait(nat: &mut Nat, want: impl Fn(&[u8]) -> bool) -> Vec<u8> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            for f in nat.poll() {
                if want(&f) {
                    return f;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no such frame");
    }

    fn tcp_of(f: &[u8]) -> Option<&[u8]> {
        (f.len() > 34 && f[12..14] == [8, 0] && f[23] == PROTO_TCP).then(|| &f[34..])
    }

    #[test]
    fn arp_dhcp_and_ping_are_answered_here() {
        let mut nat = Nat::new();
        // ARP: who has 10.0.2.2?
        let mut a = vec![0, 1, 8, 0, 6, 4, 0, 1];
        a.extend_from_slice(&MAC);
        a.extend_from_slice(&[0, 0, 0, 0]);
        a.extend_from_slice(&[0; 6]);
        a.extend_from_slice(&GATEWAY.octets());
        nat.send(&eth([0xFF; 6], ETH_ARP, &a));
        let r = nat.poll();
        assert_eq!(r.len(), 1);
        assert_eq!(&r[0][0..6], &MAC);
        assert_eq!(&r[0][22..28], &GATEWAY_MAC, "the gateway's address");
        // DHCP: DISCOVER, then REQUEST.
        for (kind, want) in [(1u8, 2u8), (3, 5)] {
            let mut b = vec![0u8; 240];
            b[0] = 1;
            b[1] = 1;
            b[2] = 6;
            b[4..8].copy_from_slice(&0x1234_5678u32.to_be_bytes());
            b[28..34].copy_from_slice(&MAC);
            b[236..240].copy_from_slice(&[99, 130, 83, 99]);
            b.extend_from_slice(&[53, 1, kind, 255]);
            let u = udp_segment(Ipv4Addr::UNSPECIFIED, 68, Ipv4Addr::BROADCAST, 67, &b);
            let mut f = ip_frame(
                [0xFF; 6],
                Ipv4Addr::UNSPECIFIED,
                Ipv4Addr::BROADCAST,
                PROTO_UDP,
                &u,
            );
            f[6..12].copy_from_slice(&MAC);
            nat.send(&f);
            let r = nat.poll();
            assert_eq!(r.len(), 1);
            let dhcp = &r[0][42..];
            assert_eq!(&dhcp[4..8], &0x1234_5678u32.to_be_bytes());
            assert_eq!(&dhcp[16..20], &GUEST.octets(), "yiaddr");
            assert_eq!(&dhcp[240..243], &[53, 1, want]);
            // Router and name server among the options.
            assert!(dhcp.windows(6).any(|w| w == [3, 4, 10, 0, 2, 2]));
            assert!(dhcp.windows(6).any(|w| w == [6, 4, 10, 0, 2, 3]));
        }
        assert_eq!((nat.stats.dhcp_offers, nat.stats.dhcp_acks), (1, 1));
        // Ping the gateway.
        let mut e = vec![8, 0, 0, 0, 0x12, 0x34, 0, 1, b'h', b'i'];
        let c = fold(sum16(0, &e));
        e[2..4].copy_from_slice(&c.to_be_bytes());
        nat.send(&guest_ip(GATEWAY, PROTO_ICMP, &e));
        let r = nat.poll();
        assert_eq!(r.len(), 1);
        let icmp = &r[0][34..];
        assert_eq!(icmp[0], 0, "echo reply");
        assert_eq!(&icmp[4..], &e[4..]);
        assert_eq!(fold(sum16(0, icmp)), 0, "checksum");
    }

    #[test]
    fn udp_goes_through_a_host_socket_and_comes_back() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let mut nat = Nat::new();
        let u = udp_segment(GUEST, 5000, GATEWAY, port, b"ping");
        nat.send(&guest_ip(GATEWAY, PROTO_UDP, &u));
        let mut buf = [0u8; 64];
        server
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let (n, from) = server.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"ping");
        server.send_to(b"pong", from).unwrap();
        let f = wait(&mut nat, |f| f.len() > 42 && f[23] == PROTO_UDP);
        assert_eq!(&f[26..30], &GATEWAY.octets(), "from the gateway");
        assert_eq!(u16::from_be_bytes([f[36], f[37]]), 5000);
        assert_eq!(&f[42..], b"pong");
        assert_eq!(transport_checksum(GATEWAY, GUEST, PROTO_UDP, &f[34..]), 0);
    }

    #[test]
    fn dns_answers_localhost() {
        let mut nat = Nat::new();
        let mut q = vec![0xAB, 0xCD, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        q.extend_from_slice(b"\x09localhost\x00\x00\x01\x00\x01");
        let u = udp_segment(GUEST, 4000, DNS, 53, &q);
        nat.send(&guest_ip(DNS, PROTO_UDP, &u));
        let f = wait(&mut nat, |f| f.len() > 42 && f[23] == PROTO_UDP);
        let r = &f[42..];
        assert_eq!(&r[0..2], &[0xAB, 0xCD]);
        assert_eq!(r[2] & 0x80, 0x80, "a response");
        assert!(u16::from_be_bytes([r[6], r[7]]) >= 1, "an answer");
        assert_eq!(&r[r.len() - 4..], &[127, 0, 0, 1]);
    }

    #[test]
    fn a_tcp_connection_is_carried_to_a_host_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            while !got.ends_with(b"\r\n\r\n") {
                let n = s.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
            }
            // A reply larger than one segment.
            let body = vec![b'x'; 5000];
            s.write_all(b"HTTP/1.0 200 OK\r\n\r\n").unwrap();
            s.write_all(&body).unwrap();
            got
        });
        let mut nat = Nat::new();
        let send = |nat: &mut Nat, seq: u32, ack: u32, flags: u8, data: &[u8]| {
            let t = tcp_bytes(
                (GUEST, 1025),
                (GATEWAY, port),
                seq,
                ack,
                flags,
                8192,
                data,
                None,
            );
            nat.send(&guest_ip(GATEWAY, PROTO_TCP, &t));
        };
        send(&mut nat, 100, 0, TCP_SYN, &[]);
        let f = wait(&mut nat, |f| tcp_of(f).is_some());
        let t = tcp_of(&f).unwrap();
        assert_eq!(t[13], TCP_SYN | TCP_ACK);
        assert_eq!(u32::from_be_bytes(t[8..12].try_into().unwrap()), 101);
        assert_eq!(transport_checksum(GATEWAY, GUEST, PROTO_TCP, t), 0);
        let iss = u32::from_be_bytes(t[4..8].try_into().unwrap());
        let request = b"GET / HTTP/1.0\r\n\r\n";
        send(&mut nat, 101, iss + 1, TCP_ACK | TCP_PSH, request);
        // Collect the reply, acknowledging as it comes, until the FIN.
        let mut got = Vec::new();
        let mut next = iss + 1;
        let t0 = Instant::now();
        let mut fin = false;
        while !fin && t0.elapsed() < Duration::from_secs(5) {
            for f in nat.poll() {
                let Some(t) = tcp_of(&f) else { continue };
                let seq = u32::from_be_bytes(t[4..8].try_into().unwrap());
                let data = &t[usize::from(t[12] >> 4) * 4..];
                if seq == next && !data.is_empty() {
                    got.extend_from_slice(data);
                    next += data.len() as u32;
                }
                if t[13] & TCP_FIN != 0 && seq == next {
                    next += 1;
                    fin = true;
                }
            }
            let req_end = 101 + request.len() as u32;
            send(&mut nat, req_end, next, TCP_ACK, &[]);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(fin, "the host closed and the FIN came");
        assert_eq!(server.join().unwrap(), request);
        assert!(got.starts_with(b"HTTP/1.0 200 OK\r\n\r\n"));
        assert_eq!(got.len(), 19 + 5000);
        // The guest closes too: the connection is gone.
        send(
            &mut nat,
            101 + request.len() as u32,
            next,
            TCP_FIN | TCP_ACK,
            &[],
        );
        nat.poll();
        assert!(nat.tcp.is_empty() || nat.tcp.values().all(|c| c.guest_fin));
        assert_eq!(nat.stats.tcp_connections, 1);
    }

    #[test]
    fn host_only_refuses_the_outside() {
        let mut nat = Nat::new();
        nat.host_only = true;
        let outside = Ipv4Addr::new(17, 253, 144, 10);
        let t = tcp_bytes((GUEST, 1027), (outside, 80), 7, 0, TCP_SYN, 8192, &[], None);
        nat.send(&guest_ip(outside, PROTO_TCP, &t));
        let f = wait(&mut nat, |f| tcp_of(f).is_some());
        assert_eq!(tcp_of(&f).unwrap()[13] & TCP_RST, TCP_RST);
        let mut q = vec![0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        q.extend_from_slice(b"\x05apple\x03com\x00\x00\x01\x00\x01");
        let u = udp_segment(GUEST, 4001, DNS, 53, &q);
        nat.send(&guest_ip(DNS, PROTO_UDP, &u));
        let f = wait(&mut nat, |f| f.len() > 42 && f[23] == PROTO_UDP);
        assert_eq!(f[42 + 3] & 0x0F, 3, "no such name");
    }

    #[test]
    fn a_refused_connection_is_reset() {
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let mut nat = Nat::new();
        let t = tcp_bytes(
            (GUEST, 1026),
            (GATEWAY, port),
            7,
            0,
            TCP_SYN,
            8192,
            &[],
            None,
        );
        nat.send(&guest_ip(GATEWAY, PROTO_TCP, &t));
        let f = wait(&mut nat, |f| tcp_of(f).is_some());
        assert_eq!(tcp_of(&f).unwrap()[13] & TCP_RST, TCP_RST);
        assert!(nat.tcp.is_empty());
    }
}
