//! Apple's 6-and-2 GCR, as the Macintosh's 400K and 800K disks carry it.
//!
//! A sector is an address field (`D5 AA 96`, track, sector, side, format,
//! checksum, `DE AA`) and a data field (`D5 AA AD`, the sector number, 699
//! nibbles for the 12 tag bytes and 512 data bytes, four checksum nibbles,
//! `DE AA`). Every value on the disk is a 6-bit number written as one of
//! the 64 disk nibbles in [`NIBBLES`] (the table the `.Sony` driver itself
//! writes from). The data are scrambled with three running checksums, the
//! scheme the driver's write loop uses: [`encode_sector`] and
//! [`decode_sector`] are each other's inverse.

/// The 64 disk nibbles, indexed by the 6-bit value they stand for.
pub const NIBBLES: [u8; 64] = [
    0x96, 0x97, 0x9A, 0x9B, 0x9D, 0x9E, 0x9F, 0xA6, 0xA7, 0xAB, 0xAC, 0xAD, 0xAE, 0xAF, 0xB2, 0xB3,
    0xB4, 0xB5, 0xB6, 0xB7, 0xB9, 0xBA, 0xBB, 0xBC, 0xBD, 0xBE, 0xBF, 0xCB, 0xCD, 0xCE, 0xCF, 0xD3,
    0xD6, 0xD7, 0xD9, 0xDA, 0xDB, 0xDC, 0xDD, 0xDE, 0xDF, 0xE5, 0xE6, 0xE7, 0xE9, 0xEA, 0xEB, 0xEC,
    0xED, 0xEE, 0xEF, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF9, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF,
];

/// Bytes in a sector as the data field carries them: 12 tag bytes, then 512.
pub const SECTOR_BYTES: usize = 524;
/// Nibbles of the data field's payload: the scrambled bytes, then the checksum.
pub const DATA_NIBBLES: usize = 699;
pub const CHECKSUM_NIBBLES: usize = 4;

/// The 6-bit value a disk nibble stands for, if it is one.
pub fn value_of(nibble: u8) -> Option<u8> {
    NIBBLES.iter().position(|&n| n == nibble).map(|v| v as u8)
}

/// The format byte of the address field: `$22` on a two-sided disk (side
/// bit and 2:1 interleave), `$02` on a one-sided one. The driver reads it
/// to tell an 800K disk from a 400K one.
pub fn format_byte(two_sided: bool) -> u8 {
    if two_sided {
        0x22
    } else {
        0x02
    }
}

/// The address field's nibbles, marks included.
pub fn address_field(track: u8, side: u8, sector: u8, format: u8) -> [u8; 10] {
    let t = track & 0x3F;
    let s = (side << 5) | (track >> 6);
    let sum = (t ^ sector ^ s ^ format) & 0x3F;
    [
        0xD5,
        0xAA,
        0x96,
        NIBBLES[usize::from(t)],
        NIBBLES[usize::from(sector & 0x3F)],
        NIBBLES[usize::from(s & 0x3F)],
        NIBBLES[usize::from(format & 0x3F)],
        NIBBLES[usize::from(sum)],
        0xDE,
        0xAA,
    ]
}

/// The 699 + 4 nibbles of a data field's payload for `data` (12 tag bytes,
/// then the 512 bytes of the block).
pub fn encode_sector(data: &[u8; SECTOR_BYTES]) -> Vec<u8> {
    let (mut c1, mut c2, mut c3) = (0u32, 0u32, 0u32);
    let mut b1 = [0u8; 175];
    let mut b2 = [0u8; 175];
    let mut b3 = [0u8; 175];
    let mut i = 0;
    for j in 0..175 {
        // c1 rotates left; the bit that leaves it is carried into c3.
        c1 = (c1 & 0xFF) << 1;
        if c1 & 0x100 != 0 {
            c1 += 1;
        }
        let v = u32::from(data[i]);
        i += 1;
        c3 += v;
        if c1 & 0x100 != 0 {
            c3 += 1;
            c1 &= 0xFF;
        }
        b1[j] = ((v ^ c1) & 0xFF) as u8;
        let v = u32::from(data[i]);
        i += 1;
        c2 += v;
        if c3 > 0xFF {
            c2 += 1;
            c3 &= 0xFF;
        }
        b2[j] = ((v ^ c3) & 0xFF) as u8;
        if i == SECTOR_BYTES {
            break;
        }
        let v = u32::from(data[i]);
        i += 1;
        c1 += v;
        if c2 > 0xFF {
            c1 += 1;
            c2 &= 0xFF;
        }
        b3[j] = ((v ^ c2) & 0xFF) as u8;
    }
    let mut out = Vec::with_capacity(DATA_NIBBLES + CHECKSUM_NIBBLES);
    for j in 0..175 {
        let hi = ((b1[j] >> 2) & 0x30) | ((b2[j] >> 4) & 0x0C) | ((b3[j] >> 6) & 0x03);
        out.push(NIBBLES[usize::from(hi)]);
        out.push(NIBBLES[usize::from(b1[j] & 0x3F)]);
        out.push(NIBBLES[usize::from(b2[j] & 0x3F)]);
        if j != 174 {
            out.push(NIBBLES[usize::from(b3[j] & 0x3F)]);
        }
    }
    let c4 = ((c1 & 0xC0) >> 6) | ((c2 & 0xC0) >> 4) | ((c3 & 0xC0) >> 2);
    for v in [c4, c3 & 0x3F, c2 & 0x3F, c1 & 0x3F] {
        out.push(NIBBLES[v as usize]);
    }
    out
}

/// The bytes of a data field's payload (the 703 nibbles after the sector
/// number), or `None` when a nibble is not a disk nibble or the checksum
/// does not match.
pub fn decode_sector(nibbles: &[u8]) -> Option<[u8; SECTOR_BYTES]> {
    if nibbles.len() < DATA_NIBBLES + CHECKSUM_NIBBLES {
        return None;
    }
    let mut vals = nibbles[..DATA_NIBBLES + CHECKSUM_NIBBLES]
        .iter()
        .map(|&n| value_of(n).map(u32::from));
    let mut next = || vals.next().flatten();
    let mut out = [0u8; SECTOR_BYTES];
    let mut i = 0;
    let (mut c1, mut c2, mut c3) = (0u32, 0u32, 0u32);
    for j in 0..175 {
        let w4 = next()?;
        let w1 = next()?;
        let w2 = next()?;
        let w3 = if j != 174 { next()? } else { 0 };
        let b1 = w1 | ((w4 << 2) & 0xC0);
        let b2 = w2 | ((w4 << 4) & 0xC0);
        let b3 = w3 | ((w4 << 6) & 0xC0);
        c1 = (c1 & 0xFF) << 1;
        if c1 & 0x100 != 0 {
            c1 += 1;
        }
        let v = (b1 ^ (c1 & 0xFF)) & 0xFF;
        c3 += v;
        if c1 & 0x100 != 0 {
            c3 += 1;
            c1 &= 0xFF;
        }
        out[i] = v as u8;
        i += 1;
        let v = (b2 ^ c3) & 0xFF;
        c2 += v;
        if c3 > 0xFF {
            c2 += 1;
            c3 &= 0xFF;
        }
        out[i] = v as u8;
        i += 1;
        if i == SECTOR_BYTES {
            break;
        }
        let v = (b3 ^ c2) & 0xFF;
        c1 += v;
        if c2 > 0xFF {
            c1 += 1;
            c2 &= 0xFF;
        }
        out[i] = v as u8;
        i += 1;
    }
    let w4 = next()?;
    let e3 = next()? | ((w4 << 2) & 0xC0);
    let e2 = next()? | ((w4 << 4) & 0xC0);
    let e1 = next()? | ((w4 << 6) & 0xC0);
    (e1 == c1 & 0xFF && e2 == c2 & 0xFF && e3 == c3 & 0xFF).then_some(out)
}

/// The data fields found in a stream of nibbles the Mac wrote: (sector
/// number, the 524 bytes) for each `D5 AA AD` followed by a payload whose
/// checksum holds. Address fields (written by a format) and the sync and
/// bit-slip nibbles around them are passed over.
pub fn find_data_fields(written: &[u8]) -> Vec<(u8, [u8; SECTOR_BYTES])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 < written.len() {
        if written[i..i + 3] == [0xD5, 0xAA, 0xAD] {
            if let Some(sector) = value_of(written[i + 3]) {
                if let Some(data) = written.get(i + 4..).and_then(decode_sector) {
                    out.push((sector, data));
                    i += 4 + DATA_NIBBLES + CHECKSUM_NIBBLES;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

/// The order sectors follow each other round a track: 2:1 interleave, as
/// Apple formats them (12 sectors: 0 6 1 7 2 8 3 9 4 10 5 11).
pub fn interleave(sectors: usize) -> Vec<u8> {
    let mut slots: Vec<Option<u8>> = vec![None; sectors];
    let mut pos = 0;
    for s in 0..sectors {
        while slots[pos].is_some() {
            pos = (pos + 1) % sectors;
        }
        slots[pos] = Some(s as u8);
        pos = (pos + 2) % sectors;
    }
    slots.into_iter().map(|s| s.unwrap_or(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sector_survives_encoding_and_a_damaged_one_is_refused() {
        let mut data = [0u8; SECTOR_BYTES];
        for (i, b) in data.iter_mut().enumerate() {
            *b = (i * 7 + i / 3) as u8;
        }
        let nib = encode_sector(&data);
        assert_eq!(nib.len(), DATA_NIBBLES + CHECKSUM_NIBBLES);
        assert!(nib.iter().all(|&n| n & 0x80 != 0), "all disk nibbles");
        assert_eq!(decode_sector(&nib), Some(data));
        let mut bad = nib.clone();
        bad[300] = if bad[300] == 0x96 { 0x97 } else { 0x96 };
        assert_eq!(decode_sector(&bad), None, "the checksum catches a change");
        // All zeros and all ones round-trip too.
        for fill in [0u8, 0xFF] {
            let d = [fill; SECTOR_BYTES];
            assert_eq!(decode_sector(&encode_sector(&d)), Some(d));
        }
    }

    #[test]
    fn the_address_field_carries_track_side_sector_and_format() {
        let a = address_field(70, 1, 9, format_byte(true));
        assert_eq!(a[..3], [0xD5, 0xAA, 0x96]);
        assert_eq!(value_of(a[3]), Some(70 & 0x3F));
        assert_eq!(value_of(a[4]), Some(9));
        assert_eq!(value_of(a[5]), Some(0x21), "side bit and track bit 6");
        assert_eq!(value_of(a[6]), Some(0x22));
        assert_eq!(value_of(a[7]), Some((6 ^ 9 ^ 0x21 ^ 0x22) & 0x3F));
        assert_eq!(a[8..], [0xDE, 0xAA]);
    }

    #[test]
    fn data_fields_are_found_in_a_written_stream() {
        let d = [0x5Au8; SECTOR_BYTES];
        let mut w = vec![
            0xFF, 0x3F, 0xCF, 0xF3, 0xFC, 0xFF, 0xD5, 0xAA, 0xAD, NIBBLES[5],
        ];
        w.extend(encode_sector(&d));
        w.extend([0xDE, 0xAA, 0xFF]);
        assert_eq!(find_data_fields(&w), vec![(5, d)]);
        assert!(find_data_fields(&w[..300]).is_empty(), "cut short");
    }

    #[test]
    fn sectors_are_interleaved_two_to_one() {
        assert_eq!(interleave(12), [0, 6, 1, 7, 2, 8, 3, 9, 4, 10, 5, 11]);
        let mut eight = interleave(8);
        assert_eq!(eight[..2], [0, 4]);
        eight.sort_unstable();
        assert_eq!(eight, (0..8).collect::<Vec<u8>>());
    }
}
