//! The Mac's serial ports (the SCC's modem and printer ports) carried to
//! the host: a TCP connection, made or accepted, or a host serial device,
//! named pipe or pseudo-terminal opened by its path. Each link runs on its
//! own threads; the emulator's loop trades bytes with it each frame
//! ([`HostPort::pump`]): what the Mac sends goes out, what comes in waits
//! on the SCC's line and arrives at the port's baud rate
//! (`Scc::queue_rx_bytes`), and the port's DCD and CTS inputs say whether
//! the other end is there.
//!
//! A link is written as text in the profile (`[network] modem_link`,
//! `printer_link`):
//!
//! - `listen:PORT` or `listen:ADDRESS:PORT`: wait for a TCP connection (on
//!   127.0.0.1 when no address is given), one at a time;
//! - `tcp:HOST:PORT`: connect to a TCP server, and again after it goes;
//! - `file:PATH`: open PATH for reading and writing: a serial device
//!   (`COM3`, `\\.\COM10`, `/dev/ttyUSB0`), a named pipe another program
//!   serves (`\\.\pipe\NAME`), or a pseudo-terminal or FIFO (on Unix, the
//!   end `socat -d -d pty,raw,echo=0 pty,raw,echo=0` prints).
//!
//! Anubus does not create a named pipe or a pseudo-terminal itself (that
//! needs platform calls outside safe Rust); it opens one another program
//! made.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

use mac_devices::scc::Scc;

/// Where a port's bytes go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// Accept TCP connections on this address.
    Listen(String),
    /// Connect to this TCP address.
    Connect(String),
    /// Open this path.
    File(String),
}

impl Link {
    /// A link as the profile writes it; `Ok(None)` for "" (off).
    pub fn parse(text: &str) -> Result<Option<Link>, String> {
        let t = text.trim();
        if t.is_empty() {
            return Ok(None);
        }
        let (kind, rest) = t
            .split_once(':')
            .ok_or_else(|| format!("{t:?}: write listen:PORT, tcp:HOST:PORT or file:PATH"))?;
        let rest = rest.trim();
        if rest.is_empty() {
            return Err(format!("{t:?}: nothing after {kind}:"));
        }
        let port_ok = |a: &str| {
            a.rsplit_once(':')
                .map_or(a, |(_, p)| p)
                .parse::<u16>()
                .is_ok()
        };
        match kind.to_ascii_lowercase().as_str() {
            "listen" => {
                let addr = if rest.parse::<u16>().is_ok() {
                    format!("127.0.0.1:{rest}")
                } else {
                    rest.to_string()
                };
                if !port_ok(&addr) || !addr.contains(':') {
                    return Err(format!("{t:?}: not a port or ADDRESS:PORT"));
                }
                Ok(Some(Link::Listen(addr)))
            }
            "tcp" => {
                if !rest.contains(':') || !port_ok(rest) {
                    return Err(format!("{t:?}: write tcp:HOST:PORT"));
                }
                Ok(Some(Link::Connect(rest.to_string())))
            }
            "file" => Ok(Some(Link::File(rest.to_string()))),
            _ => Err(format!(
                "{t:?}: unknown link {kind:?} (listen:, tcp: or file:)"
            )),
        }
    }

    /// For the status line and the console.
    pub fn describe(&self) -> String {
        match self {
            Link::Listen(a) => format!("waiting for a TCP connection on {a}"),
            Link::Connect(a) => format!("TCP to {a}"),
            Link::File(p) => p.clone(),
        }
    }
}

/// What a link's threads tell the emulator.
#[derive(Debug, PartialEq, Eq)]
enum Event {
    Data(Vec<u8>),
    /// The other end is there (true) or went (false).
    Connected(bool),
    /// Something went wrong (shown once on the console).
    Error(String),
}

/// One serial port's link to the host while it runs.
pub struct HostPort {
    pub link: Link,
    out: Sender<Vec<u8>>,
    events: Receiver<Event>,
    stop: Arc<AtomicBool>,
    pub connected: bool,
    /// Bytes each way so far.
    pub sent: u64,
    pub received: u64,
    /// The last error, for the console.
    pub error: Option<String>,
}

impl Drop for HostPort {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// How long a thread waits before it looks at the stop flag again, and
/// before a link that failed is tried again.
const POLL: Duration = Duration::from_millis(100);
const RETRY: Duration = Duration::from_secs(1);

impl HostPort {
    /// Start the link `text` describes; `Ok(None)` for "" (off).
    pub fn start(text: &str) -> Result<Option<HostPort>, String> {
        let Some(link) = Link::parse(text)? else {
            return Ok(None);
        };
        let (out, out_rx) = channel::<Vec<u8>>();
        let (ev_tx, events) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let run = link.clone();
        std::thread::Builder::new()
            .name("serial link".into())
            .spawn(move || serve(&run, &out_rx, &ev_tx, &flag))
            .map_err(|e| e.to_string())?;
        Ok(Some(HostPort {
            link,
            out,
            events,
            stop,
            connected: false,
            sent: 0,
            received: 0,
            error: None,
        }))
    }

    /// Trade bytes between SCC channel `ch` (0 the printer port, 1 the
    /// modem port) and the link: what came in waits on the port's line,
    /// what the Mac sent goes out, and DCD and CTS follow the connection.
    /// A port in SDLC mode (LocalTalk) is left alone. Returns new errors.
    pub fn pump(&mut self, scc: &mut Scc, ch: usize) -> Vec<String> {
        let mut errors = Vec::new();
        while let Ok(ev) = self.events.try_recv() {
            match ev {
                Event::Data(d) => {
                    self.received += d.len() as u64;
                    if !scc.is_sdlc(ch) {
                        scc.queue_rx_bytes(ch, &d);
                    }
                }
                Event::Connected(on) => self.connected = on,
                Event::Error(e) => {
                    if self.error.as_ref() != Some(&e) {
                        errors.push(e.clone());
                    }
                    self.error = Some(e);
                }
            }
        }
        if scc.is_sdlc(ch) {
            return errors;
        }
        scc.set_dcd(ch, self.connected);
        scc.set_cts(ch, self.connected);
        let bytes = scc.take_tx_bytes(ch);
        if self.connected && !bytes.is_empty() {
            self.sent += bytes.len() as u64;
            let _ = self.out.send(bytes);
        }
        errors
    }
}

/// The link's thread: make or take connections one after another until
/// stopped, trading bytes while each lasts.
fn serve(link: &Link, out: &Receiver<Vec<u8>>, ev: &Sender<Event>, stop: &AtomicBool) {
    let report = |e: String| {
        let _ = ev.send(Event::Error(e));
    };
    match link {
        Link::Listen(addr) => {
            let listener = match TcpListener::bind(addr) {
                Ok(l) => l,
                Err(e) => return report(format!("serial link: listen on {addr}: {e}")),
            };
            if let Err(e) = listener.set_nonblocking(true) {
                return report(format!("serial link: {e}"));
            }
            while !stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((s, _)) => {
                        let _ = s.set_nonblocking(false);
                        tcp_session(s, out, ev, stop);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        drain(out);
                        std::thread::sleep(POLL);
                    }
                    Err(e) => {
                        report(format!("serial link: accept on {addr}: {e}"));
                        std::thread::sleep(RETRY);
                    }
                }
            }
        }
        Link::Connect(addr) => {
            while !stop.load(Ordering::Relaxed) {
                let target = addr.to_socket_addrs().ok().and_then(|mut a| a.next());
                match target.map(|a| TcpStream::connect_timeout(&a, RETRY)) {
                    Some(Ok(s)) => tcp_session(s, out, ev, stop),
                    Some(Err(e)) => report(format!("serial link: connect to {addr}: {e}")),
                    None => report(format!("serial link: {addr}: no such host")),
                }
                wait(out, stop, RETRY);
            }
        }
        Link::File(path) => {
            while !stop.load(Ordering::Relaxed) {
                let opened = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(path)
                    .and_then(|f| f.try_clone().map(|r| (r, f)));
                match opened {
                    Ok((r, w)) => {
                        session(r, w, out, ev, stop, None);
                    }
                    Err(e) => report(format!("serial link: open {path}: {e}")),
                }
                wait(out, stop, RETRY);
            }
        }
    }
}

/// Bytes sent while nothing is connected are lost, as on a real port.
fn drain(out: &Receiver<Vec<u8>>) {
    while out.try_recv().is_ok() {}
}

/// Wait `d` (dropping what the Mac sends meanwhile), or less when stopped.
fn wait(out: &Receiver<Vec<u8>>, stop: &AtomicBool, d: Duration) {
    let mut left = d;
    while !stop.load(Ordering::Relaxed) && !left.is_zero() {
        drain(out);
        std::thread::sleep(POLL.min(left));
        left = left.saturating_sub(POLL);
    }
}

fn tcp_session(s: TcpStream, out: &Receiver<Vec<u8>>, ev: &Sender<Event>, stop: &AtomicBool) {
    let _ = s.set_nodelay(true);
    let Ok(r) = s.try_clone() else {
        return;
    };
    let Ok(closer) = s.try_clone() else {
        return;
    };
    session(r, s, out, ev, stop, Some(closer));
}

/// Trade bytes over one connection until either side ends it or the link
/// stops. `closer` (a TCP stream) is shut down at the end so the reading
/// thread ends too.
fn session(
    mut r: impl Read + Send + 'static,
    mut w: impl Write,
    out: &Receiver<Vec<u8>>,
    ev: &Sender<Event>,
    stop: &AtomicBool,
    closer: Option<TcpStream>,
) {
    drain(out);
    let _ = ev.send(Event::Connected(true));
    let (done_tx, done) = channel::<()>();
    let reader_ev = ev.clone();
    let reader = std::thread::Builder::new()
        .name("serial link reader".into())
        .spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                match r.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if reader_ev.send(Event::Data(buf[..n].to_vec())).is_err() {
                            break;
                        }
                    }
                }
            }
            let _ = done_tx.send(());
        });
    if reader.is_ok() {
        while !stop.load(Ordering::Relaxed) && done.try_recv().is_err() {
            match out.recv_timeout(POLL) {
                Ok(bytes) => {
                    if w.write_all(&bytes).and_then(|()| w.flush()).is_err() {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }
    if let Some(s) = closer {
        let _ = s.shutdown(std::net::Shutdown::Both);
    }
    let _ = ev.send(Event::Connected(false));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn links_are_read_from_their_text() {
        assert_eq!(Link::parse("  ").unwrap(), None);
        assert_eq!(
            Link::parse("listen:5555").unwrap(),
            Some(Link::Listen("127.0.0.1:5555".into()))
        );
        assert_eq!(
            Link::parse("listen:0.0.0.0:23").unwrap(),
            Some(Link::Listen("0.0.0.0:23".into()))
        );
        assert_eq!(
            Link::parse("TCP:bbs.example:23").unwrap(),
            Some(Link::Connect("bbs.example:23".into()))
        );
        assert_eq!(
            Link::parse(r"file:\\.\pipe\mac").unwrap(),
            Some(Link::File(r"\\.\pipe\mac".into()))
        );
        for bad in [
            "5555",
            "listen:",
            "listen:x",
            "tcp:host",
            "tcp:host:port",
            "udp:1:2",
        ] {
            assert!(Link::parse(bad).is_err(), "{bad}");
        }
    }

    /// Pump until `done` holds (at most 30 seconds: five ran out once in a
    /// full parallel run), letting the SCC's time pass.
    fn pump_until(p: &mut HostPort, scc: &mut Scc, mut done: impl FnMut(&mut Scc) -> bool) {
        let start = Instant::now();
        while !done(scc) {
            assert!(start.elapsed() < Duration::from_secs(30), "timed out");
            p.pump(scc, 1);
            scc.advance(100_000);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// An SCC with channel A (the modem port) sending and receiving.
    fn scc() -> Scc {
        let mut s = Scc::new();
        for (reg, val) in [(4, 0x44), (3, 0xC1), (5, 0x68)] {
            s.write_ctrl(1, reg);
            s.write_ctrl(1, val);
        }
        s
    }

    fn read_all(s: &mut Scc, got: &mut Vec<u8>) {
        while s.read_ctrl(1) & 1 != 0 {
            got.push(s.read_data(1));
        }
    }

    #[test]
    fn a_listening_port_trades_bytes_with_a_tcp_client_and_shows_carrier() {
        // A free port.
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .expect("a port");
        let mut p = HostPort::start(&format!("listen:{port}"))
            .expect("started")
            .expect("a link");
        let mut s = scc();
        // No one there: no carrier, and what the Mac sends is dropped.
        p.pump(&mut s, 1);
        assert!(!p.connected);
        assert_eq!(s.read_ctrl(1) & 0x28, 0, "DCD and CTS low");
        let start = Instant::now();
        let mut client = loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(c) => break c,
                Err(_) if start.elapsed() < Duration::from_secs(5) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(e) => panic!("connect: {e}"),
            }
        };
        pump_until(&mut p, &mut s, |s| s.read_ctrl(1) & 0x28 == 0x28);
        // The client to the Mac, every byte through the three-byte FIFO.
        let text: Vec<u8> = (0..=255u8).cycle().take(2000).collect();
        client.write_all(&text).expect("send");
        let mut got = Vec::new();
        pump_until(&mut p, &mut s, |s| {
            read_all(s, &mut got);
            got.len() >= text.len()
        });
        assert_eq!(got, text);
        assert_eq!(p.received, 2000);
        // The Mac to the client.
        for &b in b"ATDT555\r" {
            s.write_data(1, b);
            s.advance(200_000);
        }
        p.pump(&mut s, 1);
        let mut back = [0u8; 8];
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        client.read_exact(&mut back).expect("received");
        assert_eq!(&back, b"ATDT555\r");
        // The client leaves: the carrier drops.
        drop(client);
        pump_until(&mut p, &mut s, |s| s.read_ctrl(1) & 0x08 == 0);
        assert!(!p.connected);
    }

    #[test]
    fn a_connecting_port_reaches_a_server_and_reports_one_it_cannot() {
        let server = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = server.local_addr().expect("addr");
        let mut p = HostPort::start(&format!("tcp:{addr}"))
            .expect("started")
            .expect("a link");
        let (mut conn, _) = server.accept().expect("accepted");
        let mut s = scc();
        pump_until(&mut p, &mut s, |s| s.read_ctrl(1) & 0x08 != 0);
        conn.write_all(b"CONNECT 2400\r\n").expect("send");
        let mut got = Vec::new();
        pump_until(&mut p, &mut s, |s| {
            read_all(s, &mut got);
            got.len() >= 14
        });
        assert_eq!(got, b"CONNECT 2400\r\n");
        // A server that is not there: an error, no carrier.
        drop(server);
        let gone = addr.port();
        drop(conn);
        let mut q = HostPort::start(&format!("tcp:127.0.0.1:{gone}"))
            .expect("started")
            .expect("a link");
        let mut t = scc();
        let start = Instant::now();
        let mut errors = Vec::new();
        while errors.is_empty() && start.elapsed() < Duration::from_secs(5) {
            errors = q.pump(&mut t, 1);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            errors.iter().any(|e| e.contains("connect to")),
            "{errors:?}"
        );
        assert!(!q.connected);
    }

    #[test]
    fn a_port_in_sdlc_mode_is_left_to_localtalk() {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .expect("a port");
        let mut p = HostPort::start(&format!("listen:{port}"))
            .expect("started")
            .expect("a link");
        let mut s = Scc::new();
        // Channel B in SDLC mode, as AppleTalk sets it.
        s.write_ctrl(0, 4);
        s.write_ctrl(0, 0x20);
        // The link's thread binds the port: on a loaded host it may not
        // have yet, and the first attempts are refused.
        let start = Instant::now();
        let _client = loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(c) => break c,
                Err(_) if start.elapsed() < Duration::from_secs(5) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                Err(e) => panic!("connect: {e}"),
            }
        };
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(300) {
            p.pump(&mut s, 0);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(s.read_ctrl(0) & 0x28, 0, "DCD and CTS left alone");
    }
}
