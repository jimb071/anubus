//! Printer capture: the bytes the Mac sends to its serial printer port are
//! interpreted as an ImageWriter II job and saved under `prints/` as one PNG
//! per page plus the raw byte stream.

use mac_core::image::encode_gray_png;
use mac_devices::imagewriter::ImageWriter;
use std::path::{Path, PathBuf};

/// Emulated frames without a byte after which a job counts as finished
/// (two seconds).
pub const IDLE_FRAMES: u32 = 120;
/// Frames after the last byte during which the strip shows activity.
pub const ACTIVE_FRAMES: u32 = 60;

/// `YYYYMMDD-HHMMSS` (UTC) for a Unix time.
pub fn timestamp(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// Write a finished job: `<stamp>-<seq>.imagewriter` (raw stream) and one
/// `<stamp>-<seq>-p<N>.png` per page that has ink. Returns the files made.
pub fn save_job(dir: &Path, unix: u64, seq: u32, raw: &[u8]) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let stem = format!("{}-{seq:02}", timestamp(unix));
    let mut files = Vec::new();
    let path = dir.join(format!("{stem}.imagewriter"));
    std::fs::write(&path, raw)?;
    files.push(path);
    let mut iw = ImageWriter::new();
    iw.feed(raw);
    for (n, page) in iw.finish().iter().enumerate() {
        let path = dir.join(format!("{stem}-p{}.png", n + 1));
        std::fs::write(&path, encode_gray_png(page.width, page.height, &page.gray))?;
        files.push(path);
    }
    Ok(files)
}

/// Write a PostScript job: `<stamp>-ps<seq>.ps` and a `.txt` summary, and,
/// when Ghostscript is installed (`gs`, `gswin64c` or `gswin32c` on the
/// PATH), a `.pdf` of it. Returns the files made.
pub fn save_postscript(
    dir: &Path,
    unix: u64,
    seq: u32,
    ps: &[u8],
) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let stem = format!("{}-ps{seq:02}", timestamp(unix));
    let path = dir.join(format!("{stem}.ps"));
    std::fs::write(&path, ps)?;
    let mut files = vec![path.clone()];
    let txt = dir.join(format!("{stem}.txt"));
    std::fs::write(&txt, mac_devices::laserwriter::summary(ps))?;
    files.push(txt);
    let pdf = dir.join(format!("{stem}.pdf"));
    for gs in ["gswin64c", "gswin32c", "gs"] {
        let done = std::process::Command::new(gs)
            .args(["-q", "-dBATCH", "-dNOPAUSE", "-dSAFER", "-sDEVICE=pdfwrite"])
            .arg(format!("-sOutputFile={}", pdf.display()))
            .arg(&path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if done.is_ok_and(|s| s.success()) && pdf.exists() {
            files.push(pdf);
            break;
        }
    }
    Ok(files)
}

/// Collects the printer stream of one machine and finishes jobs when the
/// stream goes quiet.
#[derive(Debug)]
pub struct Printer {
    dir: PathBuf,
    raw: Vec<u8>,
    idle: u32,
    seq: u32,
    /// Bytes received in total.
    pub bytes: u64,
    /// Jobs saved.
    pub jobs: u32,
    /// The files of the last saved job.
    pub last: Vec<PathBuf>,
}

impl Printer {
    pub fn new(dir: PathBuf) -> Printer {
        Printer {
            dir,
            raw: Vec::new(),
            idle: 0,
            seq: 0,
            bytes: 0,
            jobs: 0,
            last: Vec::new(),
        }
    }

    /// Bytes from the printer port.
    pub fn feed(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        self.raw.extend_from_slice(data);
        self.bytes += data.len() as u64;
        self.idle = 0;
    }

    /// A job is being received (bytes arrived a moment ago).
    pub fn active(&self) -> bool {
        !self.raw.is_empty() && self.idle < ACTIVE_FRAMES
    }

    /// Call once per emulated frame; saves the job after a quiet spell.
    /// Returns the files when one was saved.
    pub fn tick(&mut self, unix: u64) -> Option<Vec<PathBuf>> {
        if self.raw.is_empty() {
            return None;
        }
        self.idle += 1;
        if self.idle >= IDLE_FRAMES {
            return self.finish(unix);
        }
        None
    }

    /// Save whatever has been received (at quit, or when the user asks).
    pub fn finish(&mut self, unix: u64) -> Option<Vec<PathBuf>> {
        if self.raw.is_empty() {
            return None;
        }
        let raw = std::mem::take(&mut self.raw);
        self.idle = 0;
        self.seq += 1;
        match save_job(&self.dir, unix, self.seq, &raw) {
            Ok(files) => {
                self.jobs += 1;
                self.last = files.clone();
                Some(files)
            }
            Err(e) => {
                eprintln!("cannot save the print job in {}: {e}", self.dir.display());
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("macclassic-print-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn timestamps_are_utc_dates() {
        assert_eq!(timestamp(0), "19700101-000000");
        assert_eq!(timestamp(951_782_400), "20000229-000000"); // leap day
        assert_eq!(timestamp(1_800_000_000 + 3_723), "20270115-090203");
        assert_eq!(timestamp(86_399), "19700101-235959");
    }

    #[test]
    fn a_quiet_spell_finishes_the_job_and_saves_png_and_raw() {
        let dir = scratch("job");
        let mut p = Printer::new(dir.clone());
        assert!(p.tick(0).is_none(), "nothing to save");
        p.feed(b"Hello, ");
        assert!(p.active());
        p.feed(b"world\r\n\x0c");
        let mut saved = None;
        for _ in 0..IDLE_FRAMES {
            saved = p.tick(1_800_000_000);
            if saved.is_some() {
                break;
            }
        }
        let files = saved.expect("saved after the idle time");
        assert_eq!(files.len(), 2, "raw stream and one page");
        assert!(files[0].to_string_lossy().ends_with(".imagewriter"));
        assert!(files[1].to_string_lossy().ends_with("-p1.png"));
        assert_eq!(std::fs::read(&files[0]).unwrap(), b"Hello, world\r\n\x0c");
        let png = std::fs::read(&files[1]).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!((p.jobs, p.bytes), (1, 15));
        assert!(!p.active());
        // The next job gets the next sequence number.
        p.feed(b"again");
        let more = p.finish(1_800_000_000).unwrap();
        assert!(more[0].to_string_lossy().contains("-02."), "{more:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_postscript_job_is_saved_with_a_summary() {
        let dir = scratch("ps");
        let files = save_postscript(&dir, 5, 3, b"%!PS\r%%Title: x\rshowpage\r").unwrap();
        assert!(files[0].to_string_lossy().ends_with("-ps03.ps"));
        assert!(std::fs::read_to_string(&files[1])
            .unwrap()
            .contains("title: x"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_blank_job_saves_the_raw_stream_only() {
        let dir = scratch("blank");
        let files = save_job(&dir, 5, 1, b"\x1b\x1b").unwrap();
        assert_eq!(files.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
