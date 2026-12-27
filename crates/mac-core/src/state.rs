//! Save-state file headers: every machine's state starts with eight bytes,
//! the machine's name and one for the layout version. The version is the
//! last byte, or the one before a zero byte (`PDM601D\0`). A state whose
//! layout this build does not read is refused; this module says why, so the
//! user is told "an older version saved this" or "this is another machine's
//! state" rather than "not a save state".

/// What each machine's state starts with, up to the version byte, and what
/// the machine is.
const FAMILIES: [(&[u8], &str); 8] = [
    (b"MACSAVE", "compact Macintosh (128K to Classic)"),
    (b"IICISAV", "Macintosh II, SE/30, Classic II or LC"),
    (b"QD700SV", "Macintosh Quadra or Centris"),
    (b"Q630SV0", "Macintosh LC 580"),
    (b"PDM601", "Power Macintosh 6100, 7100 or 8100"),
    (b"PM8500", "Power Macintosh 8500"),
    (b"G3BEIGE", "Power Macintosh G3"),
    (b"G4SAWTH", "Power Macintosh G4"),
];

/// The layout version as a person reads it: `2` and `'2'` are both "2",
/// and the letters go on from the digits (`'A'` is "10").
fn version(b: u8) -> String {
    if b.is_ascii_digit() {
        char::from(b).to_string()
    } else if b.is_ascii_uppercase() {
        (10 + u32::from(b - b'A')).to_string()
    } else {
        b.to_string()
    }
}

/// Check that `data` starts with `magic` (the machine's name and a version
/// byte, see the module's text) and return what follows it, or the reason it cannot be
/// loaded.
pub fn strip_magic<'a>(data: &'a [u8], magic: &[u8; 8]) -> Result<&'a [u8], String> {
    if let Some(rest) = data.strip_prefix(magic.as_slice()) {
        return Ok(rest);
    }
    let Some(head) = data.get(..8) else {
        return Err("not a save state of this emulator (the file is too short)".into());
    };
    let family = |m: &[u8]| FAMILIES.iter().find(|(f, _)| m.starts_with(f));
    // Where the version byte is: after the family's name.
    let at = family(magic).map_or(7, |(f, _)| f.len());
    if head[..at] == magic[..at] {
        return Err(format!(
            "this state was saved by another version of the emulator (state format {}, \
             this version reads format {}): the layout of saved states changed, so it \
             cannot be loaded. Start the Mac from its disks instead.",
            version(head[at]),
            version(magic[at]),
        ));
    }
    if let Some((_, other)) = family(head) {
        let this = family(magic).map_or("different machine", |(_, n)| *n);
        return Err(wrong_machine(other, this));
    }
    Err("not a save state of this emulator".into())
}

/// Why a state of one machine does not load into another: also for models
/// that share a format and a ROM, whose states would otherwise turn the
/// running machine into the other model behind the configuration's back.
pub fn wrong_machine(saved: &str, running: &str) -> String {
    format!(
        "this is a saved state of a {saved}; the running machine is a {running}. \
         Start a configuration of the state's model first, then load it."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_state_says_why() {
        let magic = b"QD700SV2";
        assert_eq!(strip_magic(b"QD700SV2rest", magic), Ok(&b"rest"[..]));
        let old = strip_magic(b"QD700SV1rest", magic).unwrap_err();
        assert!(
            old.contains("another version") && old.contains("format 1"),
            "{old}"
        );
        assert!(old.contains("reads format 2"), "{old}");
        let other = strip_magic(b"IICISAV\x02rest", magic).unwrap_err();
        assert!(
            other.contains("Macintosh II,") && other.contains("Quadra"),
            "{other}"
        );
        // The 1994 and 1995 Power Macs' version is the byte before a zero.
        for (magic, old) in [
            (b"PDM601D\0", b"PDM601C\0rest"),
            (b"PM8500D\0", b"PM8500C\0rest"),
        ] {
            let e = strip_magic(old, magic).unwrap_err();
            assert!(
                e.contains("another version")
                    && e.contains("state format 12")
                    && e.contains("reads format 13"),
                "{e}"
            );
        }
        let other = strip_magic(b"PM8500D\0rest", b"PDM601D\0").unwrap_err();
        assert!(
            other.contains("state of a Power Macintosh 8500")
                && other.contains("is a Power Macintosh 6100"),
            "{other}"
        );
        // A version byte that is not a digit is shown as a number.
        let old = strip_magic(b"MACSAVE\x00rest", b"MACSAVE\x01").unwrap_err();
        assert!(
            old.contains("format 0") && old.contains("reads format 1"),
            "{old}"
        );
        // After 9 the version byte is a letter: A is format 10.
        let old = strip_magic(b"G3BEIGE9rest", b"G3BEIGEA").unwrap_err();
        assert!(
            old.contains("format 9") && old.contains("reads format 10"),
            "{old}"
        );
        assert!(strip_magic(b"GIF89a..junk", magic)
            .unwrap_err()
            .contains("not a save state"));
        assert!(strip_magic(b"QD7", magic)
            .unwrap_err()
            .contains("too short"));
    }
}
