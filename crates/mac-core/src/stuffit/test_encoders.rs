//! Test-only encoders for StuffIt's method 13 (LZSS and Huffman) and
//! method 15 (Arsenic), written from the decoders in the parent module so
//! that both decoders are exercised on a fresh clone, without real
//! archives. They aim at valid streams, not at good compression.

use super::*;

/// Bits written high bit first into bytes (Arsenic's order).
#[derive(Default)]
struct MsbOut {
    bits: Vec<u8>,
}

impl MsbOut {
    fn bytes(&self) -> Vec<u8> {
        let mut v = vec![0u8; self.bits.len().div_ceil(8)];
        for (i, &b) in self.bits.iter().enumerate() {
            v[i / 8] |= b << (7 - i % 8);
        }
        v
    }
}

/// Bits written low bit first into bytes (method 13's order).
#[derive(Default)]
struct LsbOut {
    bits: Vec<u8>,
}

impl LsbOut {
    fn bit(&mut self, b: u32) {
        self.bits.push((b & 1) as u8);
    }

    /// `n` bits of `v`, the lowest first (what `LsbBits::bits` reads).
    fn bits(&mut self, v: u32, n: u32) {
        for i in 0..n {
            self.bit(v >> i);
        }
    }

    /// A prefix code read a bit at a time, its high bit first.
    fn code(&mut self, code: u32, len: u32) {
        for i in (0..len).rev() {
            self.bit(code >> i);
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut v = vec![0u8; self.bits.len().div_ceil(8)];
        for (i, &b) in self.bits.iter().enumerate() {
            v[i / 8] |= b << (i % 8);
        }
        v
    }
}

// ---------------------------------------------------------------------------
// Arsenic.

/// The arithmetic encoder that `Arith` decodes: `low` is the window of
/// `ARITH_BITS` bits the decoder's `code` is measured from; a carry out of
/// it runs back into the bits already written.
struct Encoder {
    out: MsbOut,
    low: i64,
    range: i64,
}

impl Encoder {
    fn new() -> Encoder {
        Encoder {
            out: MsbOut::default(),
            low: 0,
            range: ONE,
        }
    }

    fn carry(&mut self) {
        for b in self.out.bits.iter_mut().rev() {
            if *b == 0 {
                *b = 1;
                return;
            }
            *b = 0;
        }
        panic!("carry out of the stream");
    }

    fn symbol(&mut self, m: &mut Model, value: u32) {
        let n = (value - m.first) as usize;
        let per = self.range / i64::from(m.total);
        assert!(per > 0);
        let cum: i64 = m.freq[..n].iter().map(|&f| i64::from(f)).sum();
        let size = i64::from(m.freq[n]);
        let low_incr = per * cum;
        self.low += low_incr;
        if cum + size == i64::from(m.total) {
            self.range -= low_incr;
        } else {
            self.range = size * per;
        }
        let window = 1i64 << ARITH_BITS;
        if self.low >= window {
            self.low -= window;
            self.carry();
        }
        while self.range <= HALF {
            self.range <<= 1;
            self.out
                .bits
                .push(((self.low >> (ARITH_BITS - 1)) & 1) as u8);
            self.low = (self.low << 1) & (window - 1);
        }
        m.bump(n);
    }

    fn bits(&mut self, m: &mut Model, v: u32, bits: u32) {
        for i in 0..bits {
            self.symbol(m, (v >> i) & 1);
        }
    }

    /// The window's bits, then zeros: the decoder's `code` ends at 0, inside
    /// the last interval.
    fn finish(mut self) -> Vec<u8> {
        for i in (0..ARITH_BITS).rev() {
            self.out.bits.push(((self.low >> i) & 1) as u8);
        }
        self.out.bits.extend([0; 32]);
        self.out.bytes()
    }
}

/// Runs of four: four equal bytes, then how many more follow (0-255).
fn runs_of_four(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        let mut run = 1;
        while i + run < data.len() && data[i + run] == b && run < 4 + 255 {
            run += 1;
        }
        if run >= 4 {
            out.extend([b; 4]);
            out.push((run - 4) as u8);
        } else {
            out.extend(std::iter::repeat_n(b, run));
        }
        i += run;
    }
    out
}

/// The Burrows-Wheeler transform by sorting the rotations: the last
/// column and the row of the block itself.
fn bwt(block: &[u8]) -> (Vec<u8>, usize) {
    let n = block.len();
    let mut rows: Vec<usize> = (0..n).collect();
    rows.sort_by(|&a, &b| {
        (0..n)
            .map(|k| block[(a + k) % n].cmp(&block[(b + k) % n]))
            .find(|o| o.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let last = rows.iter().map(|&r| block[(r + n - 1) % n]).collect();
    let index = rows.iter().position(|&r| r == 0).unwrap();
    (last, index)
}

/// An Arsenic stream of `data`: blocks of `1 << block_bits` bytes at most
/// after the runs of four, each block randomised when `randomise` says so.
pub(super) fn arsenic_encode(data: &[u8], block_bits: u32, randomise: &[bool]) -> Vec<u8> {
    let block_size = 1usize << block_bits;
    // Each block's runs of four stand alone (the decoder starts them over),
    // so the input is cut first and each piece kept within a block.
    let mut blocks = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let mut take = rest.len().min(block_size / 2);
        while runs_of_four(&rest[..take]).len() > block_size {
            take /= 2;
        }
        blocks.push(runs_of_four(&rest[..take]));
        rest = &rest[take..];
    }
    let mut e = Encoder::new();
    let mut initial = Model::new(0, 1, 1, 256);
    let mut selector = Model::new(0, 10, 8, 1024);
    let mut mtf_models = [
        Model::new(2, 3, 8, 1024),
        Model::new(4, 7, 4, 1024),
        Model::new(8, 15, 4, 1024),
        Model::new(16, 31, 4, 1024),
        Model::new(32, 63, 2, 1024),
        Model::new(64, 127, 2, 1024),
        Model::new(128, 255, 1, 1024),
    ];
    e.bits(&mut initial, u32::from(b'A'), 8);
    e.bits(&mut initial, u32::from(b's'), 8);
    e.bits(&mut initial, block_bits - 9, 4);
    e.symbol(&mut initial, u32::from(blocks.is_empty()));
    for (k, block) in blocks.iter().enumerate() {
        let randomised = randomise.get(k).copied().unwrap_or(false);
        let mut block = block.clone();
        if randomised {
            let (mut i, mut at) = (0usize, usize::from(ARSENIC_RANDOM[0]));
            while at < block.len() {
                block[at] ^= 1;
                i = (i + 1) & 255;
                at += usize::from(ARSENIC_RANDOM[i]);
            }
        }
        let (last, index) = bwt(&block);
        e.symbol(&mut initial, u32::from(randomised));
        e.bits(&mut initial, index as u32, block_bits);
        let mut mtf: Vec<u8> = (0..=255).collect();
        let mut zeros = 0usize;
        let flush = |e: &mut Encoder, selector: &mut Model, zeros: &mut usize| {
            // Bijective base 2: digits 1 (selector 0) and 2 (selector 1).
            let mut z = *zeros;
            while z > 0 {
                if z & 1 == 1 {
                    e.symbol(selector, 0);
                    z = (z - 1) / 2;
                } else {
                    e.symbol(selector, 1);
                    z = (z - 2) / 2;
                }
            }
            *zeros = 0;
        };
        for &b in &last {
            let s = mtf.iter().position(|&x| x == b).unwrap();
            mtf.remove(s);
            mtf.insert(0, b);
            if s == 0 {
                zeros += 1;
                continue;
            }
            flush(&mut e, &mut selector, &mut zeros);
            let width = usize::BITS - s.leading_zeros();
            e.symbol(&mut selector, width + 1);
            if s >= 2 {
                e.symbol(&mut mtf_models[width as usize - 2], s as u32);
            }
        }
        flush(&mut e, &mut selector, &mut zeros);
        e.symbol(&mut selector, 10);
        selector.reset();
        for m in &mut mtf_models {
            m.reset();
        }
        let end = k + 1 == blocks.len();
        e.symbol(&mut initial, u32::from(end));
        if end {
            e.bits(&mut initial, crc32(data), 32);
        }
    }
    e.finish()
}

// ---------------------------------------------------------------------------
// Method 13.

/// The canonical codes `Code::canonical` gives `lengths`: (code, length)
/// per symbol, length 0 for an unused one.
fn canonical_codes(lengths: &[i32]) -> Vec<(u32, u32)> {
    let mut codes = vec![(0, 0); lengths.len()];
    let mut code = 0u32;
    for len in 1..=32 {
        for (i, &l) in lengths.iter().enumerate() {
            if l == len {
                codes[i] = (code, len as u32);
                code = code.wrapping_add(1);
            }
        }
        code = code.wrapping_shl(1);
    }
    codes
}

/// The code sets of a method 13 stream: the fixed set 1-5, or (0) the
/// given lengths sent in the stream.
pub(super) enum M13Codes {
    Fixed(u8),
    Sent {
        first: Vec<i32>,
        second: Option<Vec<i32>>,
        offset: Vec<i32>,
    },
}

fn m13_send_lengths(out: &mut LsbOut, lengths: &[i32]) {
    let meta = |out: &mut LsbOut, v: usize| out.bits(M13_META_CODES[v], M13_META_LENGTHS[v]);
    for &l in lengths {
        // Each meta symbol sets the length, then one entry takes it: 0-30
        // give the lengths 1 to 31, 31 an unused symbol.
        if l <= 0 {
            meta(out, 31);
        } else {
            meta(out, (l - 1) as usize);
        }
    }
}

/// A method 13 stream of `data`: greedy matches of 3 bytes or more within
/// the offset code's reach.
pub(super) fn method13_encode(data: &[u8], codes: &M13Codes) -> Vec<u8> {
    let mut out = LsbOut::default();
    let lens = |t: &[u8]| t.iter().map(|&x| i32::from(x)).collect::<Vec<_>>();
    let (first, second, offset) = match codes {
        M13Codes::Fixed(set) => {
            out.bits(u32::from(*set) << 4, 8);
            let s = usize::from(set - 1);
            (lens(M13_FIRST[s]), lens(M13_SECOND[s]), lens(M13_OFFSET[s]))
        }
        M13Codes::Sent {
            first,
            second,
            offset,
        } => {
            let same = second.is_none();
            assert!((10..=17).contains(&offset.len()));
            out.bits((offset.len() as u32 - 10) | if same { 8 } else { 0 }, 8);
            m13_send_lengths(&mut out, first);
            if let Some(s) = second {
                m13_send_lengths(&mut out, s);
            }
            m13_send_lengths(&mut out, offset);
            (
                first.clone(),
                second.clone().unwrap_or_else(|| first.clone()),
                offset.clone(),
            )
        }
    };
    let (first, second, offset) = (
        canonical_codes(&first),
        canonical_codes(&second),
        canonical_codes(&offset),
    );
    let reach = 1usize << (offset.len() - 2);
    let put = |out: &mut LsbOut, table: &[(u32, u32)], sym: usize| {
        let (code, len) = table[sym];
        assert!(len > 0, "symbol {sym:#x} has no code");
        out.code(code, len);
    };
    let mut use_second = false;
    let mut i = 0;
    while i < data.len() {
        let mut best = (0usize, 0usize);
        for dist in 1..=reach.min(i) {
            let n = (0..data.len() - i)
                .take_while(|&k| data[i + k] == data[i + k - dist])
                .take(65 + 0x7FFF)
                .count();
            if n > best.0 {
                best = (n, dist);
            }
        }
        let table = if use_second { &second } else { &first };
        let (n, dist) = best;
        if n < 3 {
            put(&mut out, table, usize::from(data[i]));
            use_second = false;
            i += 1;
            continue;
        }
        match n {
            3..=64 => put(&mut out, table, 0x100 + n - 3),
            65..=1088 => {
                put(&mut out, table, 0x13E);
                out.bits((n - 65) as u32, 10);
            }
            _ => {
                put(&mut out, table, 0x13F);
                out.bits((n - 65) as u32, 15);
            }
        }
        let bl = (usize::BITS - (dist - 1).leading_zeros()) as usize;
        put(&mut out, &offset, bl);
        if bl >= 2 {
            out.bits((dist - 1 - (1 << (bl - 1))) as u32, bl as u32 - 1);
        }
        use_second = true;
        i += n;
    }
    out.bits(0, 32);
    out.bytes()
}

// ---------------------------------------------------------------------------

/// Text with repeats near and far, runs long and short, and every byte.
fn sample(n: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity(n);
    let mut x = 0x1234_5678u32;
    while v.len() < n {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
        match (x >> 16) % 7 {
            0 => v.extend_from_slice(b"The quick brown fox jumps over the lazy dog. "),
            1 => v.extend(std::iter::repeat_n((x >> 8) as u8, (x as usize >> 4) % 300)),
            2 => v.extend((0..=255u8).rev()),
            3 => {
                let back = v.len().min(((x >> 3) % 2000) as usize + 1);
                let start = v.len() - back;
                let piece: Vec<u8> = v[start..start + back.min(70)].to_vec();
                v.extend(piece);
            }
            _ => v.push((x >> 24) as u8),
        }
    }
    v.truncate(n);
    v
}

#[test]
fn arsenic_streams_made_here_decode() {
    for (data, bits, rand) in [
        (b"banana".to_vec(), 9, vec![false]),
        (vec![7u8; 5000], 9, vec![false; 8]),
        (sample(3000), 12, vec![false]),
        (sample(3000), 12, vec![true]),
        (sample(20_000), 10, vec![true, false, true, false]),
        (Vec::new(), 9, Vec::new()),
    ] {
        let stream = arsenic_encode(&data, bits, &rand);
        let back = arsenic(&stream, data.len()).expect("decodes");
        assert!(back == data, "{} bytes, block bits {bits}", data.len());
        assert_eq!(
            unpack("t", 15, &stream, data.len(), None).as_deref(),
            Ok(&data[..])
        );
    }
}

#[test]
fn a_damaged_arsenic_stream_is_refused() {
    let data = sample(4000);
    let mut stream = arsenic_encode(&data, 12, &[false]);
    let at = stream.len() / 2;
    stream[at] ^= 0x10;
    assert!(arsenic(&stream, data.len()).is_err());
    let stream = arsenic_encode(&data, 12, &[false]);
    let mut header = stream.clone();
    header[0] ^= 0x80;
    assert!(arsenic(&header, data.len()).is_err());
}

#[test]
fn method13_streams_made_here_decode_with_every_code_set() {
    let data = sample(12_000);
    for set in 1..=5 {
        let stream = method13_encode(&data, &M13Codes::Fixed(set));
        assert!(stream.len() < data.len(), "set {set} compresses");
        let back = method13(&stream, data.len()).expect("decodes");
        assert!(back == data, "set {set}");
    }
    // Code lengths sent in the stream: the fixed set 3's, once with a
    // second table of its own and once shared.
    let lens = |t: &[u8]| t.iter().map(|&x| i32::from(x)).collect::<Vec<_>>();
    for second in [Some(lens(M13_SECOND[2])), None] {
        let shared = second.is_none();
        let codes = M13Codes::Sent {
            first: lens(M13_FIRST[2]),
            second,
            offset: lens(M13_OFFSET[2]),
        };
        let stream = method13_encode(&data, &codes);
        let back = method13(&stream, data.len()).expect("decodes");
        assert!(back == data, "sent lengths, shared {shared}");
        assert_eq!(
            unpack("t", 13, &stream, data.len(), None).as_deref(),
            Ok(&data[..])
        );
    }
    // A short code: literals only, eight bits each, no matches possible.
    let flat = M13Codes::Sent {
        first: (0..321).map(|i| if i < 256 { 8 } else { 0 }).collect(),
        second: None,
        offset: vec![1; 10],
    };
    let text = b"abc".to_vec();
    let stream = method13_encode(&text, &flat);
    assert_eq!(method13(&stream, 3).unwrap(), text);
}
