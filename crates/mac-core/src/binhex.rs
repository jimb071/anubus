//! BinHex 4.0 (`.hqx`): a Mac file (name, type, creator, Finder flags and
//! both forks) as 7-bit text. The text after the "(This file must be
//! converted with BinHex 4.0)" line, between two colons, is six bits a
//! character; the bytes have $90 run lengths; the stream is a header and
//! the two forks, each followed by its CRC-16/XMODEM.
//!
//! [`encode`] writes it: runs of three or more equal bytes as the byte, $90
//! and a count (a literal $90 as $90 0), the header line, then the text in
//! lines of 64 characters between colons.

use crate::hfs_tree::TreeFile;
use crate::macfile::MacFile;

const ALPHABET: &[u8; 64] = b"!\"#$%&'()*+,-012345689@ABCDEFGHIJKLMNPQRSTUVXYZ[`abcdefhijklmpqr";

/// Does `data` look like BinHex 4.0 text?
pub fn is_binhex(data: &[u8]) -> bool {
    find(data, b"(This file must be converted with BinHex").is_some()
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Decode a BinHex file for a host folder tree: the name made ASCII.
pub fn decode(text: &[u8]) -> Result<TreeFile, String> {
    let f = decode_file(text)?;
    Ok(TreeFile {
        name: crate::hostpack::mac_name(&f.name, 31),
        file_type: f.file_type(),
        creator: f.creator(),
        flags: f.flags() & !0x0100,
        created: 0,
        modified: 0,
        data: f.data,
        rsrc: f.rsrc,
    })
}

/// Encode a file as BinHex 4.0 text (lines end in `\n`). BinHex keeps the
/// name (at most 63 bytes), type, creator and Finder flags, not the icon
/// position or dates.
pub fn encode(f: &MacFile) -> Vec<u8> {
    let name = &f.name[..f.name.len().min(63)];
    let mut b = vec![name.len() as u8];
    b.extend_from_slice(name);
    b.push(0);
    b.extend_from_slice(&f.file_type());
    b.extend_from_slice(&f.creator());
    b.extend_from_slice(&f.flags().to_be_bytes());
    b.extend_from_slice(&(f.data.len() as u32).to_be_bytes());
    b.extend_from_slice(&(f.rsrc.len() as u32).to_be_bytes());
    let crc = crate::macbinary::crc16(&b);
    b.extend_from_slice(&crc.to_be_bytes());
    for fork in [&f.data, &f.rsrc] {
        b.extend_from_slice(fork);
        b.extend_from_slice(&crate::macbinary::crc16(fork).to_be_bytes());
    }
    // Run lengths.
    let mut packed = Vec::with_capacity(b.len() + b.len() / 64);
    let mut i = 0;
    while i < b.len() {
        let x = b[i];
        let mut run = 1;
        while i + run < b.len() && b[i + run] == x && run < 255 {
            run += 1;
        }
        let literal = |p: &mut Vec<u8>| {
            p.push(x);
            if x == 0x90 {
                p.push(0);
            }
        };
        literal(&mut packed);
        if run >= 3 {
            packed.extend_from_slice(&[0x90, run as u8]);
        } else {
            for _ in 1..run {
                literal(&mut packed);
            }
        }
        i += run;
    }
    // Six bits a character, 64 characters a line.
    let mut out = b"(This file must be converted with BinHex 4.0)\n\n:".to_vec();
    let mut col = 1;
    let mut put = |out: &mut Vec<u8>, c: u8| {
        if col == 64 {
            out.push(b'\n');
            col = 0;
        }
        out.push(c);
        col += 1;
    };
    for chunk in packed.chunks(3) {
        let v = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for k in 0..=chunk.len() {
            put(&mut out, ALPHABET[((v >> (18 - 6 * k)) & 63) as usize]);
        }
    }
    put(&mut out, b':');
    out.push(b'\n');
    out
}

/// Decode a BinHex file with its Mac Roman name, type, creator and flags.
pub fn decode_file(text: &[u8]) -> Result<MacFile, String> {
    let start = find(text, b"(This file must be converted with BinHex").ok_or("not BinHex 4.0")?;
    let colon = text[start..]
        .iter()
        .position(|&c| c == b':')
        .ok_or("the BinHex data is missing")?
        + start
        + 1;
    // Six bits a character, to the closing colon.
    let mut map = [0xFFu8; 256];
    for (i, &c) in ALPHABET.iter().enumerate() {
        map[usize::from(c)] = i as u8;
    }
    let mut packed = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut nbits) = (0u32, 0u32);
    let mut closed = false;
    for &c in &text[colon..] {
        if c == b':' {
            closed = true;
            break;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        let v = map[usize::from(c)];
        if v == 0xFF {
            return Err(format!(
                "a character BinHex doesn't use: {:?}",
                char::from(c)
            ));
        }
        acc = (acc << 6) | u32::from(v);
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            packed.push((acc >> nbits) as u8);
        }
    }
    if !closed {
        return Err("the BinHex text is cut short".into());
    }
    // Run lengths: $90 n repeats the previous byte to n in all; $90 0 is $90.
    let mut bytes = Vec::with_capacity(packed.len());
    let mut i = 0;
    let mut last = 0u8;
    while i < packed.len() {
        let b = packed[i];
        i += 1;
        if b != 0x90 {
            bytes.push(b);
            last = b;
            continue;
        }
        match packed.get(i).copied() {
            Some(0) => {
                bytes.push(0x90);
                last = 0x90;
            }
            Some(n) => bytes.extend(std::iter::repeat_n(last, usize::from(n) - 1)),
            None => break,
        }
        i += 1;
    }
    let short = || String::from("the BinHex data is cut short");
    let nlen = usize::from(*bytes.first().ok_or_else(short)?);
    let h = bytes.get(..1 + nlen + 1 + 20).ok_or_else(short)?;
    let at = 1 + nlen + 1;
    let be32 = |o: usize| u32::from_be_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]);
    let dlen = be32(at + 10) as usize;
    let rlen = be32(at + 14) as usize;
    let hcrc = u16::from_be_bytes([h[at + 18], h[at + 19]]);
    if crate::macbinary::crc16(&h[..at + 18]) != hcrc {
        return Err("the BinHex header's checksum is wrong".into());
    }
    let fork = |from: usize, len: usize, what: &str| -> Result<Vec<u8>, String> {
        let f = bytes.get(from..from + len + 2).ok_or_else(short)?;
        let crc = u16::from_be_bytes([f[len], f[len + 1]]);
        if crate::macbinary::crc16(&f[..len]) != crc {
            return Err(format!("the BinHex {what} fork's checksum is wrong"));
        }
        Ok(f[..len].to_vec())
    };
    let data = fork(h.len(), dlen, "data")?;
    let rsrc = fork(h.len() + dlen + 2, rlen, "resource")?;
    let mut f = MacFile::new(
        &h[1..1 + nlen],
        [h[at], h[at + 1], h[at + 2], h[at + 3]],
        [h[at + 4], h[at + 5], h[at + 6], h[at + 7]],
    );
    f.set_flags(u16::from_be_bytes([h[at + 8], h[at + 9]]));
    f.data = data;
    f.rsrc = rsrc;
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encode as BinHex (no run lengths), for the round trip.
    fn encode_plain(name: &[u8], ty: &[u8; 4], cr: &[u8; 4], data: &[u8], rsrc: &[u8]) -> Vec<u8> {
        let mut b = vec![name.len() as u8];
        b.extend_from_slice(name);
        b.push(0);
        b.extend_from_slice(ty);
        b.extend_from_slice(cr);
        b.extend_from_slice(&0u16.to_be_bytes());
        b.extend_from_slice(&(data.len() as u32).to_be_bytes());
        b.extend_from_slice(&(rsrc.len() as u32).to_be_bytes());
        let c = crate::macbinary::crc16(&b);
        b.extend_from_slice(&c.to_be_bytes());
        for f in [data, rsrc] {
            b.extend_from_slice(f);
            b.extend_from_slice(&crate::macbinary::crc16(f).to_be_bytes());
        }
        // No byte may be $90 unescaped.
        let mut esc = Vec::new();
        for &x in &b {
            esc.push(x);
            if x == 0x90 {
                esc.push(0);
            }
        }
        let mut out = b"(This file must be converted with BinHex 4.0)\r\r:".to_vec();
        let mut bits = 0u32;
        let mut n = 0;
        for (i, &x) in esc.iter().enumerate() {
            bits = (bits << 8) | u32::from(x);
            n += 8;
            while n >= 6 {
                n -= 6;
                out.push(ALPHABET[((bits >> n) & 63) as usize]);
            }
            if i % 48 == 47 {
                out.push(b'\r');
            }
        }
        if n > 0 {
            out.push(ALPHABET[((bits << (6 - n)) & 63) as usize]);
        }
        out.push(b':');
        out
    }

    #[test]
    fn a_file_round_trips_with_both_forks() {
        let data: Vec<u8> = (0..300u32).map(|i| (i * 7) as u8).collect();
        let rsrc = vec![0x90, 1, 2, 0x90, 0x90];
        let text = encode_plain(b"Read Me", b"TEXT", b"ttxt", &data, &rsrc);
        assert!(is_binhex(&text));
        let f = decode(&text).unwrap();
        assert_eq!(f.name, "Read Me");
        assert_eq!(&f.file_type, b"TEXT");
        assert_eq!(&f.creator, b"ttxt");
        assert_eq!(f.data, data);
        assert_eq!(f.rsrc, rsrc);
        let mut bad = text.clone();
        let at = bad.len() - 10;
        bad[at] = if bad[at] == b'!' { b'"' } else { b'!' };
        assert!(decode(&bad).is_err());
    }

    /// The encoder's output decodes to the same file: runs (including runs
    /// of $90), a Mac Roman name, both forks, 64-character lines.
    #[test]
    fn the_encoder_round_trips() {
        let mut f = MacFile::new(b"Caf\x8E\xAA \xA5", *b"APPL", *b"GAME");
        f.set_flags(0x2100);
        let mut data = vec![0u8; 1000];
        data.extend_from_slice(&[0x90; 600]);
        data.extend((0..2000u32).map(|i| (i * 13 % 251) as u8));
        data.extend_from_slice(&[0x90, 0x90, 7, 7, 0x90]);
        f.data = data;
        f.rsrc = (0..777u32).map(|i| (i % 7) as u8).collect();
        let text = encode(&f);
        assert!(is_binhex(&text));
        let body = &text[text.iter().position(|&c| c == b':').unwrap()..];
        for line in body.split(|&c| c == b'\n').filter(|l| !l.is_empty()) {
            assert!(line.len() <= 64, "{} columns", line.len());
        }
        // The runs made it smaller than the 4/3 of plain encoding.
        assert!(text.len() < (f.data.len() + f.rsrc.len()) * 4 / 3);
        assert_eq!(decode_file(&text).unwrap(), f);
        let empty = MacFile::new(b"E", *b"TEXT", *b"ttxt");
        assert_eq!(decode_file(&encode(&empty)).unwrap(), empty);
    }
}
