//! Open Firmware's variables in the flash NVRAM, as Open Firmware 4.2.8f1
//! lays them out (read from what `sync-nvram` wrote): the 16 KB are two
//! 8 KB banks, and the valid bank with the highest generation is the
//! current one. A bank is a list of CHRP partitions, each with a 16-byte
//! header (signature, checksum, length in 16-byte units, big-endian, and
//! a 12-byte name); the first, `nvram` (signature `0x5A`, 32 bytes), holds
//! the Adler-32 of the rest of the bank (from byte `0x14` to the end) at
//! `0x10` and the generation at `0x14`. Then `system` (`0x5F`, 0x1E0
//! bytes, zeros), `common` (`0x70`, 0x1010 bytes) and a free partition
//! (`0x7F`, named `wwwwwwwwwwww`) to the end. `common` holds the
//! variables as `name=value` strings, each ending in a zero byte; a
//! variable that is not there has its default (the firmware accepts a
//! `common` with only the variables that differ).
//!
//! [`set_probe_script`] adds or removes [`PROBE_SCRIPT`] in `nvramrc`, the
//! way the emulator gets the Sawtooth's PCI slots probed (see
//! `docs/ppc-g4.md`, "Phase 0: PCI slots").

/// One bank.
pub const BANK: usize = 0x2000;

/// The `nvramrc` line that has Open Firmware probe the PCI bus's slot
/// devices `0x12`, `0x13` and `0x1A` ([`crate::PCI_SLOTS`]): it runs
/// before `probe-pci` and adds their bits to the bus's
/// `pci-probe-request`.
pub const PROBE_SCRIPT: &str =
    "dev /pci@f2000000 h# 40c0000 pci-probe-request or to pci-probe-request device-end";

const COMMON: usize = 0x200;
const COMMON_LEN: usize = 0x1010;
const SYSTEM: usize = 0x20;

/// The CHRP header checksum of the 16-byte header `h` (byte 1 excluded).
fn header_sum(h: &[u8]) -> u8 {
    let mut s = u32::from(h[0]);
    for &b in &h[2..16] {
        s += u32::from(b);
        s = (s + (s >> 8)) & 0xFF;
    }
    s as u8
}

fn header(sig: u8, len: usize, name: &[u8]) -> [u8; 16] {
    let mut h = [0u8; 16];
    h[0] = sig;
    h[2..4].copy_from_slice(&((len / 16) as u16).to_be_bytes());
    h[4..4 + name.len()].copy_from_slice(name);
    h[1] = header_sum(&h);
    h
}

fn generation(bank: &[u8]) -> u32 {
    u32::from_be_bytes([bank[0x14], bank[0x15], bank[0x16], bank[0x17]])
}

/// Whether `bank` holds a valid NVRAM image.
fn valid(bank: &[u8]) -> bool {
    bank[0] == 0x5A
        && header_sum(bank) == bank[1]
        && &bank[4..9] == b"nvram"
        && crate::adler32(&bank[0x14..]).to_be_bytes() == bank[0x10..0x14]
}

/// The current bank's offset in the 16 KB, if either bank is valid.
pub fn current_bank(nv: &[u8]) -> Option<usize> {
    [0, BANK]
        .into_iter()
        .filter(|&o| nv.len() >= o + BANK && valid(&nv[o..o + BANK]))
        .max_by_key(|&o| generation(&nv[o..o + BANK]))
}

/// The `common` partition of `bank`: (offset of its data, data length).
fn common(bank: &[u8]) -> Option<(usize, usize)> {
    let mut o = 0;
    while o + 16 <= bank.len() {
        let len = 16 * usize::from(u16::from_be_bytes([bank[o + 2], bank[o + 3]]));
        if len == 0 || o + len > bank.len() {
            return None;
        }
        if bank[o] == 0x70 && &bank[o + 4..o + 10] == b"common" {
            return Some((o + 16, len - 16));
        }
        o += len;
    }
    None
}

/// The variables in the current bank, in order.
pub fn variables(nv: &[u8]) -> Vec<(String, String)> {
    let Some(b) = current_bank(nv) else {
        return Vec::new();
    };
    let bank = &nv[b..b + BANK];
    let Some((at, len)) = common(bank) else {
        return Vec::new();
    };
    bank[at..at + len]
        .split(|&c| c == 0)
        .take_while(|s| !s.is_empty())
        .filter_map(|s| {
            let s = String::from_utf8_lossy(s);
            let (k, v) = s.split_once('=')?;
            Some((k.to_string(), v.to_string()))
        })
        .collect()
}

/// A new bank as the firmware lays one out, with `vars` in `common`.
fn fresh_bank() -> Vec<u8> {
    let mut bank = vec![0u8; BANK];
    bank[..16].copy_from_slice(&header(0x5A, 0x20, b"nvram"));
    bank[SYSTEM..SYSTEM + 16].copy_from_slice(&header(0x5F, COMMON - SYSTEM, b"system"));
    bank[COMMON..COMMON + 16].copy_from_slice(&header(0x70, COMMON_LEN, b"common"));
    let free = COMMON + COMMON_LEN;
    bank[free..free + 16].copy_from_slice(&header(0x7F, BANK - free, b"wwwwwwwwwwww"));
    bank
}

/// Write `vars` into `bank`'s `common` partition and seal the bank; false
/// when they do not fit.
fn store(bank: &mut [u8], vars: &[(String, String)]) -> bool {
    let Some((at, len)) = common(bank) else {
        return false;
    };
    let mut data = Vec::new();
    for (k, v) in vars {
        data.extend_from_slice(k.as_bytes());
        data.push(b'=');
        data.extend_from_slice(v.as_bytes());
        data.push(0);
    }
    if data.len() >= len {
        return false;
    }
    data.resize(len, 0);
    bank[at..at + len].copy_from_slice(&data);
    let sum = crate::adler32(&bank[0x14..]);
    bank[0x10..0x14].copy_from_slice(&sum.to_be_bytes());
    true
}

/// Write `bytes` at `at` in the Mac OS's XPRAM, the `APL,MacOS75`
/// partition of the current bank (the Mac OS and Mac OS X keep their PRAM
/// there on this machine, not in the PMU), and seal the bank again.
/// False, with nothing changed, when there is no such partition yet (a
/// blank NVRAM: the Mac OS makes it) or the bytes would not fit in it.
pub fn set_xpram(nv: &mut [u8], at: usize, bytes: &[u8]) -> bool {
    let Some(b) = current_bank(nv) else {
        return false;
    };
    let bank = &mut nv[b..b + BANK];
    let mut o = 0;
    while o + 16 <= bank.len() {
        let len = 16 * usize::from(u16::from_be_bytes([bank[o + 2], bank[o + 3]]));
        if len == 0 || o + len > bank.len() {
            return false;
        }
        if &bank[o + 4..o + 15] == b"APL,MacOS75" {
            if 16 + at + bytes.len() > len {
                return false;
            }
            bank[o + 16 + at..o + 16 + at + bytes.len()].copy_from_slice(bytes);
            let sum = crate::adler32(&bank[0x14..]);
            bank[0x10..0x14].copy_from_slice(&sum.to_be_bytes());
            return true;
        }
        o += len;
    }
    false
}

fn set(vars: &mut Vec<(String, String)>, key: &str, value: String) {
    match vars.iter_mut().find(|(k, _)| k == key) {
        Some((_, v)) => *v = value,
        None => vars.push((key.to_string(), value)),
    }
}

/// Put [`PROBE_SCRIPT`] in `nvramrc` with `use-nvramrc?` true (`on`), or
/// take it out (`!on`): the script's other lines are kept, and an
/// `nvramrc` left empty is removed with `use-nvramrc?`. A blank NVRAM gets
/// a bank of its own when `on`. `nv` is the 16 KB. Returns whether
/// anything changed.
pub fn set_probe_script(nv: &mut [u8], on: bool) -> bool {
    let mut vars = variables(nv);
    let script = vars
        .iter()
        .find(|(k, _)| k == "nvramrc")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let mut lines: Vec<&str> = script
        .split(['\n', '\r'])
        .filter(|l| !l.trim().is_empty())
        .collect();
    let has = lines.iter().any(|l| l.trim() == PROBE_SCRIPT);
    let enabled = vars.iter().any(|(k, v)| k == "use-nvramrc?" && v == "true");
    if on {
        if has && enabled {
            return false;
        }
        if !has {
            lines.push(PROBE_SCRIPT);
        }
        let script = lines.join("\n");
        set(&mut vars, "use-nvramrc?", "true".into());
        set(&mut vars, "nvramrc", script);
    } else {
        if !has {
            return false;
        }
        lines.retain(|l| l.trim() != PROBE_SCRIPT);
        if lines.is_empty() {
            vars.retain(|(k, _)| k != "nvramrc" && k != "use-nvramrc?");
        } else {
            let script = lines.join("\n");
            set(&mut vars, "nvramrc", script);
        }
    }
    write_variables(nv, &vars)
}

/// Store `vars` as the whole `common` partition of the current bank (a
/// blank NVRAM gets a bank of its own); false when they do not fit.
fn write_variables(nv: &mut [u8], vars: &[(String, String)]) -> bool {
    let current = current_bank(nv);
    let b = current.unwrap_or(0);
    let mut bank = if current.is_some() {
        nv[b..b + BANK].to_vec()
    } else {
        fresh_bank()
    };
    if !store(&mut bank, vars) {
        return false;
    }
    nv[b..b + BANK].copy_from_slice(&bank);
    true
}

/// Set Open Firmware variables (`name`, `value`) in the 16 KB `nv`, as
/// `setenv` and `sync-nvram` would; false when they do not fit.
pub fn set_variables(nv: &mut [u8], new: &[(&str, &str)]) -> bool {
    let mut vars = variables(nv);
    for (k, v) in new {
        set(&mut vars, k, (*v).to_string());
    }
    write_variables(nv, &vars)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Mac OS's XPRAM partition is written in the newer bank, which
    /// stays valid; without one nothing changes.
    #[test]
    fn xpram_is_written_in_the_mac_os_partition() {
        let mut nv = vec![0u8; 2 * BANK];
        assert!(!set_xpram(&mut nv, 0xEC, &[1, 2, 3, 4]), "blank NVRAM");
        let mut bank = fresh_bank();
        let free = COMMON + COMMON_LEN;
        bank[free..free + 16].copy_from_slice(&header(0xA0, 0x510, b"APL,MacOS75"));
        let rest = free + 0x510;
        bank[rest..rest + 16].copy_from_slice(&header(0x7F, BANK - rest, b"wwwwwwwwwwww"));
        bank[0x17] = 5;
        let sum = crate::adler32(&bank[0x14..]);
        bank[0x10..0x14].copy_from_slice(&sum.to_be_bytes());
        nv[BANK..].copy_from_slice(&bank);
        assert!(!set_xpram(&mut nv[..BANK], 0, &[1]), "no partition");
        assert!(set_xpram(&mut nv, 0xEC, &[0x00, 0xFF, 0xAB, 0xA0]));
        assert_eq!(current_bank(&nv), Some(BANK), "still valid");
        assert_eq!(nv[BANK + free + 16 + 0xEC..][..4], [0x00, 0xFF, 0xAB, 0xA0]);
        assert!(!set_xpram(&mut nv, 0x500, &[0; 4]), "past the partition");
    }

    fn get(nv: &[u8], key: &str) -> Option<String> {
        variables(nv)
            .into_iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    #[test]
    fn variables_are_set_in_a_blank_nvram_and_changed_in_place() {
        let mut nv = vec![0xFF; 2 * BANK];
        assert!(set_variables(
            &mut nv,
            &[("output-device", "ttya"), ("auto-boot?", "false")]
        ));
        assert_eq!(get(&nv, "output-device").as_deref(), Some("ttya"));
        assert!(set_variables(&mut nv, &[("auto-boot?", "true")]));
        assert_eq!(get(&nv, "auto-boot?").as_deref(), Some("true"));
        assert_eq!(variables(&nv).len(), 2);
        let long = "x".repeat(5000);
        assert!(!set_variables(&mut nv, &[("nvramrc", &long)]), "too big");
        assert_eq!(variables(&nv).len(), 2, "left as it was");
    }

    #[test]
    fn a_blank_nvram_gets_a_bank_with_the_script() {
        let mut nv = vec![0xFF; 2 * BANK];
        assert!(!set_probe_script(&mut nv, false), "nothing to take out");
        assert!(nv.iter().all(|&b| b == 0xFF));
        assert!(set_probe_script(&mut nv, true));
        assert_eq!(current_bank(&nv), Some(0));
        // The layout the firmware writes (seen after `sync-nvram`).
        assert_eq!(
            &nv[..16],
            &[0x5A, 0x82, 0, 2, b'n', b'v', b'r', b'a', b'm', 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(&nv[0x20..0x24], &[0x5F, 0x25, 0x00, 0x1E]);
        assert_eq!(&nv[0x200..0x204], &[0x70, 0xFD, 0x01, 0x01]);
        assert_eq!(&nv[0x1210..0x1214], &[0x7F, 0xF8, 0x00, 0xDF]);
        assert_eq!(get(&nv, "use-nvramrc?").as_deref(), Some("true"));
        assert_eq!(get(&nv, "nvramrc").as_deref(), Some(PROBE_SCRIPT));
        assert!(!set_probe_script(&mut nv, true), "already there");
        assert!(set_probe_script(&mut nv, false));
        assert_eq!(get(&nv, "nvramrc"), None);
        assert_eq!(get(&nv, "use-nvramrc?"), None);
    }

    #[test]
    fn the_script_joins_what_nvramrc_already_has_in_the_newer_bank() {
        let mut nv = vec![0xFF; 2 * BANK];
        let mut old = fresh_bank();
        store(&mut old, &[("auto-boot?".into(), "false".into())]);
        let mut new = fresh_bank();
        new[0x17] = 1; // generation 1
        let vars = vec![
            ("auto-boot?".into(), "true".into()),
            ("nvramrc".into(), ": hi .\" hi\" ;".into()),
        ];
        store(&mut new, &vars);
        nv[..BANK].copy_from_slice(&old);
        nv[BANK..].copy_from_slice(&new);
        assert_eq!(current_bank(&nv), Some(BANK));
        assert!(set_probe_script(&mut nv, true));
        assert_eq!(current_bank(&nv), Some(BANK));
        assert_eq!(get(&nv, "auto-boot?").as_deref(), Some("true"));
        assert_eq!(
            get(&nv, "nvramrc"),
            Some(format!(": hi .\" hi\" ;\n{PROBE_SCRIPT}"))
        );
        assert_eq!(get(&nv, "use-nvramrc?").as_deref(), Some("true"));
        assert!(set_probe_script(&mut nv, false));
        assert_eq!(get(&nv, "nvramrc").as_deref(), Some(": hi .\" hi\" ;"));
        assert_eq!(get(&nv, "use-nvramrc?").as_deref(), Some("true"));
        // The older bank is left alone.
        assert_eq!(&nv[..BANK], &old[..]);
    }
}
