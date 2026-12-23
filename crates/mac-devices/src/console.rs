//! Serial console output as text.

/// What a terminal would show for console output: Open Firmware's line
/// editor redraws with carriage returns and ANSI sequences (`ESC [ n C`
/// cursor right, `n D` left, `n @` insert, `n P` delete, `J`/`K` erase to the
/// end); they are applied to a line buffer. Form feed, bell and NUL are dropped.
pub fn plain_text(bytes: &[u8]) -> String {
    let mut lines: Vec<Vec<char>> = vec![Vec::new()];
    let mut col = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        let line = lines.last_mut().expect("one line at least");
        match b {
            b'\r' => col = 0,
            b'\n' => {
                lines.push(Vec::new());
                col = 0;
            }
            8 => col = col.saturating_sub(1),
            0x1B if bytes.get(i) == Some(&b'[') => {
                i += 1;
                let mut n = 0usize;
                let mut any = false;
                while let Some(d) = bytes.get(i).filter(|d| d.is_ascii_digit()) {
                    n = n * 10 + usize::from(d - b'0');
                    any = true;
                    i += 1;
                }
                let n1 = if any { n } else { 1 };
                let cmd = bytes.get(i).copied().unwrap_or(0);
                i += 1;
                match cmd {
                    b'C' => col += n1,
                    b'D' => col = col.saturating_sub(n1),
                    b'J' | b'K' => line.truncate(col),
                    b'@' => {
                        while line.len() < col {
                            line.push(' ');
                        }
                        for _ in 0..n1 {
                            line.insert(col, ' ');
                        }
                    }
                    b'P' => {
                        for _ in 0..n1 {
                            if col < line.len() {
                                line.remove(col);
                            }
                        }
                    }
                    _ => {}
                }
            }
            0x20..=0x7E => {
                while line.len() < col {
                    line.push(' ');
                }
                if col < line.len() {
                    line[col] = b as char;
                } else {
                    line.push(b as char);
                }
                col += 1;
            }
            _ => {}
        }
    }
    let text: Vec<String> = lines
        .iter()
        .map(|l| l.iter().collect::<String>().trim_end().to_string())
        .collect();
    text.join("\n")
}
