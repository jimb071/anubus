//! Macintosh Garden FTP helper.
//!
//! ```text
//! cargo run -p mac-core --example mgftp -- search <query...>
//! cargo run -p mac-core --example mgftp -- fetch <remote_path>
//! cargo run -p mac-core --example mgftp -- pack <local .sit/.hqx file>
//! ```
//!
//! Connects anonymously (`mirror` / `mirror`) to `ftp.macintosh.garden` over
//! passive FTP. `search` lists matching `.dsk`, `.img`, `.sit` and `.hqx`
//! files in `/games` and `/apps`; `fetch` downloads one into the git-ignored
//! `disks/games/` and prepares it for the emulator:
//!
//! * disk images (`.dsk`, `.img`): a Disk Copy 4.2 header is stripped,
//!   leaving a raw image for `--disk2` (or `--hda2` if larger than a floppy);
//! * archives (`.sit`, `.hqx`): expanded on the host (`mac_core::archive`)
//!   into an HFS volume holding the files with both forks, or into the disk
//!   image the archive carries. One that can't be expanded (an unsupported
//!   compression method, encryption) is packed unmodified into an HFS
//!   transfer volume instead, for StuffIt Expander inside the emulated Mac.
//!
//! Everything downloaded is untrusted data: it is only ever parsed or copied,
//! never executed, and file names are sanitised before use.

mod ftp;

use ftp::{Entry, Ftp};
use mac_core::hfs_write::{build_volume, volume_size_for, HfsFile};
use mac_core::DiskImage;
use std::path::{Path, PathBuf};

const DEFAULT_HOST: &str = "ftp.macintosh.garden:21";
const SEARCH_DIRS: [&str; 2] = ["/games", "/apps"];
const EXTENSIONS: [&str; 4] = ["dsk", "img", "sit", "hqx"];
/// Refuse downloads larger than this.
const MAX_DOWNLOAD: u64 = 256 << 20;
const MAX_RESULTS: usize = 200;
const FLOPPY_1440: usize = 1_474_560;

fn extension(name: &str) -> String {
    name.rsplit('.')
        .next()
        .unwrap_or("")
        .trim_end_matches('_')
        .to_ascii_lowercase()
}

/// Entries whose name carries every query word and a disk/archive extension.
fn matches(entries: &[Entry], query: &str) -> Vec<Entry> {
    let words: Vec<String> = query
        .split_whitespace()
        .map(|w| w.to_ascii_lowercase())
        .collect();
    entries
        .iter()
        .filter(|e| !e.is_dir && EXTENSIONS.contains(&extension(&e.name).as_str()))
        .filter(|e| {
            let hay = e.name.to_ascii_lowercase().replace(['_', '-', '.'], " ");
            words
                .iter()
                .all(|w| hay.contains(&w.replace(['_', '-', '.'], " ")))
        })
        .cloned()
        .collect()
}

/// A file name that is safe to create in the output directory.
fn sanitize(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean = clean.trim_start_matches('.').trim().to_string();
    if clean.is_empty() {
        "download".into()
    } else {
        clean
    }
}

/// A Mac file name (max 31 bytes, no colon): shorten the stem, keep the extension.
fn mac_name(name: &str) -> String {
    let name = name.replace(':', "-");
    if name.len() <= 31 {
        return name;
    }
    let ext = name.rfind('.').map_or("", |i| &name[i..]);
    let ext = if ext.len() <= 8 { ext } else { "" };
    let keep = 31 - ext.len();
    format!("{}{ext}", &name[..keep])
}

/// What `import` produced.
#[derive(Debug)]
struct Imported {
    /// Image ready for `--disk2` (floppy) or `--hda2` (hard disk volume).
    image: PathBuf,
    floppy: bool,
    note: String,
}

fn stem(name: &str) -> String {
    let s = name.rsplit_once('.').map_or(name, |(s, _)| s);
    s.replace(' ', "_")
}

fn write_image(dir: &Path, stem: &str, data: &[u8]) -> std::io::Result<(PathBuf, bool)> {
    let floppy = data.len() <= FLOPPY_1440;
    let path = dir.join(format!("{stem}.{}", if floppy { "dsk" } else { "hfv" }));
    std::fs::write(&path, data)?;
    Ok((path, floppy))
}

/// Turn a downloaded file into something the emulator can mount. The raw
/// download is kept next to the result.
fn import(name: &str, bytes: &[u8], dir: &Path) -> Result<Imported, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = sanitize(name);
    std::fs::write(dir.join(&name), bytes).map_err(|e| e.to_string())?;
    match extension(&name).as_str() {
        "dsk" | "img" => {
            let disk = DiskImage::from_bytes(bytes).map_err(|e| format!("{name}: {e}"))?;
            let stripped = disk.data.len() != bytes.len();
            let (image, floppy) =
                write_image(dir, &stem(&name), &disk.data).map_err(|e| e.to_string())?;
            Ok(Imported {
                image,
                floppy,
                note: if stripped {
                    "Disk Copy 4.2 header stripped".into()
                } else {
                    "raw disk image".into()
                },
            })
        }
        "sit" | "hqx" => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let why = match mac_core::archive::to_image(&name, bytes, now) {
                Ok(made) => {
                    let (data, note) = match &made.inner {
                        Some(inner) => (
                            DiskImage::from_bytes(&made.bytes)
                                .map_err(|e| format!("{inner}: {e}"))?
                                .data,
                            format!("expanded: the disk image \"{inner}\" it carries"),
                        ),
                        None => (
                            made.bytes.clone(),
                            format!(
                                "expanded: {} file(s) in {} folder(s), volume \"{}\"",
                                made.files, made.folders, made.volume
                            ),
                        ),
                    };
                    let (image, floppy) =
                        write_image(dir, &stem(&name), &data).map_err(|e| e.to_string())?;
                    return Ok(Imported {
                        image,
                        floppy,
                        note,
                    });
                }
                Err(e) => e,
            };
            let (file_type, creator) = if extension(&name) == "sit" {
                (*b"SIT!", *b"SIT!")
            } else {
                (*b"TEXT", *b"SITx")
            };
            let file = HfsFile {
                name: mac_name(&name),
                file_type,
                creator,
                data: bytes.to_vec(),
                rsrc: Vec::new(),
            };
            let size = volume_size_for(bytes.len());
            let vol = build_volume("Transfer", &file, size, now).map_err(|e| e.to_string())?;
            let (image, floppy) =
                write_image(dir, &stem(&name), &vol).map_err(|e| e.to_string())?;
            Ok(Imported {
                image,
                floppy,
                note: format!(
                    "not expanded ({why}); packed into a {} KB HFS transfer volume, expand it with StuffIt Expander in the emulated Mac",
                    size / 1024
                ),
            })
        }
        other => Err(format!("{name}: unsupported file type .{other}")),
    }
}

fn out_dir(args: &mut Vec<String>) -> PathBuf {
    if let Some(i) = args.iter().position(|a| a == "--out") {
        if i + 1 < args.len() {
            let dir = PathBuf::from(args.remove(i + 1));
            args.remove(i);
            return dir;
        }
    }
    // <repo>/crates/mac-core -> <repo>
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    repo.join("disks").join("games")
}

fn host(args: &mut Vec<String>) -> String {
    if let Some(i) = args.iter().position(|a| a == "--host") {
        if i + 1 < args.len() {
            let h = args.remove(i + 1);
            args.remove(i);
            return h;
        }
    }
    DEFAULT_HOST.into()
}

fn session(host: &str) -> std::io::Result<Ftp> {
    let mut ftp = Ftp::connect(host)?;
    ftp.login("mirror", "mirror")?;
    Ok(ftp)
}

fn human(n: u64) -> String {
    if n >= 1 << 20 {
        format!("{:.1} MB", n as f64 / f64::from(1 << 20))
    } else {
        format!("{:.1} KB", n as f64 / 1024.0)
    }
}

fn search(host: &str, query: &str) -> Result<Vec<(String, Entry)>, String> {
    let mut ftp = session(host).map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    for dir in SEARCH_DIRS {
        match ftp.list(dir) {
            Ok(entries) => {
                for e in matches(&entries, query) {
                    found.push((format!("{dir}/{}", e.name), e));
                }
            }
            Err(e) => eprintln!("warning: cannot list {dir}: {e}"),
        }
    }
    ftp.quit();
    Ok(found)
}

fn usage() -> ! {
    eprintln!(
        "usage: mgftp search <query...>\n       mgftp fetch <remote_path>\n       mgftp pack <local .sit/.hqx/.dsk/.img>\noptions: --out DIR (default disks/games)  --host HOST:PORT (default {DEFAULT_HOST})"
    );
    std::process::exit(2);
}

fn report(done: &Imported) {
    println!("{}  ({})", done.image.display(), done.note);
    let flag = if done.floppy { "--disk2" } else { "--hda2" };
    println!(
        "mount it with: cargo run --release -p mac-desktop -- --model classic --hda disks/System_7.0.1.hda {flag} {}",
        done.image.display()
    );
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let dir = out_dir(&mut args);
    let host = host(&mut args);
    let Some(cmd) = (!args.is_empty()).then(|| args.remove(0)) else {
        usage()
    };
    let result: Result<(), String> = match cmd.as_str() {
        "search" if !args.is_empty() => search(&host, &args.join(" ")).map(|found| {
            for (path, e) in found.iter().take(MAX_RESULTS) {
                println!("{path}  [{}]", human(e.size));
            }
            if found.len() > MAX_RESULTS {
                println!("... {} more; refine the query", found.len() - MAX_RESULTS);
            } else if found.is_empty() {
                println!("no matching .dsk/.img/.sit/.hqx files");
            }
        }),
        "fetch" if args.len() == 1 => (|| {
            // Accept `games/x.sit` as well as `/games/x.sit`.
            let remote = &format!("/{}", args[0].trim_start_matches('/'));
            let mut ftp = session(&host).map_err(|e| e.to_string())?;
            let bytes = ftp.retr(remote, MAX_DOWNLOAD).map_err(|e| e.to_string())?;
            ftp.quit();
            println!("downloaded {} ({})", remote, human(bytes.len() as u64));
            report(&import(remote, &bytes, &dir)?);
            Ok(())
        })(),
        "pack" if args.len() == 1 => (|| {
            let bytes = std::fs::read(&args[0]).map_err(|e| e.to_string())?;
            report(&import(&args[0], &bytes, &dir)?);
            Ok(())
        })(),
        _ => usage(),
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    fn dc42(data: &[u8]) -> Vec<u8> {
        let mut v = vec![0u8; 84];
        v[0] = 4;
        v[1..5].copy_from_slice(b"Test");
        v[64..68].copy_from_slice(&(data.len() as u32).to_be_bytes());
        v[82] = 1;
        v.extend_from_slice(data);
        v
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mgftp-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// A tiny anonymous FTP server on localhost: serves `files` from `/games`.
    fn fake_server(files: Vec<(&'static str, Vec<u8>)>) -> String {
        let ctl = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = ctl.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let Ok((stream, _)) = ctl.accept() else {
                return;
            };
            let mut w = stream.try_clone().unwrap();
            let mut r = BufReader::new(stream);
            let mut data_listener: Option<TcpListener> = None;
            let _ = write!(w, "220 fake\r\n");
            let mut line = String::new();
            loop {
                line.clear();
                if r.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let cmd = line.trim_end().to_string();
                let (verb, arg) = cmd.split_once(' ').unwrap_or((cmd.as_str(), ""));
                let find = |p: &str| files.iter().find(|(n, _)| format!("/games/{n}") == p);
                match verb {
                    "USER" => {
                        let _ = write!(w, "331 pass\r\n");
                    }
                    "PASS" => {
                        assert_eq!(arg, "mirror");
                        let _ = write!(w, "230 ok\r\n");
                    }
                    "TYPE" => {
                        let _ = write!(w, "200 binary\r\n");
                    }
                    "PASV" => {
                        let l = TcpListener::bind("127.0.0.1:0").unwrap();
                        let p = l.local_addr().unwrap().port();
                        // Advertise a bogus address: the client must ignore it.
                        let _ = write!(
                            w,
                            "227 Entering Passive Mode (10,9,8,7,{},{})\r\n",
                            p / 256,
                            p % 256
                        );
                        data_listener = Some(l);
                    }
                    "SIZE" => match find(arg) {
                        Some((_, d)) => {
                            let _ = write!(w, "213 {}\r\n", d.len());
                        }
                        None => {
                            let _ = write!(w, "550 no\r\n");
                        }
                    },
                    "LIST" | "RETR" => {
                        let payload: Option<Vec<u8>> = if verb == "LIST" && arg != "/games" {
                            Some(Vec::new())
                        } else if verb == "LIST" {
                            Some(
                                files
                                    .iter()
                                    .map(|(n, d)| {
                                        format!(
                                            "-rwxrwxrwx   1 user group {:>10} Nov 30  2024 {n}\r\n",
                                            d.len()
                                        )
                                    })
                                    .chain([
                                        "drwxr-xr-x 2 u g 4096 Jan 01 12:00 sub\r\n".to_string()
                                    ])
                                    .collect::<String>()
                                    .into_bytes(),
                            )
                        } else {
                            find(arg).map(|(_, d)| d.clone())
                        };
                        match (payload, data_listener.take()) {
                            (Some(p), Some(l)) => {
                                let _ = write!(w, "150 here it comes\r\n");
                                let (mut ds, _) = l.accept().unwrap();
                                ds.write_all(&p).unwrap();
                                drop(ds);
                                let _ = write!(w, "226 done\r\n");
                            }
                            _ => {
                                let _ = write!(w, "550 no such file\r\n");
                            }
                        }
                    }
                    "QUIT" => {
                        let _ = write!(w, "221 bye\r\n");
                        return;
                    }
                    _ => {
                        let _ = write!(w, "500 ?\r\n");
                    }
                }
            }
        });
        addr
    }

    #[test]
    fn query_matching_requires_all_words_and_a_disk_or_archive_extension() {
        let e = |n: &str| Entry {
            name: n.into(),
            size: 1,
            is_dir: false,
        };
        let list = [
            e("Cannon_Fodder_Demo.sit"),
            e("Cannon_Fodder.zip"),
            e("Continuum_1.0.img"),
            e("re-pete2.2.sit_.hqx"),
            e("cannon.dsk"),
        ];
        let names = |q: &str| {
            matches(&list, q)
                .into_iter()
                .map(|e| e.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names("cannon fodder"), ["Cannon_Fodder_Demo.sit"]);
        assert_eq!(names("CONTINUUM"), ["Continuum_1.0.img"]);
        assert_eq!(names("re pete"), ["re-pete2.2.sit_.hqx"]);
        assert_eq!(names("cannon").len(), 2);
    }

    #[test]
    fn names_are_sanitised() {
        assert_eq!(sanitize("/games/../../etc/passwd"), "passwd");
        assert_eq!(sanitize("..\\evil.sit"), "evil.sit");
        assert_eq!(sanitize("a<b>c.sit"), "a_b_c.sit");
        assert_eq!(sanitize("///"), "download");
        assert_eq!(mac_name("a:b.sit"), "a-b.sit");
        let long = format!("{}.sit", "x".repeat(60));
        assert_eq!(mac_name(&long).len(), 31);
        assert!(mac_name(&long).ends_with(".sit"));
    }

    #[test]
    fn disk_copy_headers_are_stripped() {
        let dir = temp_dir("dc42");
        let raw: Vec<u8> = (0..800 * 1024).map(|i| (i / 512) as u8).collect();
        let done = import("Game_dsk.img", &dc42(&raw), &dir).unwrap();
        assert!(done.floppy);
        assert_eq!(std::fs::read(&done.image).unwrap(), raw);
        assert!(done.note.contains("stripped"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An archive the host can't expand (here: not an archive at all) is
    /// packed as it is.
    #[test]
    fn archives_become_hfs_transfer_volumes() {
        let dir = temp_dir("sit");
        let sit: Vec<u8> = (0..300_000u32).map(|i| (i * 31) as u8).collect();
        let done = import("Cool Game.sit", &sit, &dir).unwrap();
        assert!(done.floppy && done.image.extension().unwrap() == "dsk");
        let vol = std::fs::read(&done.image).unwrap();
        assert!(mac_core::hda::is_bare_hfs(&vol));
        assert_eq!(vol.len(), 800 * 1024);
        assert!(done.note.contains("not expanded"), "{}", done.note);
        // The archive is stored contiguously and byte for byte.
        assert!(vol.windows(4096).any(|w| w == &sit[1000..1000 + 4096]));
        // A bigger archive spills to a hard-disk volume.
        let big = vec![7u8; 3 << 20];
        let done = import("big.hqx", &big, &dir).unwrap();
        assert!(!done.floppy && done.image.extension().unwrap() == "hfv");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsupported_types_are_rejected() {
        let dir = temp_dir("bad");
        assert!(import("virus.exe", b"MZ", &dir).is_err());
        assert!(import("odd.img", &[1, 2, 3], &dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_and_fetch_against_a_local_server() {
        let sit: Vec<u8> = (0..5000u32).map(|i| i as u8).collect();
        let addr = fake_server(vec![
            ("Dots_img.sit", sit.clone()),
            ("Other.zip", vec![0; 10]),
        ]);
        // search (one session per fake server connection)
        let found = search(&addr, "dots").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "/games/Dots_img.sit");
        assert_eq!(found[0].1.size, 5000);

        let addr = fake_server(vec![("Dots_img.sit", sit.clone())]);
        let mut ftp = session(&addr).unwrap();
        let got = ftp.retr("/games/Dots_img.sit", 1 << 20).unwrap();
        assert_eq!(got, sit);
        ftp.quit();

        // size limit
        let addr = fake_server(vec![("Dots_img.sit", sit.clone())]);
        let mut ftp = session(&addr).unwrap();
        assert!(ftp.retr("/games/Dots_img.sit", 100).is_err());

        // missing file
        let addr = fake_server(vec![("Dots_img.sit", sit)]);
        let mut ftp = session(&addr).unwrap();
        assert!(ftp.retr("/games/nope.sit", 1 << 20).is_err());
    }
}
