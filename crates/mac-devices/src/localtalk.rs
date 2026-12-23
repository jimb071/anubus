//! LocalTalk over UDP: LLAP frames (destination node, source node, LLAP
//! type, data; no CRC) travel as datagrams between emulator instances on
//! the same host.
//!
//! Each instance binds the first free port of `base .. base + SPAN` on
//! 127.0.0.1 and sends every frame to all the other ports of the range, so
//! instances find each other without being told about each other: the range
//! is the cable. A datagram is `"LTLK"`, a version byte (1) and the frame.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};

/// Ports tried from the configured base (also the number of instances).
pub const SPAN: u16 = 8;
const MAGIC: &[u8; 4] = b"LTLK";
const VERSION: u8 = 1;
/// Largest LLAP frame: 3 header bytes + 600 data bytes, with some slack.
pub const MAX_FRAME: usize = 700;

#[derive(Debug)]
pub struct UdpBridge {
    sock: UdpSocket,
    base: u16,
    port: u16,
    /// Frames sent / received (counted once per frame, not per peer).
    pub sent: u64,
    pub received: u64,
    peers: u16,
    buf: Vec<u8>,
}

impl UdpBridge {
    /// Join the "cable" at `base`: bind the first free port of the range.
    pub fn open(base: u16) -> std::io::Result<UdpBridge> {
        let mut last = None;
        for port in base..base.saturating_add(SPAN) {
            match UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)) {
                Ok(sock) => {
                    sock.set_nonblocking(true)?;
                    return Ok(UdpBridge {
                        sock,
                        base,
                        port,
                        sent: 0,
                        received: 0,
                        peers: 0,
                        buf: vec![0; 2048],
                    });
                }
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| std::io::Error::other("no port range")))
    }

    /// The port this instance is bound to.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Instances heard from since the last call to [`UdpBridge::open`] (as a
    /// bit set over the range, counted).
    pub fn peers(&self) -> u32 {
        self.peers.count_ones()
    }

    /// Send a frame to every other instance.
    pub fn send(&mut self, frame: &[u8]) {
        if frame.len() < 3 || frame.len() > MAX_FRAME {
            return;
        }
        let mut dgram = Vec::with_capacity(frame.len() + 5);
        dgram.extend_from_slice(MAGIC);
        dgram.push(VERSION);
        dgram.extend_from_slice(frame);
        for port in self.base..self.base.saturating_add(SPAN) {
            if port != self.port {
                // Nobody listening on a port is normal; ignore the result.
                let _ = self
                    .sock
                    .send_to(&dgram, SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
            }
        }
        self.sent += 1;
    }

    /// Frames that arrived since the last call.
    pub fn poll(&mut self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            match self.sock.recv_from(&mut self.buf) {
                Ok((n, SocketAddr::V4(from))) => {
                    let d = &self.buf[..n];
                    let ok = from.ip().is_loopback()
                        && n >= 8
                        && &d[..4] == MAGIC
                        && d[4] == VERSION
                        && n - 5 <= MAX_FRAME;
                    if ok {
                        if (self.base..self.base.saturating_add(SPAN)).contains(&from.port()) {
                            self.peers |= 1 << (from.port() - self.base);
                        }
                        self.received += 1;
                        out.push(d[5..].to_vec());
                    }
                }
                Ok(_) => {}
                // Windows reports an earlier send to a closed port this way.
                Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
                Err(_) => break,
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A port range of its own per test process (two runs at once must not
    /// meet), kept below 49152: Windows reserves blocks of the dynamic
    /// range (`netsh interface ipv4 show excludedportrange protocol=udp`),
    /// and a binding there fails depending on the process ID.
    fn port(base: u16) -> u16 {
        base + (std::process::id() % 200) as u16 * 8
    }

    fn settle(b: &mut UdpBridge) -> Vec<Vec<u8>> {
        for _ in 0..50 {
            let f = b.poll();
            if !f.is_empty() {
                return f;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Vec::new()
    }

    #[test]
    fn two_instances_find_each_other_and_exchange_frames() {
        let mut a = UdpBridge::open(port(47_210)).expect("first");
        let mut b = UdpBridge::open(port(47_210)).expect("second takes the next port");
        assert_ne!(a.port(), b.port());
        a.send(&[0xFF, 0x05, 0x01]); // an ENQ-like broadcast
        assert_eq!(settle(&mut b), vec![vec![0xFF, 0x05, 0x01]]);
        assert!(a.poll().is_empty(), "a sender does not hear itself");
        b.send(&[0x05, 0x06, 0x84, 1, 2, 3]);
        assert_eq!(settle(&mut a), vec![vec![0x05, 0x06, 0x84, 1, 2, 3]]);
        assert_eq!((a.sent, a.received, a.peers()), (1, 1, 1));
        assert_eq!((b.sent, b.received, b.peers()), (1, 1, 1));
    }

    #[test]
    fn a_lone_instance_sends_into_the_void_without_trouble() {
        let mut a = UdpBridge::open(port(47_230)).expect("bind");
        a.send(&[1, 2, 3]);
        a.send(&[1, 2, 3]);
        assert!(a.poll().is_empty());
        assert_eq!(a.sent, 2);
    }

    #[test]
    fn junk_and_oversized_datagrams_are_ignored() {
        let mut a = UdpBridge::open(port(47_250)).expect("bind");
        let target = SocketAddrV4::new(Ipv4Addr::LOCALHOST, a.port());
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        s.send_to(b"not a frame", target).unwrap();
        s.send_to(b"LTLK\x02abc", target).unwrap(); // wrong version
        let mut big = b"LTLK\x01".to_vec();
        big.extend(vec![0u8; MAX_FRAME + 1]);
        s.send_to(&big, target).unwrap();
        s.send_to(b"LTLK\x01\x01\x02\x03", target).unwrap();
        assert_eq!(settle(&mut a), vec![vec![1, 2, 3]]);
        // Too-short frames are not sent at all.
        a.send(&[1, 2]);
        assert_eq!(a.sent, 0);
    }

    #[test]
    fn the_range_fills_up() {
        let held: Vec<UdpBridge> = (0..SPAN)
            .map(|_| UdpBridge::open(port(47_270)).expect("free port"))
            .collect();
        assert!(UdpBridge::open(port(47_270)).is_err());
        drop(held);
    }
}
