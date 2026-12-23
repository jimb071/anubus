//! The IBM System/34 MFM layout of 720K and 1.44 MB disks, as the SWIM's
//! ISM reads and writes them.
//!
//! A track is a run of bytes, some of them marks (`A1` and `C2` written
//! with a clock bit missing, which is how the controller finds the start of
//! a field). Each sector is an ID field (`A1 A1 A1 FE`, cylinder, head,
//! sector from 1, size code 2, CRC) and a data field (`A1 A1 A1 FB`, 512
//! bytes, CRC). The CRC is CCITT (polynomial `$1021`, preset `$FFFF`) over
//! the field from its first mark on.

/// Bytes of a 1.44 MB track (300 rpm, 500 kbit/s).
pub const HD_TRACK_BYTES: usize = 12_500;
/// Bytes of a 720K track (300 rpm, 250 kbit/s).
pub const DD_TRACK_BYTES: usize = 6_250;

/// One step of the CCITT CRC over `byte`.
pub fn crc_step(crc: u16, byte: u8) -> u16 {
    let mut c = crc ^ (u16::from(byte) << 8);
    for _ in 0..8 {
        c = if c & 0x8000 != 0 {
            (c << 1) ^ 0x1021
        } else {
            c << 1
        };
    }
    c
}

/// The CRC of `bytes` from the preset.
pub fn crc(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |c, &b| crc_step(c, b))
}

/// A track's bytes with their mark flags, and where its fields are.
#[derive(Clone, Debug, Default)]
pub struct MfmTrack {
    pub bytes: Vec<u8>,
    pub marks: Vec<bool>,
    /// (index of the ID field's first mark, sector number from 1).
    pub ids: Vec<(usize, u8)>,
    /// Index of each data field's first mark, in sector order (sector 1 first).
    pub data: Vec<usize>,
}

impl MfmTrack {
    fn push(&mut self, byte: u8, n: usize) {
        for _ in 0..n {
            self.bytes.push(byte);
            self.marks.push(false);
        }
    }

    fn mark(&mut self, byte: u8) {
        self.bytes.push(byte);
        self.marks.push(true);
    }
}

/// Lay out cylinder `cyl`, head `head` from `sectors` (each 512 bytes, the
/// first is sector 1), padded with gap bytes to `track_bytes`.
pub fn build_track(cyl: u8, head: u8, sectors: &[&[u8]], track_bytes: usize) -> MfmTrack {
    let mut t = MfmTrack::default();
    let gap3 = if sectors.len() > 9 { 84 } else { 80 };
    t.push(0x4E, 80);
    t.push(0x00, 12);
    for _ in 0..3 {
        t.mark(0xC2);
    }
    t.push(0xFC, 1);
    t.push(0x4E, 50);
    t.data = vec![0; sectors.len()];
    for (i, data) in sectors.iter().enumerate() {
        let r = i as u8 + 1;
        t.push(0x00, 12);
        t.ids.push((t.bytes.len(), r));
        let id = [0xA1, 0xA1, 0xA1, 0xFE, cyl, head, r, 2];
        for &b in &id[..3] {
            t.mark(b);
        }
        let c = crc(&id);
        for b in id[3..].iter().copied().chain(c.to_be_bytes()) {
            t.push(b, 1);
        }
        t.push(0x4E, 22);
        t.push(0x00, 12);
        t.data[i] = t.bytes.len();
        for _ in 0..3 {
            t.mark(0xA1);
        }
        let mut c = crc(&[0xA1, 0xA1, 0xA1, 0xFB]);
        t.push(0xFB, 1);
        for &b in data.iter() {
            c = crc_step(c, b);
            t.push(b, 1);
        }
        for b in c.to_be_bytes() {
            t.push(b, 1);
        }
        t.push(0x4E, gap3);
    }
    let fill = track_bytes.saturating_sub(t.bytes.len()).max(1);
    t.push(0x4E, fill);
    t
}

/// The data fields found in what the Mac wrote: (sector number from 1,
/// the 512 bytes) for each `A1 A1 A1 FB` whose CRC holds. A data field
/// takes its sector from the ID field written before it in the same
/// stream (a format) or, failing that, from `current`: the sector whose ID
/// field passed under the head before the write began.
pub fn find_data_fields(written: &[(u8, bool)], current: Option<u8>) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut sector = current;
    let mut i = 0;
    let starts_marks = |i: usize| {
        written.len() >= i + 4
            && written[i..i + 3].iter().all(|&(b, m)| m && b == 0xA1)
            && (i == 0 || !written[i - 1].1)
    };
    while i < written.len() {
        if !starts_marks(i) {
            i += 1;
            continue;
        }
        let am = written[i + 3].0;
        let body: Vec<u8> = written[i..].iter().map(|&(b, _)| b).collect();
        match am {
            0xFE if body.len() >= 10 => {
                if crc(&body[..10]) == 0 {
                    sector = Some(body[6]);
                }
                i += 10;
            }
            0xFB if body.len() >= 4 + 512 + 2 => {
                if crc(&body[..518]) == 0 {
                    if let Some(s) = sector.take() {
                        out.push((s, body[4..516].to_vec()));
                    }
                }
                i += 518;
            }
            _ => i += 4,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crc_of_a_field_with_its_crc_is_zero() {
        assert_eq!(
            crc(&[0xA1, 0xA1, 0xA1]),
            0xCDB4,
            "the well-known preset after the sync marks"
        );
        let id = [0xA1, 0xA1, 0xA1, 0xFE, 3, 1, 7, 2];
        let c = crc(&id);
        let mut whole = id.to_vec();
        whole.extend(c.to_be_bytes());
        assert_eq!(crc(&whole), 0);
    }

    #[test]
    fn a_track_holds_its_eighteen_sectors_with_good_crcs() {
        let secs: Vec<Vec<u8>> = (0..18).map(|i| vec![i as u8; 512]).collect();
        let refs: Vec<&[u8]> = secs.iter().map(Vec::as_slice).collect();
        let t = build_track(5, 1, &refs, HD_TRACK_BYTES);
        assert_eq!(t.bytes.len(), HD_TRACK_BYTES);
        assert_eq!(t.ids.len(), 18);
        for (k, &(at, r)) in t.ids.iter().enumerate() {
            assert_eq!(r as usize, k + 1);
            assert_eq!(t.bytes[at..at + 8], [0xA1, 0xA1, 0xA1, 0xFE, 5, 1, r, 2]);
            assert!(t.marks[at] && t.marks[at + 2] && !t.marks[at + 3]);
            assert_eq!(crc(&t.bytes[at..at + 10]), 0);
            let d = t.data[k];
            assert_eq!(t.bytes[d + 3], 0xFB);
            assert_eq!(t.bytes[d + 4], k as u8);
            assert_eq!(crc(&t.bytes[d..d + 518]), 0);
        }
    }

    #[test]
    fn written_data_fields_are_found_with_their_sector() {
        let secs = [vec![9u8; 512]];
        let refs: Vec<&[u8]> = secs.iter().map(Vec::as_slice).collect();
        let t = build_track(0, 0, &refs, HD_TRACK_BYTES);
        let w: Vec<(u8, bool)> = t
            .bytes
            .iter()
            .copied()
            .zip(t.marks.iter().copied())
            .collect();
        // A format: the ID field names the sector.
        assert_eq!(find_data_fields(&w, None), vec![(1, vec![9; 512])]);
        // A data field alone takes the sector under the head.
        let d = t.data[0];
        assert_eq!(
            find_data_fields(&w[d - 12..], Some(1)),
            vec![(1, vec![9; 512])]
        );
        assert!(find_data_fields(&w[d - 12..], None).is_empty());
        // A damaged field is refused.
        let mut bad = w.clone();
        bad[d + 100].0 ^= 1;
        assert!(find_data_fields(&bad, None).is_empty());
    }
}
