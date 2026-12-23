//! Open Firmware's variables in the Blue and White G3's 8 KB NVRAM.
//!
//! New World Open Firmware (3.1.1 here) keeps CHRP partitions, as the
//! Sawtooth G4's does, but in the plain 8 KB NVRAM behind the I/O chip and
//! without the G4's leading `nvram` partition, generations or Adler-32.
//! Each partition has a 16-byte header: signature, header checksum, length
//! in 16-byte units (big-endian) and a 12-byte name. What the firmware
//! writes into a blank NVRAM (read back from a run):
//!
//! | Offset | Signature | Name | Bytes |
//! |---|---|---|---|
//! | `0x0000` | `0x5F` | `diagnostics` | `0x70` |
//! | `0x0070` | `0x50` | `of-config` | `0x30` |
//! | `0x00A0` | `0x52` | `of-vpd` | `0x90` |
//! | `0x0130` | `0x70` | `common` | `0x1010` |
//! | `0x1140` | `0x72` | `post-err-log` | `0x60` |
//! | `0x11A0` | `0x7F` | `wwwwwwwwwwww` (free) | `0xE60` |
//!
//! `common` holds the variables as `name=value` strings, each ending in a
//! zero byte. The firmware writes all of them; it accepts a `common` with
//! only those that differ from the defaults (verified: `input-device`,
//! `output-device` and `auto-boot?` alone).

const LAYOUT: [(u8, &[u8], usize); 6] = [
    (0x5F, b"diagnostics", 0x70),
    (0x50, b"of-config", 0x30),
    (0x52, b"of-vpd", 0x90),
    (0x70, b"common", 0x1010),
    (0x72, b"post-err-log", 0x60),
    (0x7F, b"wwwwwwwwwwww", 0xE60),
];

/// The CHRP header checksum of the 16-byte header `h` (byte 1 excluded).
fn header_sum(h: &[u8]) -> u8 {
    let mut s = u32::from(h[0]);
    for &b in &h[2..16] {
        s += u32::from(b);
        s = (s + (s >> 8)) & 0xFF;
    }
    s as u8
}

/// The `common` partition: (offset of its data, data length).
fn common(nv: &[u8]) -> Option<(usize, usize)> {
    let mut o = 0;
    while o + 16 <= nv.len() {
        let len = 16 * usize::from(u16::from_be_bytes([nv[o + 2], nv[o + 3]]));
        if len == 0 || o + len > nv.len() || header_sum(&nv[o..o + 16]) != nv[o + 1] {
            return None;
        }
        if nv[o] == 0x70 && &nv[o + 4..o + 11] == b"common\0" {
            return Some((o + 16, len - 16));
        }
        o += len;
    }
    None
}

/// The variables stored in `nv`, in order (none when it has no `common`
/// partition).
pub fn variables(nv: &[u8]) -> Vec<(String, String)> {
    let Some((at, len)) = common(nv) else {
        return Vec::new();
    };
    nv[at..at + len]
        .split(|&c| c == 0)
        .take_while(|s| !s.is_empty())
        .filter_map(|s| {
            let s = String::from_utf8_lossy(s);
            let (k, v) = s.split_once('=')?;
            Some((k.to_string(), v.to_string()))
        })
        .collect()
}

/// Lay out a blank NVRAM as the firmware does, with an empty `common`.
fn format(nv: &mut [u8]) {
    nv.fill(0);
    let mut o = 0;
    for (sig, name, len) in LAYOUT {
        let h = &mut nv[o..o + 16];
        h[0] = sig;
        h[2..4].copy_from_slice(&((len / 16) as u16).to_be_bytes());
        h[4..4 + name.len()].copy_from_slice(name);
        h[1] = header_sum(h);
        o += len;
    }
}

/// Set `vars` in `nv` (8 KB), keeping the others; an NVRAM without a
/// `common` partition is laid out first. False, with nothing changed, when
/// a name or value cannot be stored or they do not fit.
pub fn set_variables(nv: &mut [u8], vars: &[(&str, &str)]) -> bool {
    let bad = |s: &str| s.bytes().any(|b| b == 0);
    if nv.len() != 0x2000
        || vars
            .iter()
            .any(|(k, v)| k.is_empty() || k.contains('=') || bad(k) || bad(v))
    {
        return false;
    }
    let mut all = variables(nv);
    for (k, v) in vars {
        match all.iter_mut().find(|(name, _)| name == k) {
            Some(slot) => slot.1 = v.to_string(),
            None => all.push((k.to_string(), v.to_string())),
        }
    }
    let mut data = Vec::new();
    for (k, v) in &all {
        data.extend_from_slice(k.as_bytes());
        data.push(b'=');
        data.extend_from_slice(v.as_bytes());
        data.push(0);
    }
    let mut out = nv.to_vec();
    if common(&out).is_none() {
        format(&mut out);
    }
    let Some((at, len)) = common(&out) else {
        return false;
    };
    if data.len() >= len {
        return false;
    }
    data.resize(len, 0);
    out[at..at + len].copy_from_slice(&data);
    nv.copy_from_slice(&out);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_are_stored_in_a_new_common_partition_and_changed_in_place() {
        let mut nv = vec![0u8; 0x2000];
        assert!(variables(&nv).is_empty());
        assert!(set_variables(
            &mut nv,
            &[("auto-boot?", "false"), ("boot-device", "hd:")]
        ));
        // The firmware's layout: `common` at 0x130, the free space last.
        assert_eq!(&nv[..4], &[0x5F, 0x03, 0x00, 0x07]);
        assert_eq!(&nv[0x130..0x13A], b"\x70\xfd\x01\x01common");
        assert_eq!(&nv[0x11A0..0x11A4], &[0x7F, 0xFF, 0x00, 0xE6]);
        assert!(set_variables(&mut nv, &[("auto-boot?", "true")]));
        assert_eq!(
            variables(&nv),
            [
                ("auto-boot?".to_string(), "true".to_string()),
                ("boot-device".to_string(), "hd:".to_string())
            ]
        );
    }

    #[test]
    fn what_does_not_fit_or_cannot_be_stored_changes_nothing() {
        let mut nv = vec![0u8; 0x2000];
        assert!(set_variables(&mut nv, &[("a", "b")]));
        let before = nv.clone();
        assert!(!set_variables(&mut nv, &[("nvramrc", &"x".repeat(0x1010))]));
        assert!(!set_variables(&mut nv, &[("a=b", "c")]));
        assert!(!set_variables(&mut nv, &[("", "c")]));
        assert_eq!(nv, before);
        assert!(!set_variables(&mut [0u8; 16], &[("a", "b")]));
    }
}
