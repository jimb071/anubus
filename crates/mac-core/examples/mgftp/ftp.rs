//! A small passive-mode FTP client (std only): enough for anonymous browsing
//! and downloads from the Macintosh Garden mirror.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(30);

pub struct Ftp {
    ctl: BufReader<TcpStream>,
    peer: IpAddr,
}

/// One line of a `LIST` reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
}

fn proto(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

/// Commands are one line; refuse anything that could smuggle a second one.
fn check_arg(arg: &str) -> io::Result<()> {
    if arg.contains(['\r', '\n']) {
        return Err(proto("control characters in FTP argument"));
    }
    Ok(())
}

fn connect_stream(addr: SocketAddr) -> io::Result<TcpStream> {
    let s = TcpStream::connect_timeout(&addr, TIMEOUT)?;
    s.set_read_timeout(Some(TIMEOUT))?;
    s.set_write_timeout(Some(TIMEOUT))?;
    Ok(s)
}

impl Ftp {
    /// Connect to `host:port` and read the greeting.
    pub fn connect(host: &str) -> io::Result<Ftp> {
        let addr = host
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| proto("host did not resolve"))?;
        let stream = connect_stream(addr)?;
        let mut ftp = Ftp {
            peer: addr.ip(),
            ctl: BufReader::new(stream),
        };
        let (code, text) = ftp.reply()?;
        if code != 220 {
            return Err(proto(format!("unexpected greeting {code} {text}")));
        }
        Ok(ftp)
    }

    /// Read one (possibly multi-line) reply.
    fn reply(&mut self) -> io::Result<(u16, String)> {
        let mut text = String::new();
        let mut first_code: Option<u16> = None;
        loop {
            let mut line = String::new();
            if self.ctl.read_line(&mut line)? == 0 {
                return Err(proto("control connection closed"));
            }
            let line = line.trim_end_matches(['\r', '\n']);
            text.push_str(line);
            text.push('\n');
            let code: Option<u16> = line.get(..3).and_then(|c| c.parse().ok());
            match (first_code, code) {
                (None, Some(c)) => {
                    first_code = Some(c);
                    if line.as_bytes().get(3) != Some(&b'-') {
                        return Ok((c, text));
                    }
                }
                (Some(c), Some(d)) if c == d && line.as_bytes().get(3) == Some(&b' ') => {
                    return Ok((c, text));
                }
                (None, None) => return Err(proto(format!("malformed reply {line:?}"))),
                _ => {}
            }
        }
    }

    pub fn command(&mut self, line: &str) -> io::Result<(u16, String)> {
        check_arg(line)?;
        let w = self.ctl.get_mut();
        w.write_all(line.as_bytes())?;
        w.write_all(b"\r\n")?;
        w.flush()?;
        self.reply()
    }

    pub fn login(&mut self, user: &str, pass: &str) -> io::Result<()> {
        let (c, t) = self.command(&format!("USER {user}"))?;
        if c == 331 {
            let (c, t) = self.command(&format!("PASS {pass}"))?;
            if c != 230 {
                return Err(proto(format!("login refused: {c} {t}")));
            }
        } else if c != 230 {
            return Err(proto(format!("login refused: {c} {t}")));
        }
        let (c, t) = self.command("TYPE I")?;
        if c != 200 {
            return Err(proto(format!("TYPE I failed: {c} {t}")));
        }
        Ok(())
    }

    /// Open a passive data connection. The advertised address is ignored:
    /// the data connection always goes to the host we are already talking to.
    fn pasv(&mut self) -> io::Result<TcpStream> {
        let (c, t) = self.command("PASV")?;
        if c != 227 {
            return Err(proto(format!("PASV failed: {c} {t}")));
        }
        let inner = t
            .split_once('(')
            .and_then(|(_, r)| r.split_once(')'))
            .map(|(n, _)| n)
            .ok_or_else(|| proto("cannot parse PASV reply"))?;
        let nums: Vec<u16> = inner
            .split(',')
            .map(|n| n.trim().parse())
            .collect::<Result<_, _>>()
            .map_err(|_| proto("cannot parse PASV reply"))?;
        if nums.len() != 6 || nums.iter().any(|&n| n > 255) {
            return Err(proto("cannot parse PASV reply"));
        }
        connect_stream(SocketAddr::new(self.peer, nums[4] * 256 + nums[5]))
    }

    /// `LIST path`, parsed from the Unix `ls -l` format.
    pub fn list(&mut self, path: &str) -> io::Result<Vec<Entry>> {
        check_arg(path)?;
        let mut data = self.pasv()?;
        let (c, t) = self.command(&format!("LIST {path}"))?;
        if c != 125 && c != 150 {
            return Err(proto(format!("LIST failed: {c} {t}")));
        }
        let mut raw = Vec::new();
        data.read_to_end(&mut raw)?;
        drop(data);
        let (c, t) = self.reply()?;
        if c != 226 && c != 250 {
            return Err(proto(format!("LIST ended with {c} {t}")));
        }
        Ok(String::from_utf8_lossy(&raw)
            .lines()
            .filter_map(parse_list_line)
            .collect())
    }

    /// File size via `SIZE`, if the server supports it.
    pub fn size(&mut self, path: &str) -> io::Result<Option<u64>> {
        let (c, t) = self.command(&format!("SIZE {path}"))?;
        Ok((c == 213).then(|| t[4..].trim().parse().ok()).flatten())
    }

    /// Download `path`, refusing files larger than `max` bytes.
    pub fn retr(&mut self, path: &str, max: u64) -> io::Result<Vec<u8>> {
        check_arg(path)?;
        if let Some(n) = self.size(path)? {
            if n > max {
                return Err(proto(format!(
                    "file is {n} bytes, over the {max} byte limit"
                )));
            }
        }
        let data = self.pasv()?;
        let (c, t) = self.command(&format!("RETR {path}"))?;
        if c != 125 && c != 150 {
            return Err(proto(format!("RETR failed: {c} {t}")));
        }
        let mut raw = Vec::new();
        data.take(max + 1).read_to_end(&mut raw)?;
        if raw.len() as u64 > max {
            return Err(proto("download exceeded the size limit"));
        }
        let (c, t) = self.reply()?;
        if c != 226 && c != 250 {
            return Err(proto(format!("transfer failed: {c} {t}")));
        }
        Ok(raw)
    }

    pub fn quit(mut self) {
        let _ = self.command("QUIT");
    }
}

/// Parse `-rwxr-xr-x 1 user group 1234 Nov 30 2024 Some name.sit`.
pub fn parse_list_line(line: &str) -> Option<Entry> {
    let mut rest = line.trim_end();
    let mut fields = Vec::with_capacity(8);
    for _ in 0..8 {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace)?;
        fields.push(&rest[..end]);
        rest = &rest[end..];
    }
    let name = rest.trim_start();
    if name.is_empty() || fields[0].len() < 10 {
        return None;
    }
    Some(Entry {
        name: name.to_string(),
        size: fields[4].parse().ok()?,
        is_dir: fields[0].starts_with('d'),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unix_listing_lines() {
        let e = parse_list_line(
            "-rwxrwxrwx   1 user     group       291100 Nov 07  2023 Carmen USA Demo.sit",
        )
        .unwrap();
        assert_eq!(e.name, "Carmen USA Demo.sit");
        assert_eq!(e.size, 291_100);
        assert!(!e.is_dir);
        let d = parse_list_line("drwxr-xr-x 2 u g 4096 Jan 01 12:00 sub").unwrap();
        assert!(d.is_dir);
        assert!(parse_list_line("total 12").is_none());
    }

    #[test]
    fn refuses_command_injection() {
        assert!(check_arg("ok/path.sit").is_ok());
        assert!(check_arg("a\r\nDELE x").is_err());
    }
}
