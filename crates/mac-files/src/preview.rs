//! Reading files for display: text as the Mac wrote it (Mac Roman with CR
//! line ends) or as a host wrote it (UTF-8, CRLF or LF), and hex dumps.
//! Pictures are in [`crate::picture`], resource maps in
//! [`crate::resource`].

/// Bytes a hex dump line shows.
pub const HEX_WIDTH: usize = 16;

/// How many hex dump lines `len` bytes take.
pub fn hex_line_count(len: usize) -> usize {
    len.div_ceil(HEX_WIDTH)
}

/// Line `n` of a hex dump of `data`: the offset, sixteen bytes in hex (two
/// groups of eight) and as characters (printable ASCII, `.` otherwise).
pub fn hex_line(data: &[u8], n: usize) -> String {
    let at = n * HEX_WIDTH;
    let row = data
        .get(at..(at + HEX_WIDTH).min(data.len()))
        .unwrap_or(&[]);
    let mut s = format!("{at:08X}  ");
    for i in 0..HEX_WIDTH {
        match row.get(i) {
            Some(b) => s.push_str(&format!("{b:02X} ")),
            None => s.push_str("   "),
        }
        if i == 7 {
            s.push(' ');
        }
    }
    s.push(' ');
    s.extend(row.iter().map(|&b| {
        if (0x20..0x7F).contains(&b) {
            char::from(b)
        } else {
            '.'
        }
    }));
    s
}

/// Is a file text, by its type (`TEXT`, `ttro` read-only SimpleText) or its
/// name's extension?
pub fn is_text(name: &str, file_type: &[u8; 4]) -> bool {
    const EXT: [&str; 12] = [
        "txt", "text", "md", "html", "htm", "c", "h", "s", "a", "log", "csv", "ini",
    ];
    matches!(file_type, b"TEXT" | b"ttro")
        || name
            .rsplit_once('.')
            .is_some_and(|(_, e)| EXT.contains(&e.to_ascii_lowercase().as_str()))
        || name.eq_ignore_ascii_case("readme")
        || name.to_ascii_lowercase().starts_with("read me")
}

/// Mac text as Unicode: Mac Roman, CR (or CRLF) line ends as `\n`.
pub fn mac_text(data: &[u8]) -> String {
    let s = mac_core::hfs_read::mac_roman(data);
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// A host file's text: UTF-8 when it is valid UTF-8, else Mac Roman.
pub fn host_text(data: &[u8]) -> String {
    match std::str::from_utf8(data) {
        Ok(s) => s.replace("\r\n", "\n").replace('\r', "\n"),
        Err(_) => mac_text(data),
    }
}

/// Text cut to at most `max` bytes (at a character boundary), saying so.
pub fn limit(text: String, max: usize) -> String {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n\n[... {} more bytes not shown]",
        &text[..end],
        text.len() - end
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_and_host_text_read_well() {
        // "Café™" with CR line ends, in Mac Roman.
        assert_eq!(mac_text(b"Caf\x8E\xAA\rline 2\r\n3"), "Café™\nline 2\n3");
        assert_eq!(host_text("é\r\nx".as_bytes()), "é\nx");
        assert_eq!(host_text(b"Caf\x8E"), "Café", "not UTF-8: Mac Roman");
        assert!(
            is_text("README", b"????") && is_text("x.TXT", b"????") && is_text("Notes", b"ttro")
        );
        assert!(!is_text("Game", b"APPL"));
        assert_eq!(
            limit("abcdef".into(), 3),
            "abc\n\n[... 3 more bytes not shown]"
        );
        let data: Vec<u8> = (0x40..0x55).collect();
        assert_eq!(hex_line_count(data.len()), 2);
        assert_eq!(
            hex_line(&data, 0),
            "00000000  40 41 42 43 44 45 46 47  48 49 4A 4B 4C 4D 4E 4F  @ABCDEFGHIJKLMNO"
        );
        assert_eq!(
            hex_line(&data, 1),
            "00000010  50 51 52 53 54                                    PQRST"
        );
    }
}
