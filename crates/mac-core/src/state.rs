//! Save-state file headers: every machine's state starts with eight bytes,
//! seven that name the machine and one for the layout version. A state whose
//! layout this build does not read is refused; this module says why, so the
//! user is told "an older version saved this" or "this is another machine's
//! state" rather than "not a save state".

/// The first seven bytes of each machine's state and what the machine is.
const FAMILIES: [(&[u8; 7], &str); 5] = [
    (b"MACSAVE", "Macintosh SE or Classic"),
    (b"IICISAV", "Macintosh IIci"),
    (b"QD700SV", "Macintosh Quadra 700"),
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

/// Check that `data` starts with `magic` (seven bytes of machine name and a
/// version byte) and return what follows it, or the reason it cannot be
/// loaded.
pub fn strip_magic<'a>(data: &'a [u8], magic: &[u8; 8]) -> Result<&'a [u8], String> {
    if let Some(rest) = data.strip_prefix(magic.as_slice()) {
        return Ok(rest);
    }
    let Some(head) = data.get(..8) else {
        return Err("not a save state of this emulator (the file is too short)".into());
    };
    let name = |m: &[u8]| {
        FAMILIES
            .iter()
            .find(|(f, _)| f.as_slice() == m)
            .map(|(_, n)| *n)
    };
    if head[..7] == magic[..7] {
        return Err(format!(
            "this state was saved by another version of the emulator (state format {}, \
             this version reads format {}): the layout of saved states changed, so it \
             cannot be loaded. Start the Mac from its disks instead.",
            version(head[7]),
            version(magic[7]),
        ));
    }
    if let Some(other) = name(&head[..7]) {
        let this = name(&magic[..7]).unwrap_or("this machine");
        return Err(format!(
            "this is a saved state of a {other}; the running machine is a {this}"
        ));
    }
    Err("not a save state of this emulator".into())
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
            other.contains("Macintosh IIci") && other.contains("Quadra 700"),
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
