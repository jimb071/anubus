//! A virtual LocalTalk LaserWriter: LLAP node acquisition, NBP name lookup,
//! ATP transactions and the PAP server side, collecting the PostScript the
//! Mac's LaserWriter driver spools.
//!
//! Frames are LLAP frames as the SCC model exchanges them (destination node,
//! source node, LLAP type, data; no CRC). Feed what the Mac transmits to
//! [`LaserWriter::receive`], call [`LaserWriter::tick`] once per emulated
//! frame and deliver what it returns to the Mac. Finished jobs come out of
//! [`LaserWriter::take_jobs`].
//!
//! Protocol subset (from Inside AppleTalk, not checked against a real
//! printer): DDP short and long headers; NBP LkUp/BrRq answered for
//! `Virtual LaserWriter:LaserWriter@*`; ATP TReq/TResp/TRel with an
//! at-least-once reply cache; PAP OpenConn, SendData (we are the reader),
//! Data with EOF, Tickle, CloseConn and SendStatus. PostScript is not
//! executed: every `%%?End...Query: default` is answered with its default
//! value, which lets the driver finish its handshake.

use std::collections::{HashMap, VecDeque};

pub const LLAP_ENQ: u8 = 0x81;
pub const LLAP_ACK: u8 = 0x82;
pub const LLAP_RTS: u8 = 0x84;
pub const LLAP_CTS: u8 = 0x85;
const BROADCAST: u8 = 0xFF;

/// Name registered with NBP.
pub const NAME: &str = "Virtual LaserWriter";
const TYPE: &str = "LaserWriter";
/// PAP server listening socket and the socket connections use.
const SLS: u8 = 129;
const CONN_SOCK: u8 = 130;
const NBP_SOCK: u8 = 2;
const STATUS: &str = "status: idle";
/// ENQs sent while acquiring a node.
const ENQS: u8 = 8;
/// Frames of silence before a connection is dropped (two minutes).
const CONN_TIMEOUT: u64 = 7200;
/// Frames between our retries of an unanswered request.
const RETRY: u64 = 150;
const TICKLE: u64 = 3600;
const PAP_FLOW: u8 = 8;

#[derive(Debug)]
struct Ddp {
    long: bool,
    src_net: u16,
    dst_sock: u8,
    src_sock: u8,
    typ: u8,
    data: Vec<u8>,
}

fn parse_ddp(llap_type: u8, d: &[u8]) -> Option<Ddp> {
    match llap_type {
        1 if d.len() >= 5 => Some(Ddp {
            long: false,
            src_net: 0,
            dst_sock: d[2],
            src_sock: d[3],
            typ: d[4],
            data: d[5..].to_vec(),
        }),
        2 if d.len() >= 13 => Some(Ddp {
            long: true,
            src_net: u16::from_be_bytes([d[6], d[7]]),
            dst_sock: d[10],
            src_sock: d[11],
            typ: d[12],
            data: d[13..].to_vec(),
        }),
        _ => None,
    }
}

fn build_ddp(
    long: bool,
    nets: (u16, u16),
    nodes: (u8, u8),
    socks: (u8, u8),
    typ: u8,
    data: &[u8],
) -> Vec<u8> {
    let mut b = Vec::new();
    if long {
        let len = (13 + data.len()) as u16;
        b.extend_from_slice(&len.to_be_bytes());
        b.extend_from_slice(&[0, 0]);
        b.extend_from_slice(&nets.0.to_be_bytes());
        b.extend_from_slice(&nets.1.to_be_bytes());
        b.extend_from_slice(&[nodes.0, nodes.1, socks.0, socks.1, typ]);
    } else {
        let len = (5 + data.len()) as u16;
        b.extend_from_slice(&len.to_be_bytes());
        b.extend_from_slice(&[socks.0, socks.1, typ]);
    }
    b.extend_from_slice(data);
    b
}

#[derive(Clone, Copy, Debug)]
struct Atp {
    func: u8,
    xo: bool,
    eom: bool,
    /// Bitmap of a request, sequence number of a response.
    bitmap: u8,
    tid: u16,
    user: [u8; 4],
}

fn parse_atp(d: &[u8]) -> Option<(Atp, &[u8])> {
    if d.len() < 8 {
        return None;
    }
    Some((
        Atp {
            func: d[0] >> 6,
            xo: d[0] & 0x20 != 0,
            eom: d[0] & 0x10 != 0,
            bitmap: d[1],
            tid: u16::from_be_bytes([d[2], d[3]]),
            user: [d[4], d[5], d[6], d[7]],
        },
        &d[8..],
    ))
}

fn build_atp(
    func: u8,
    xo: bool,
    eom: bool,
    bitmap: u8,
    tid: u16,
    user: [u8; 4],
    data: &[u8],
) -> Vec<u8> {
    let mut b = vec![func << 6 | u8::from(xo) << 5 | u8::from(eom) << 4, bitmap];
    b.extend_from_slice(&tid.to_be_bytes());
    b.extend_from_slice(&user);
    b.extend_from_slice(data);
    b
}

fn pascal(s: &str) -> Vec<u8> {
    let mut v = vec![s.len() as u8];
    v.extend_from_slice(s.as_bytes());
    v
}

/// Where a reply goes.
#[derive(Clone, Copy, Debug)]
struct Peer {
    node: u8,
    net: u16,
    long: bool,
}

#[derive(Debug)]
struct SendData {
    tid: u16,
    got: [Option<Vec<u8>>; 8],
    last: Option<u8>,
    eof: bool,
    sent: u64,
}

#[derive(Debug)]
struct Conn {
    id: u8,
    peer: Peer,
    /// The client's ATP responding socket.
    sock: u8,
    seq: u16,
    tid: u16,
    out: Option<SendData>,
    input: Vec<u8>,
    scanned: usize,
    reply: VecDeque<u8>,
    /// The client's pending SendData request: tid, bitmap, xo.
    want: Option<(u16, u8, bool)>,
    heard: u64,
    tickled: u64,
    /// The client sent its end-of-file; no more data is requested.
    finished: bool,
}

#[derive(Debug)]
enum State {
    Probing { sent: u8, wait: u8 },
    Ready,
}

#[derive(Debug)]
struct Waiting {
    dst: u8,
    frame: Vec<u8>,
    tries: u8,
    since: u64,
}

/// The printer.
#[derive(Debug)]
pub struct LaserWriter {
    node: u8,
    state: State,
    clock: u64,
    queue: VecDeque<(u8, Vec<u8>)>,
    waiting: Option<Waiting>,
    cache: HashMap<(u8, u16), Vec<Vec<u8>>>,
    conn: Option<Conn>,
    jobs: Vec<Vec<u8>>,
    /// Frames received addressed to us / sent.
    pub frames_in: u64,
    pub frames_out: u64,
    /// Bytes of PostScript received.
    pub bytes: u64,
    /// Jobs completed.
    pub job_count: u32,
    /// A connection is open.
    pub busy: bool,
}

impl LaserWriter {
    /// `seed` picks the first node tried (a server node, 128-254).
    pub fn new(seed: u8) -> LaserWriter {
        LaserWriter {
            node: 128 + seed % 127,
            state: State::Probing { sent: 0, wait: 0 },
            clock: 0,
            queue: VecDeque::new(),
            waiting: None,
            cache: HashMap::new(),
            conn: None,
            jobs: Vec::new(),
            frames_in: 0,
            frames_out: 0,
            bytes: 0,
            job_count: 0,
            busy: false,
        }
    }

    /// The node address (final once [`LaserWriter::ready`]).
    pub fn node(&self) -> u8 {
        self.node
    }

    pub fn ready(&self) -> bool {
        matches!(self.state, State::Ready)
    }

    /// Completed PostScript jobs since the last call.
    pub fn take_jobs(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.jobs)
    }

    /// Close an open connection, finishing its job (at quit).
    pub fn flush(&mut self) {
        if let Some(c) = self.conn.take() {
            self.end_job(c);
        }
    }

    fn end_job(&mut self, c: Conn) {
        self.busy = false;
        if !c.input.is_empty() {
            self.jobs.push(c.input);
            self.job_count += 1;
        }
    }

    fn send(&mut self, dst: u8, frame: Vec<u8>) {
        self.queue.push_back((dst, frame));
    }

    fn ctrl(&mut self, dst: u8, typ: u8) {
        let node = self.node;
        self.queue.push_back((BROADCAST, vec![dst, node, typ]));
    }

    /// `socks` is (our socket, their socket).
    fn ddp_to(&mut self, peer: Peer, socks: (u8, u8), typ: u8, data: &[u8]) {
        let node = self.node;
        let body = build_ddp(
            peer.long,
            (peer.net, 0),
            (peer.node, node),
            (socks.1, socks.0),
            typ,
            data,
        );
        let mut f = vec![peer.node, node, if peer.long { 2 } else { 1 }];
        f.extend_from_slice(&body);
        self.send(peer.node, f);
    }

    /// A frame the Mac (or another node) transmitted.
    pub fn receive(&mut self, frame: &[u8]) {
        if frame.len() < 3 {
            return;
        }
        let (dst, src, typ) = (frame[0], frame[1], frame[2]);
        match typ {
            LLAP_ENQ if dst == self.node => self.ctrl_reply_ack(),
            LLAP_ACK => {
                if dst == self.node && matches!(self.state, State::Probing { .. }) {
                    // Taken: try the next node.
                    self.node = if self.node >= 254 { 128 } else { self.node + 1 };
                    self.state = State::Probing { sent: 0, wait: 0 };
                }
            }
            LLAP_RTS if dst == self.node && self.ready() => self.ctrl(src, LLAP_CTS),
            LLAP_CTS if dst == self.node => {
                if let Some(w) = self.waiting.take_if(|w| w.dst == src) {
                    self.frames_out += 1;
                    self.queue.push_front((0, w.frame));
                }
            }
            1 | 2 if self.ready() && (dst == self.node || dst == BROADCAST) => {
                self.frames_in += 1;
                if let Some(d) = parse_ddp(typ, &frame[3..]) {
                    let peer = Peer {
                        node: src,
                        net: d.src_net,
                        long: d.long,
                    };
                    self.ddp(peer, &d);
                }
            }
            _ => {}
        }
    }

    fn ctrl_reply_ack(&mut self) {
        let n = self.node;
        self.queue.push_back((BROADCAST, vec![n, n, LLAP_ACK]));
    }

    fn ddp(&mut self, peer: Peer, d: &Ddp) {
        match (d.dst_sock, d.typ) {
            (NBP_SOCK, 2) => self.nbp(peer, d),
            (SLS | CONN_SOCK, 3) => self.atp(peer, d),
            _ => {}
        }
    }

    fn nbp(&mut self, peer: Peer, d: &Ddp) {
        let b = &d.data;
        if b.len() < 2 || !matches!(b[0] >> 4, 1 | 2) || b[0] & 15 == 0 {
            return;
        }
        let id = b[1];
        // First tuple: net(2) node sock enum, then three length-prefixed strings.
        let mut i = 7;
        let mut strs = Vec::new();
        for _ in 0..3 {
            let Some(&l) = b.get(i) else { return };
            let Some(s) = b.get(i + 1..i + 1 + usize::from(l)) else {
                return;
            };
            strs.push(String::from_utf8_lossy(s).to_lowercase());
            i += 1 + usize::from(l);
        }
        let hit = |want: &str, have: &str| want == "=" || want == have.to_lowercase();
        if !hit(&strs[0], NAME) || !hit(&strs[1], TYPE) || !(strs[2] == "*" || strs[2] == "=") {
            return;
        }
        let mut r = vec![0x30 | 1, id, 0, 0, self.node, SLS, 0];
        r.extend(pascal(NAME));
        r.extend(pascal(TYPE));
        r.extend(pascal("*"));
        self.ddp_to(peer, (NBP_SOCK, d.src_sock), 2, &r);
    }

    fn atp(&mut self, peer: Peer, d: &Ddp) {
        let Some((a, data)) = parse_atp(&d.data) else {
            return;
        };
        match a.func {
            1 => self.treq(peer, d, a, data),
            2 => self.tresp(a, data),
            3 => {
                self.cache.remove(&(peer.node, a.tid));
            }
            _ => {}
        }
    }

    /// Send an ATP response (its packets) and remember it for retransmission.
    fn respond(&mut self, peer: Peer, socks: (u8, u8), a: Atp, packets: Vec<Vec<u8>>) {
        if a.xo {
            if self.cache.len() > 32 {
                self.cache.clear();
            }
            self.cache.insert((peer.node, a.tid), packets.clone());
        }
        for p in packets {
            self.ddp_to(peer, socks, 3, &p);
        }
    }

    fn treq(&mut self, peer: Peer, d: &Ddp, a: Atp, data: &[u8]) {
        let socks = (d.dst_sock, d.src_sock);
        if let Some(p) = self.cache.get(&(peer.node, a.tid)).cloned() {
            for x in p {
                self.ddp_to(peer, socks, 3, &x);
            }
            return;
        }
        let [id, func, ..] = a.user;
        if let Some(c) = &mut self.conn {
            if c.peer.node == peer.node {
                c.heard = self.clock;
            }
        }
        match (d.dst_sock, func) {
            (SLS, 8) => {
                let mut r = vec![0; 4];
                r.extend(pascal(STATUS));
                let p = build_atp(2, a.xo, true, 0, a.tid, [0, 9, 0, 0], &r);
                self.respond(peer, socks, a, vec![p]);
            }
            (SLS, 1) if data.len() >= 2 => {
                let busy = self.conn.is_some();
                let mut r = vec![CONN_SOCK, PAP_FLOW];
                r.extend_from_slice(&if busy { [0xFF, 0xFF] } else { [0, 0] });
                r.extend(pascal(STATUS));
                let p = build_atp(2, a.xo, true, 0, a.tid, [id, 2, 0, 0], &r);
                if !busy {
                    self.busy = true;
                    self.conn = Some(Conn {
                        id,
                        peer,
                        sock: data[0],
                        seq: 0,
                        tid: 0x100,
                        out: None,
                        input: Vec::new(),
                        scanned: 0,
                        reply: VecDeque::new(),
                        want: None,
                        heard: self.clock,
                        tickled: self.clock,
                        finished: false,
                    });
                }
                self.respond(peer, socks, a, vec![p]);
            }
            (CONN_SOCK, 3) if self.conn.as_ref().is_some_and(|c| c.id == id) => {
                if let Some(c) = &mut self.conn {
                    c.want = Some((a.tid, a.bitmap, a.xo));
                }
            }
            (CONN_SOCK, 6) if self.conn.as_ref().is_some_and(|c| c.id == id) => {
                let p = build_atp(2, a.xo, true, 0, a.tid, [id, 7, 0, 0], &[]);
                self.respond(peer, socks, a, vec![p]);
                if let Some(c) = self.conn.take() {
                    self.end_job(c);
                }
            }
            // Tickle and anything else: nothing to answer.
            _ => {}
        }
    }

    /// A response to one of our SendData requests.
    fn tresp(&mut self, a: Atp, data: &[u8]) {
        let clock = self.clock;
        let Some(c) = &mut self.conn else { return };
        c.heard = clock;
        let Some(o) = &mut c.out else { return };
        if o.tid != a.tid || a.bitmap > 7 || a.user[0] != c.id {
            return;
        }
        if a.user[2] != 0 {
            o.eof = true;
        }
        if a.eom {
            o.last = Some(a.bitmap);
        }
        o.got[usize::from(a.bitmap)] = Some(data.to_vec());
        let Some(last) = o.last else { return };
        if o.got[..=usize::from(last)].iter().any(Option::is_none) {
            return;
        }
        let o = c.out.take().expect("checked");
        for p in o.got.iter().flatten() {
            c.input.extend_from_slice(p);
        }
        self.bytes += o.got.iter().flatten().map(|p| p.len() as u64).sum::<u64>();
        let (peer, sock, tid) = (c.peer, c.sock, o.tid);
        let new = answer_queries(&c.input, &mut c.scanned);
        c.reply.extend(new);
        // Release the transaction, then ask for more unless that was the end.
        let trel = build_atp(3, false, false, 0, tid, [0; 4], &[]);
        self.ddp_to(peer, (CONN_SOCK, sock), 3, &trel);
        if o.eof {
            if let Some(c) = &mut self.conn {
                c.finished = true;
                c.reply.extend(b"%%[ status: idle ]%%\r\n");
            }
            // The client closes the connection next; the job is complete now.
            if let Some(c) = &mut self.conn {
                let input = std::mem::take(&mut c.input);
                c.scanned = 0;
                if !input.is_empty() {
                    self.jobs.push(input);
                    self.job_count += 1;
                }
            }
        }
    }

    /// Advance one emulated frame; returns LLAP frames for the Mac, in order.
    pub fn tick(&mut self) -> Vec<Vec<u8>> {
        self.clock += 1;
        let mut out = Vec::new();
        match &mut self.state {
            State::Probing { sent, wait } => {
                *wait += 1;
                if *wait >= 2 {
                    *wait = 0;
                    if *sent < ENQS {
                        *sent += 1;
                        out.push(vec![self.node, self.node, LLAP_ENQ]);
                    } else {
                        self.state = State::Ready;
                    }
                }
                return out;
            }
            State::Ready => {}
        }
        self.conn_work();
        // The pending RTS: resend, or give up.
        if let Some(w) = &mut self.waiting {
            if self.clock - w.since >= 6 {
                if w.tries >= 5 {
                    self.waiting = None;
                } else {
                    w.tries += 1;
                    w.since = self.clock;
                    out.push(vec![w.dst, self.node, LLAP_RTS]);
                }
            }
            return out;
        }
        if let Some((dst, frame)) = self.queue.pop_front() {
            if dst == BROADCAST || dst == 0 {
                self.frames_out += 1;
                out.push(frame);
            } else if frame.get(2).is_some_and(|&t| t == 1 || t == 2) {
                out.push(vec![dst, self.node, LLAP_RTS]);
                self.waiting = Some(Waiting {
                    dst,
                    frame,
                    tries: 0,
                    since: self.clock,
                });
            } else {
                out.push(frame);
            }
        }
        out
    }

    /// Connection housekeeping: requests for data, answers, tickles, timeout.
    fn conn_work(&mut self) {
        let clock = self.clock;
        let Some(c) = &mut self.conn else { return };
        if clock - c.heard > CONN_TIMEOUT {
            if let Some(c) = self.conn.take() {
                self.end_job(c);
            }
            return;
        }
        let mut sends: Vec<(Peer, (u8, u8), Vec<u8>)> = Vec::new();
        // Ask the client for its next chunk of data.
        let due = !c.finished && c.out.as_ref().is_none_or(|o| clock - o.sent >= RETRY);
        if due {
            let tid = match &c.out {
                Some(o) => o.tid,
                None => {
                    c.tid = c.tid.wrapping_add(1);
                    c.seq = c.seq.wrapping_add(1);
                    c.tid
                }
            };
            let seq = c.seq.to_be_bytes();
            let p = build_atp(1, true, false, 0xFF, tid, [c.id, 3, seq[0], seq[1]], &[]);
            if c.out.is_none() {
                c.out = Some(SendData {
                    tid,
                    got: Default::default(),
                    last: None,
                    eof: false,
                    sent: clock,
                });
            } else if let Some(o) = &mut c.out {
                o.sent = clock;
            }
            sends.push((c.peer, (CONN_SOCK, c.sock), p));
        }
        // Answer the client's pending SendData with queued output.
        if !c.reply.is_empty() {
            if let Some((tid, bitmap, xo)) = c.want.take() {
                let n = (bitmap.count_ones() as usize).clamp(1, 8);
                let mut packets = Vec::new();
                for i in 0..n {
                    let take = c.reply.len().min(512);
                    let chunk: Vec<u8> = c.reply.drain(..take).collect();
                    let last = i + 1 == n || c.reply.is_empty();
                    packets.push(build_atp(
                        2,
                        xo,
                        last,
                        i as u8,
                        tid,
                        [c.id, 4, 0, 0],
                        &chunk,
                    ));
                    if last {
                        break;
                    }
                }
                for p in &packets {
                    sends.push((c.peer, (CONN_SOCK, c.sock), p.clone()));
                }
                if xo {
                    let key = (c.peer.node, tid);
                    self.cache.insert(key, packets);
                }
            }
        }
        if clock - c.tickled >= TICKLE {
            c.tickled = clock;
            let p = build_atp(1, false, false, 0, 0, [c.id, 5, 0, 0], &[]);
            sends.push((c.peer, (CONN_SOCK, c.sock), p));
        }
        for (peer, socks, p) in sends {
            self.ddp_to(peer, socks, 3, &p);
        }
    }
}

/// Answers for the queries in `input[*scanned..]`; advances `scanned` to the
/// end of the last complete line.
fn answer_queries(input: &[u8], scanned: &mut usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = *scanned;
    while i < input.len() {
        let Some(end) = input[i..].iter().position(|&b| b == b'\r' || b == b'\n') else {
            break;
        };
        let line = &input[i..i + end];
        if line.starts_with(b"%%?End") {
            if let Some(p) = line.iter().position(|&b| b == b':') {
                let v = String::from_utf8_lossy(&line[p + 1..]);
                out.extend_from_slice(v.trim().as_bytes());
                out.extend_from_slice(b"\r\n");
            }
        }
        i += end + 1;
    }
    *scanned = i;
    out
}

/// A short human summary of a PostScript job.
pub fn summary(ps: &[u8]) -> String {
    let text = String::from_utf8_lossy(ps);
    let find = |key: &str| {
        text.split(['\r', '\n'])
            .find_map(|l| l.strip_prefix(key))
            .map(|v| v.trim().to_string())
    };
    let pages = text.matches("showpage").count();
    format!(
        "bytes: {}\r\ntitle: {}\r\ncreator: {}\r\ndeclared pages: {}\r\nshowpage count: {pages}\r\nqueries answered: {}\r\n",
        ps.len(),
        find("%%Title:").unwrap_or_default(),
        find("%%Creator:").unwrap_or_default(),
        find("%%Pages:").unwrap_or_default(),
        text.split(['\r', '\n']).filter(|l| l.starts_with("%%?End")).count()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u8 = 5;

    /// A scripted client talking to the printer over LLAP.
    struct Rig {
        lw: LaserWriter,
        heard: Vec<Vec<u8>>,
    }

    impl Rig {
        fn new() -> Rig {
            let mut r = Rig {
                lw: LaserWriter::new(0),
                heard: Vec::new(),
            };
            for _ in 0..40 {
                r.run(1);
            }
            assert!(r.lw.ready());
            r.heard.clear();
            r
        }

        /// Run frames, answering RTS with nothing (the client "hears" CTS
        /// by us sending data after its own CTS below).
        fn run(&mut self, n: u32) {
            for _ in 0..n {
                for f in self.lw.tick() {
                    if f[2] == LLAP_RTS {
                        // The client answers CTS.
                        self.lw.receive(&[self.lw.node(), f[0], LLAP_CTS]);
                    } else {
                        self.heard.push(f);
                    }
                }
            }
        }

        fn ddp(&mut self, sock: (u8, u8), typ: u8, data: &[u8]) {
            let body = build_ddp(false, (0, 0), (0, 0), sock, typ, data);
            let mut f = vec![self.lw.node(), ME, 1];
            f.extend_from_slice(&body);
            self.lw.receive(&f);
        }

        fn atp_frames(&self) -> Vec<(Ddp, Atp, Vec<u8>)> {
            self.heard
                .iter()
                .filter(|f| f[2] == 1)
                .filter_map(|f| parse_ddp(1, &f[3..]))
                .filter(|d| d.typ == 3)
                .filter_map(|d| {
                    let (a, p) = parse_atp(&d.data)?;
                    Some((Ddp { data: vec![], ..d }, a, p.to_vec()))
                })
                .collect()
        }
    }

    #[test]
    fn it_probes_for_a_node_and_moves_when_someone_answers() {
        let mut lw = LaserWriter::new(0);
        let first = lw.node();
        let f = lw.tick();
        assert!(f.is_empty());
        let f = lw.tick();
        assert_eq!(f, vec![vec![first, first, LLAP_ENQ]]);
        // Someone owns that node.
        lw.receive(&[first, first, LLAP_ACK]);
        assert_ne!(lw.node(), first);
        for _ in 0..40 {
            lw.tick();
        }
        assert!(lw.ready());
        // Probed by a Mac for our node: we defend it.
        let n = lw.node();
        lw.receive(&[n, n, LLAP_ENQ]);
        let mut out = Vec::new();
        for _ in 0..3 {
            out.extend(lw.tick());
        }
        assert!(out.contains(&vec![n, n, LLAP_ACK]));
    }

    #[test]
    fn nbp_lookup_finds_the_laserwriter_only() {
        let mut r = Rig::new();
        let lookup = |obj: &str, typ: &str, zone: &str| {
            let mut b = vec![0x21, 7, 0, 0, 0, 0xFE, 0];
            b.extend(pascal(obj));
            b.extend(pascal(typ));
            b.extend(pascal(zone));
            b
        };
        r.ddp((NBP_SOCK, 0xFE), 2, &lookup("=", "LaserWriter", "*"));
        r.run(20);
        assert_eq!(r.heard.len(), 1, "{:?}", r.heard);
        let d = parse_ddp(1, &r.heard[0][3..]).unwrap();
        assert_eq!((d.dst_sock, d.src_sock, d.typ), (0xFE, NBP_SOCK, 2));
        assert_eq!(d.data[0], 0x31);
        assert_eq!(d.data[1], 7);
        assert_eq!(d.data[4], r.lw.node());
        assert_eq!(d.data[5], SLS);
        assert!(String::from_utf8_lossy(&d.data).contains(NAME));
        r.heard.clear();
        r.ddp((NBP_SOCK, 0xFE), 2, &lookup("=", "AFPServer", "*"));
        r.ddp((NBP_SOCK, 0xFE), 2, &lookup("Other", "LaserWriter", "*"));
        r.run(20);
        assert!(r.heard.is_empty());
        r.ddp(
            (NBP_SOCK, 0xFE),
            2,
            &lookup("virtual laserwriter", "=", "*"),
        );
        r.run(20);
        assert_eq!(r.heard.len(), 1, "names match without case");
    }

    #[test]
    fn status_requests_are_answered() {
        let mut r = Rig::new();
        let p = build_atp(1, false, false, 1, 0x1234, [0, 8, 0, 0], &[]);
        r.ddp((SLS, 0xFE), 3, &p);
        r.run(20);
        let f = r.atp_frames();
        assert_eq!(f.len(), 1);
        let (_, a, data) = &f[0];
        assert_eq!((a.func, a.tid, a.user[1]), (2, 0x1234, 9));
        assert_eq!(&data[4..], pascal(STATUS).as_slice());
    }

    /// Open a connection, serve its SendData requests with `chunks`
    /// (each a list of packets for one response; EOF on the last), return
    /// the heard frames.
    fn print(r: &mut Rig, chunks: &[Vec<&[u8]>]) {
        // OpenConn: the client's responding socket is 0xA0.
        let open = build_atp(1, true, false, 1, 0x0001, [9, 1, 0, 0], &[0xA0, 8, 0, 0]);
        r.ddp((SLS, 0xA0), 3, &open);
        r.run(20);
        let reply = r
            .atp_frames()
            .into_iter()
            .find(|(_, a, _)| a.func == 2 && a.user[1] == 2)
            .expect("OpenConnReply");
        assert_eq!(reply.1.user[0], 9);
        assert_eq!(reply.2[0], CONN_SOCK);
        assert_eq!(&reply.2[2..4], &[0, 0], "accepted");
        for (n, packets) in chunks.iter().enumerate() {
            // Wait for the next SendData request.
            let mut req = None;
            for _ in 0..400 {
                r.run(1);
                req = r
                    .atp_frames()
                    .into_iter()
                    .rev()
                    .find(|(d, a, _)| a.func == 1 && a.user[1] == 3 && d.dst_sock == 0xA0);
                if req.is_some() {
                    break;
                }
            }
            let (_, a, _) = req.expect("SendData request");
            assert_eq!(a.bitmap, 0xFF);
            r.heard.clear();
            let eof = n + 1 == chunks.len();
            for (i, p) in packets.iter().enumerate() {
                let last = i + 1 == packets.len();
                let t = build_atp(
                    2,
                    true,
                    last,
                    i as u8,
                    a.tid,
                    [9, 4, u8::from(eof && last), 0],
                    p,
                );
                r.ddp((CONN_SOCK, 0xA0), 3, &t);
            }
            r.run(20);
        }
    }

    #[test]
    fn a_job_is_collected_and_queries_get_their_default_answers() {
        let mut r = Rig::new();
        let q: &[u8] = b"%!PS-Adobe-2.0 Query\r%%?BeginQuery: *Resolution\r";
        let q2: &[u8] = b"%%?EndQuery: 300dpi\r%%Title: hello\r";
        print(&mut r, &[vec![q, q2], vec![b"showpage\r"]]);
        let jobs = r.lw.take_jobs();
        assert_eq!(jobs.len(), 1);
        let text = String::from_utf8_lossy(&jobs[0]).to_string();
        assert!(text.starts_with("%!PS-Adobe-2.0 Query") && text.ends_with("showpage\r"));
        assert_eq!(r.lw.bytes as usize, jobs[0].len());
        assert_eq!(r.lw.job_count, 1);
        assert!(summary(&jobs[0]).contains("title: hello"));
        assert!(summary(&jobs[0]).contains("showpage count: 1"));
        // The query answer is waiting for the client's SendData.
        let want = build_atp(1, true, false, 1, 0x0777, [9, 3, 0, 1], &[]);
        r.heard.clear();
        r.ddp((CONN_SOCK, 0xA0), 3, &want);
        r.run(20);
        let resp = r
            .atp_frames()
            .into_iter()
            .find(|(_, a, _)| a.func == 2 && a.tid == 0x0777)
            .expect("answer data");
        assert_eq!(resp.1.user[1], 4);
        assert!(String::from_utf8_lossy(&resp.2).starts_with("300dpi\r\n"));
        // Close.
        let close = build_atp(1, true, false, 1, 0x0778, [9, 6, 0, 0], &[]);
        r.ddp((CONN_SOCK, 0xA0), 3, &close);
        r.run(20);
        assert!(r.atp_frames().iter().any(|(_, a, _)| a.user[1] == 7));
        assert!(!r.lw.busy);
    }

    #[test]
    fn a_second_client_is_told_the_printer_is_busy() {
        let mut r = Rig::new();
        let open = build_atp(1, true, false, 1, 1, [9, 1, 0, 0], &[0xA0, 8, 0, 0]);
        r.ddp((SLS, 0xA0), 3, &open);
        let open2 = build_atp(1, true, false, 1, 2, [4, 1, 0, 0], &[0xA1, 8, 0, 0]);
        r.ddp((SLS, 0xA1), 3, &open2);
        r.run(40);
        let replies: Vec<_> = r
            .atp_frames()
            .into_iter()
            .filter(|(_, a, _)| a.user[1] == 2)
            .collect();
        assert_eq!(replies.len(), 2);
        assert_eq!(&replies[1].2[2..4], &[0xFF, 0xFF]);
    }

    #[test]
    fn a_repeated_request_gets_the_cached_answer() {
        let mut r = Rig::new();
        let open = build_atp(1, true, false, 1, 1, [9, 1, 0, 0], &[0xA0, 8, 0, 0]);
        r.ddp((SLS, 0xA0), 3, &open);
        r.run(20);
        r.ddp((SLS, 0xA0), 3, &open);
        r.run(20);
        let n = r
            .atp_frames()
            .iter()
            .filter(|(_, a, d)| a.user[1] == 2 && d[2..4] == [0, 0])
            .count();
        assert_eq!(n, 2, "second answer is the same acceptance, not a busy");
    }

    #[test]
    fn a_silent_client_is_dropped_and_its_job_kept() {
        let mut r = Rig::new();
        print(&mut r, &[vec![b"partial\r"]]);
        r.lw.take_jobs();
        let open = build_atp(1, true, false, 1, 5, [3, 1, 0, 0], &[0xA0, 8, 0, 0]);
        r.ddp((SLS, 0xA0), 3, &open);
        r.run(5);
        assert!(r.lw.busy);
        r.run(CONN_TIMEOUT as u32 + 10);
        assert!(!r.lw.busy);
    }

    #[test]
    fn long_header_requests_are_answered_in_kind() {
        let mut r = Rig::new();
        let p = build_atp(1, false, false, 1, 9, [0, 8, 0, 0], &[]);
        let body = build_ddp(true, (0, 0), (r.lw.node(), ME), (SLS, 0xFE), 3, &p);
        let mut f = vec![r.lw.node(), ME, 2];
        f.extend_from_slice(&body);
        r.lw.receive(&f);
        r.run(20);
        assert_eq!(r.heard.len(), 1);
        assert_eq!(r.heard[0][2], 2);
        assert!(parse_ddp(2, &r.heard[0][3..]).is_some());
    }
}
