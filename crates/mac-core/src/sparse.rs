//! Sparse disk images: a multi-gigabyte volume that only takes host space for
//! the chunks that were written.
//!
//! The format is the same on every host (no reliance on file-system sparse
//! files, so it behaves alike on NTFS, ext4, btrfs, XFS, APFS and FAT):
//!
//! ```text
//! offset 0      "MCSPARSE" | version u32 (1) | block size u32 (512)
//!               | size u64 (bytes, a multiple of 512) | chunk shift u32 (20)
//! offset 4096   chunk table: one u32 per 1 MiB chunk, 0 = never written,
//!               n = the chunk is the n-th data slot (1-based)
//! data start    4096 + the table rounded up to 4096; slot n is at
//!               data start + (n - 1) * 1 MiB
//! ```
//!
//! Chunks are appended on their first non-zero write, so a freshly created
//! 2 GB image is a few KB, and reads of untouched chunks return zeros. All
//! integers are little-endian. Sizes up to 128 GB are supported (what an
//! ATA disk addressed with 28 bits holds; the table is 512 KB at the top
//! end). The limit was 4 GB until 2026-12-04; the format did not change.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"MCSPARSE";
const VERSION: u32 = 1;
const BLOCK: u32 = 512;
const CHUNK_SHIFT: u32 = 20;
const CHUNK: u64 = 1 << CHUNK_SHIFT;
const TABLE_OFF: u64 = 4096;
/// Largest image: 128 GB (2^28 blocks of 512 bytes).
pub const MAX_SIZE: u64 = 128 << 30;

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

#[derive(Debug)]
pub struct SparseImage {
    file: File,
    path: PathBuf,
    size: u64,
    table: Vec<u32>,
    data_start: u64,
    slots: u32,
}

impl SparseImage {
    /// Create an image of `size` bytes (a multiple of 512, at most 128 GB).
    pub fn create(path: &Path, size: u64) -> io::Result<SparseImage> {
        if size == 0 || !size.is_multiple_of(u64::from(BLOCK)) || size > MAX_SIZE {
            return Err(bad("size must be a multiple of 512 bytes, at most 128 GB"));
        }
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        let n = size.div_ceil(CHUNK) as usize;
        let mut head = vec![0u8; TABLE_OFF as usize];
        head[..8].copy_from_slice(MAGIC);
        head[8..12].copy_from_slice(&VERSION.to_le_bytes());
        head[12..16].copy_from_slice(&BLOCK.to_le_bytes());
        head[16..24].copy_from_slice(&size.to_le_bytes());
        head[24..28].copy_from_slice(&CHUNK_SHIFT.to_le_bytes());
        file.write_all(&head)?;
        let data_start = Self::data_start_for(n);
        file.set_len(data_start)?;
        Ok(SparseImage {
            file,
            path: path.to_path_buf(),
            size,
            table: vec![0; n],
            data_start,
            slots: 0,
        })
    }

    fn data_start_for(chunks: usize) -> u64 {
        (TABLE_OFF + 4 * chunks as u64).next_multiple_of(4096)
    }

    pub fn open(path: &Path) -> io::Result<SparseImage> {
        Self::open_with(path, true)
    }

    /// Open an image to read it only: [`SparseImage::write_at`] then fails.
    /// The file is not asked for write access, so this works on a
    /// read-only file and while another program holds the file open
    /// without sharing it for writing (a copy in progress on Windows:
    /// a reader that asked for write access was refused there, and took
    /// the image for a raw disk).
    pub fn open_read_only(path: &Path) -> io::Result<SparseImage> {
        Self::open_with(path, false)
    }

    fn open_with(path: &Path, write: bool) -> io::Result<SparseImage> {
        let mut file = OpenOptions::new().read(true).write(write).open(path)?;
        let mut head = vec![0u8; TABLE_OFF as usize];
        file.read_exact(&mut head)?;
        if &head[..8] != MAGIC {
            return Err(bad("not a sparse image"));
        }
        let u32_at = |o: usize| u32::from_le_bytes(head[o..o + 4].try_into().expect("4 bytes"));
        if u32_at(8) != VERSION || u32_at(12) != BLOCK || u32_at(24) != CHUNK_SHIFT {
            return Err(bad("unsupported sparse image version"));
        }
        let size = u64::from_le_bytes(head[16..24].try_into().expect("8 bytes"));
        if size == 0 || size > MAX_SIZE || !size.is_multiple_of(u64::from(BLOCK)) {
            return Err(bad("bad image size"));
        }
        let n = size.div_ceil(CHUNK) as usize;
        let mut raw = vec![0u8; 4 * n];
        file.read_exact(&mut raw)?;
        let table: Vec<u32> = raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        let slots = table.iter().copied().max().unwrap_or(0);
        let data_start = Self::data_start_for(n);
        let need = data_start + u64::from(slots) * CHUNK;
        if file.metadata()?.len() < need {
            return Err(bad("sparse image is truncated"));
        }
        Ok(SparseImage {
            file,
            path: path.to_path_buf(),
            size,
            table,
            data_start,
            slots,
        })
    }

    pub fn len(&self) -> u64 {
        self.size
    }

    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Bytes the image occupies on the host (header, table and the chunks
    /// written so far).
    pub fn allocated_bytes(&self) -> u64 {
        self.data_start + u64::from(self.slots) * CHUNK
    }

    /// Chunks that hold data.
    pub fn allocated_chunks(&self) -> u32 {
        self.slots
    }

    pub fn read_at(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        let mut f = &self.file;
        if off + buf.len() as u64 > self.size {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "read past the end",
            ));
        }
        let mut done = 0usize;
        while done < buf.len() {
            let pos = off + done as u64;
            let (chunk, within) = ((pos >> CHUNK_SHIFT) as usize, pos & (CHUNK - 1));
            let n = ((CHUNK - within) as usize).min(buf.len() - done);
            let slot = self.table[chunk];
            if slot == 0 {
                buf[done..done + n].fill(0);
            } else {
                let at = self.data_start + u64::from(slot - 1) * CHUNK + within;
                f.seek(SeekFrom::Start(at))?;
                f.read_exact(&mut buf[done..done + n])?;
            }
            done += n;
        }
        Ok(())
    }

    pub fn write_at(&mut self, off: u64, data: &[u8]) -> io::Result<()> {
        if off + data.len() as u64 > self.size {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "write past the end",
            ));
        }
        let mut done = 0usize;
        while done < data.len() {
            let pos = off + done as u64;
            let (chunk, within) = ((pos >> CHUNK_SHIFT) as usize, pos & (CHUNK - 1));
            let n = ((CHUNK - within) as usize).min(data.len() - done);
            let part = &data[done..done + n];
            let mut slot = self.table[chunk];
            if slot == 0 {
                if part.iter().all(|&b| b == 0) {
                    done += n;
                    continue; // zeros into a never-written chunk: nothing to store
                }
                self.slots += 1;
                slot = self.slots;
                self.table[chunk] = slot;
                // Extend the file by a whole zeroed chunk, then record it.
                self.file
                    .set_len(self.data_start + u64::from(slot) * CHUNK)?;
                self.file
                    .seek(SeekFrom::Start(TABLE_OFF + 4 * chunk as u64))?;
                self.file.write_all(&slot.to_le_bytes())?;
            }
            let at = self.data_start + u64::from(slot - 1) * CHUNK + within;
            self.file.seek(SeekFrom::Start(at))?;
            self.file.write_all(part)?;
            done += n;
        }
        Ok(())
    }

    /// Forget all data (the whole disk reads as zeros again).
    pub fn zero_all(&mut self) -> io::Result<()> {
        self.table.fill(0);
        self.slots = 0;
        self.file.seek(SeekFrom::Start(TABLE_OFF))?;
        self.file.write_all(&vec![0u8; 4 * self.table.len()])?;
        self.file.set_len(self.data_start)
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.file.flush()?;
        self.file.sync_data()
    }

    /// Another handle on the same file (an independent seek position).
    pub fn try_clone(&self) -> io::Result<SparseImage> {
        Ok(SparseImage {
            file: self.file.try_clone()?,
            path: self.path.clone(),
            size: self.size,
            table: self.table.clone(),
            data_start: self.data_start,
            slots: self.slots,
        })
    }
}

/// Whether the file at `path` starts with the sparse-image magic.
pub fn is_sparse_file(path: &Path) -> bool {
    let mut magic = [0u8; 8];
    File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && &magic == MAGIC
}

/// What [`convert_raw`] made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Converted {
    /// The disk's size in bytes (the source file's).
    pub size: u64,
    /// 1 MiB chunks in the disk, and how many held data and were stored.
    pub chunks: u64,
    pub stored: u64,
    /// The sparse file's size on the host.
    pub file_bytes: u64,
}

/// Copy the flat disk image at `src` into a new sparse image at `dst`, one
/// 1 MiB chunk at a time: chunks that are all zeros are left out, every
/// other byte (partition map, drivers, volumes of any kind) is copied as it
/// is, so the sparse disk reads back exactly as the source. Memory use is
/// one chunk, whatever the image's size.
///
/// `progress(done, total)` is called after each chunk with bytes read so
/// far; returning `false` stops the copy. The image is written to
/// `<dst>.partial` and renamed when complete, so a failed or stopped copy
/// leaves nothing at `dst` and an existing file there untouched. An
/// existing `dst` is refused unless `replace` (a save dialog confirmed it);
/// `dst` is never `src`.
/// The source must be a whole number of 512-byte blocks, at most
/// [`MAX_SIZE`]; a file that is already sparse is refused.
pub fn convert_raw(
    src: &Path,
    dst: &Path,
    replace: bool,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> io::Result<Converted> {
    if dst.exists() {
        let same = std::fs::canonicalize(dst).ok() == std::fs::canonicalize(src).ok();
        if same || !replace {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                if same {
                    "the sparse image must be a new file: the source is never overwritten".into()
                } else {
                    format!("{} already exists", dst.display())
                },
            ));
        }
    }
    if is_sparse_file(src) {
        return Err(bad("the image is sparse already"));
    }
    let mut input = File::open(src)?;
    let size = input.metadata()?.len();
    if size == 0 || !size.is_multiple_of(u64::from(BLOCK)) || size > MAX_SIZE {
        return Err(bad(
            "a disk image must be a whole number of 512-byte blocks, at most 128 GB",
        ));
    }
    let mut tmp = dst.as_os_str().to_os_string();
    tmp.push(".partial");
    let tmp = PathBuf::from(tmp);
    let result = write_converted(&mut input, size, &tmp, progress);
    match result {
        Ok(done) => {
            std::fs::rename(&tmp, dst)?;
            Ok(done)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn write_converted(
    input: &mut File,
    size: u64,
    tmp: &Path,
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> io::Result<Converted> {
    let n = size.div_ceil(CHUNK) as usize;
    let data_start = SparseImage::data_start_for(n);
    let mut out = io::BufWriter::with_capacity(
        4 << 20,
        OpenOptions::new().write(true).create_new(true).open(tmp)?,
    );
    // The header, then room for the table (written once the chunks are).
    let mut head = vec![0u8; data_start as usize];
    head[..8].copy_from_slice(MAGIC);
    head[8..12].copy_from_slice(&VERSION.to_le_bytes());
    head[12..16].copy_from_slice(&BLOCK.to_le_bytes());
    head[16..24].copy_from_slice(&size.to_le_bytes());
    head[24..28].copy_from_slice(&CHUNK_SHIFT.to_le_bytes());
    out.write_all(&head)?;
    let mut table = vec![0u32; n];
    let mut slots = 0u32;
    let mut buf = vec![0u8; CHUNK as usize];
    for (i, entry) in table.iter_mut().enumerate() {
        let at = i as u64 * CHUNK;
        let len = (size - at).min(CHUNK) as usize;
        input.read_exact(&mut buf[..len])?;
        // The last chunk's slot is a whole chunk, its tail zeros.
        buf[len..].fill(0);
        let (words, _) = buf.as_chunks::<8>();
        if words.iter().any(|w| *w != [0; 8]) {
            slots += 1;
            *entry = slots;
            out.write_all(&buf)?;
        }
        if !progress(at + len as u64, size) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"));
        }
    }
    let mut file = out.into_inner().map_err(io::IntoInnerError::into_error)?;
    file.seek(SeekFrom::Start(TABLE_OFF))?;
    let raw: Vec<u8> = table.iter().flat_map(|s| s.to_le_bytes()).collect();
    file.write_all(&raw)?;
    file.sync_all()?;
    Ok(Converted {
        size,
        chunks: n as u64,
        stored: u64::from(slots),
        file_bytes: data_start + u64::from(slots) * CHUNK,
    })
}

/// Whether the sparse image at `sparse` reads back exactly as the flat
/// image at `raw`, compared a chunk at a time.
pub fn same_as_raw(raw: &Path, sparse: &Path) -> io::Result<bool> {
    let image = SparseImage::open_read_only(sparse)?;
    let mut input = File::open(raw)?;
    let size = input.metadata()?.len();
    if size != image.len() {
        return Ok(false);
    }
    let (mut a, mut b) = (vec![0u8; CHUNK as usize], vec![0u8; CHUNK as usize]);
    let mut at = 0;
    while at < size {
        let len = (size - at).min(CHUNK) as usize;
        input.read_exact(&mut a[..len])?;
        image.read_at(at, &mut b[..len])?;
        if a[..len] != b[..len] {
            return Ok(false);
        }
        at += len as u64;
    }
    Ok(true)
}

/// Where a SCSI disk's blocks live: in memory, or in a sparse image file.
#[derive(Debug)]
pub enum DiskStore {
    Mem(Vec<u8>),
    Sparse(SparseImage),
}

#[derive(serde::Serialize, serde::Deserialize)]
enum Repr {
    Mem(Vec<u8>),
    Sparse(String),
}

impl serde::Serialize for DiskStore {
    /// A sparse disk is saved as its file's path (the blocks stay in the
    /// file, so a state of a 2 GB disk is not 2 GB).
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            DiskStore::Mem(v) => Repr::Mem(v.clone()).serialize(s),
            DiskStore::Sparse(i) => {
                Repr::Sparse(i.path().to_string_lossy().into_owned()).serialize(s)
            }
        }
    }
}

impl<'de> serde::Deserialize<'de> for DiskStore {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<DiskStore, D::Error> {
        match Repr::deserialize(d)? {
            Repr::Mem(v) => Ok(DiskStore::Mem(v)),
            Repr::Sparse(p) => SparseImage::open(Path::new(&p))
                .map(DiskStore::Sparse)
                .map_err(serde::de::Error::custom),
        }
    }
}

impl From<Vec<u8>> for DiskStore {
    fn from(v: Vec<u8>) -> DiskStore {
        DiskStore::Mem(v)
    }
}

impl DiskStore {
    pub fn len(&self) -> usize {
        match self {
            DiskStore::Mem(v) => v.len(),
            DiskStore::Sparse(s) => s.len() as usize,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `len` bytes at `off`, or `None` out of range or on an I/O error.
    pub fn read(&self, off: usize, len: usize) -> Option<Vec<u8>> {
        match self {
            DiskStore::Mem(v) => v.get(off..off.checked_add(len)?).map(<[u8]>::to_vec),
            DiskStore::Sparse(s) => {
                let mut buf = vec![0u8; len];
                s.read_at(off as u64, &mut buf).ok()?;
                Some(buf)
            }
        }
    }

    /// Write `data` at `off`; false when out of range or on an I/O error.
    pub fn write(&mut self, off: usize, data: &[u8]) -> bool {
        match self {
            DiskStore::Mem(v) => match v.get_mut(off..off + data.len()) {
                Some(dst) => {
                    dst.copy_from_slice(data);
                    true
                }
                None => false,
            },
            DiskStore::Sparse(s) => s.write_at(off as u64, data).is_ok(),
        }
    }

    /// Do the bytes at `off` equal `data`?
    pub fn matches(&self, off: usize, data: &[u8]) -> bool {
        self.read(off, data.len()).as_deref() == Some(data)
    }

    /// Erase the whole disk to zeros.
    pub fn zero(&mut self) {
        match self {
            DiskStore::Mem(v) => v.fill(0),
            DiskStore::Sparse(s) => {
                let _ = s.zero_all();
            }
        }
    }

    /// The contents, for an in-memory disk.
    pub fn as_slice(&self) -> Option<&[u8]> {
        match self {
            DiskStore::Mem(v) => Some(v),
            DiskStore::Sparse(_) => None,
        }
    }

    pub fn as_sparse(&self) -> Option<&SparseImage> {
        match self {
            DiskStore::Sparse(s) => Some(s),
            DiskStore::Mem(_) => None,
        }
    }
}

impl Clone for DiskStore {
    fn clone(&self) -> DiskStore {
        match self {
            DiskStore::Mem(v) => DiskStore::Mem(v.clone()),
            // A clone shares the file (a save state does not copy gigabytes).
            DiskStore::Sparse(s) => DiskStore::Sparse(
                s.try_clone()
                    .expect("a sparse image's file handle can be duplicated"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("mcsparse-{name}-{}.hda", std::process::id()))
    }

    #[test]
    fn a_new_2gb_image_is_tiny_and_reads_as_zeros() {
        let p = tmp("big");
        let mut s = SparseImage::create(&p, 2 << 30).unwrap();
        assert_eq!(s.len(), 2 << 30);
        assert!(s.allocated_bytes() < 64 * 1024, "{}", s.allocated_bytes());
        assert!(std::fs::metadata(&p).unwrap().len() < 64 * 1024);
        let mut b = [0xFFu8; 1024];
        s.read_at((2 << 30) - 1024, &mut b).unwrap();
        assert!(b.iter().all(|&x| x == 0));
        // Only the chunks written take space, wherever they are.
        s.write_at(1 << 30, b"hello").unwrap();
        s.write_at((2 << 30) - 3, b"end").unwrap();
        assert_eq!(s.allocated_chunks(), 2);
        assert!(std::fs::metadata(&p).unwrap().len() < 3 * 1024 * 1024);
        let mut r = [0u8; 5];
        s.read_at(1 << 30, &mut r).unwrap();
        assert_eq!(&r, b"hello");
        drop(s);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn writes_survive_a_reopen_and_span_chunk_boundaries() {
        let p = tmp("reopen");
        let mut s = SparseImage::create(&p, 8 << 20).unwrap();
        let data: Vec<u8> = (0..3000u32).map(|i| (i % 251) as u8 + 1).collect();
        let at = CHUNK - 1500; // straddles chunk 0 and 1
        s.write_at(at, &data).unwrap();
        s.write_at(5 * CHUNK + 7, &[9, 9, 9]).unwrap();
        s.flush().unwrap();
        assert_eq!(s.allocated_chunks(), 3);
        drop(s);
        let mut s = SparseImage::open(&p).unwrap();
        assert_eq!((s.len(), s.allocated_chunks()), (8 << 20, 3));
        let mut back = vec![0u8; 3000];
        s.read_at(at, &mut back).unwrap();
        assert_eq!(back, data);
        let mut z = [1u8; 4];
        s.read_at(5 * CHUNK + 6, &mut z).unwrap();
        assert_eq!(z, [0, 9, 9, 9]);
        // Overwriting inside an allocated chunk does not allocate more.
        s.write_at(at, &[0; 10]).unwrap();
        assert_eq!(s.allocated_chunks(), 3);
        // Zeros into an untouched chunk allocate nothing.
        s.write_at(2 * CHUNK, &vec![0u8; 4096]).unwrap();
        assert_eq!(s.allocated_chunks(), 3);
        s.zero_all().unwrap();
        assert_eq!(s.allocated_chunks(), 0);
        let mut b = [1u8; 8];
        s.read_at(at, &mut b).unwrap();
        assert_eq!(b, [0; 8]);
        drop(s);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn bad_sizes_and_files_are_refused() {
        let p = tmp("bad");
        assert!(SparseImage::create(&p, 1000).is_err());
        assert!(SparseImage::create(&p, 0).is_err());
        assert!(SparseImage::create(&p, MAX_SIZE + 512).is_err());
        std::fs::write(&p, vec![7u8; 5000]).unwrap();
        assert!(SparseImage::open(&p).is_err());
        let mut s = SparseImage::create(&p, 1 << 20).unwrap();
        assert!(s.read_at((1 << 20) - 2, &mut [0; 4]).is_err());
        assert!(s.write_at(1 << 20, &[1]).is_err());
        drop(s);
        // The largest image is allowed, and its table is all it takes.
        let s = SparseImage::create(&p, MAX_SIZE).unwrap();
        assert_eq!(s.allocated_chunks(), 0);
        drop(s);
        assert!(std::fs::metadata(&p).unwrap().len() < 600 * 1024);
        let _ = std::fs::remove_file(p);
    }

    /// A 128 GB image: data written past 4 GB (where a 32-bit offset would
    /// wrap) and at its very end comes back from there and nowhere else,
    /// also after the file is opened again, and takes host space for the
    /// chunks touched only.
    #[test]
    fn a_read_only_file_opens_for_reading() {
        let dir = crate::fixtures::ScratchDir::new("mcsparse-ro");
        let p = dir.join("ro.hda");
        let mut s = SparseImage::create(&p, 4 << 20).unwrap();
        s.write_at(0x1000, b"kept").unwrap();
        s.flush().unwrap();
        drop(s);
        let mut perms = std::fs::metadata(&p).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&p, perms.clone()).unwrap();
        let mut s = SparseImage::open_read_only(&p).expect("no write access needed");
        let mut buf = [0u8; 4];
        s.read_at(0x1000, &mut buf).unwrap();
        assert_eq!(&buf, b"kept");
        assert!(s.write_at(0, b"x").is_err(), "opened to read only");
        drop(s);
        // The file can be removed again.
        #[allow(clippy::permissions_set_readonly_false)]
        // undoing the line above, in a test folder
        perms.set_readonly(false);
        std::fs::set_permissions(&p, perms).unwrap();
    }

    #[test]
    fn a_128_gb_image_keeps_data_beyond_4_gb() {
        let p = tmp("128gb");
        let mut s = SparseImage::create(&p, MAX_SIZE).unwrap();
        assert_eq!(s.len(), 128 << 30);
        let far = (100u64 << 30) + 12_345 * 512;
        let last = MAX_SIZE - 512;
        s.write_at(far, &[0xA5; 1024]).unwrap();
        s.write_at(last, &[0x5A; 512]).unwrap();
        // The same offset modulo 4 GB, near the start, is untouched.
        s.write_at(far & 0xFFFF_FFFF, &[0x11; 512]).unwrap();
        s.flush().unwrap();
        assert_eq!(s.allocated_chunks(), 3);
        drop(s);
        let s = SparseImage::open(&p).unwrap();
        assert_eq!(s.len(), MAX_SIZE);
        let mut buf = [0u8; 1024];
        s.read_at(far, &mut buf).unwrap();
        assert_eq!(buf, [0xA5; 1024]);
        s.read_at(far & 0xFFFF_FFFF, &mut buf[..512]).unwrap();
        assert_eq!(buf[..512], [0x11; 512]);
        s.read_at(last, &mut buf[..512]).unwrap();
        assert_eq!(buf[..512], [0x5A; 512]);
        s.read_at(64 << 30, &mut buf).unwrap();
        assert_eq!(buf, [0; 1024]);
        assert!(s.read_at(MAX_SIZE, &mut buf[..1]).is_err());
        // Three chunks of 1 MB and the table: about 3.5 MB on the host.
        assert!(std::fs::metadata(&p).unwrap().len() < 4 << 20);
        drop(s);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn a_disk_store_behaves_the_same_in_memory_and_on_disk() {
        let p = tmp("store");
        let mut stores = [
            DiskStore::Mem(vec![0; 4 << 20]),
            DiskStore::Sparse(SparseImage::create(&p, 4 << 20).unwrap()),
        ];
        for s in &mut stores {
            assert_eq!(s.len(), 4 << 20);
            assert!(s.write(1000, b"abcdef"));
            assert_eq!(s.read(1002, 3).as_deref(), Some(&b"cde"[..]));
            assert!(s.matches(1000, b"abc"));
            assert!(!s.matches(1000, b"abd"));
            assert!(!s.write((4 << 20) - 2, b"xyz"), "past the end");
            assert!(s.read(4 << 20, 1).is_none());
            s.zero();
            assert!(s.matches(1000, &[0; 6]));
        }
        assert!(stores[0].as_slice().is_some() && stores[1].as_slice().is_none());
        drop(stores);
        let _ = std::fs::remove_file(p);
    }

    /// A partitioned HFS disk (driver, map, a volume with files, then empty
    /// space) converted to sparse reads back byte for byte, stores only the
    /// chunks that hold data, and opens as the same disk: the partition map
    /// and the volume's files, read from the sparse image in place.
    #[test]
    fn a_partitioned_hfs_disk_converts_to_sparse_byte_for_byte() {
        use crate::hfs_tree::{build_tree, TreeDir, TreeFile};
        let root = TreeDir {
            name: String::new(),
            files: vec![
                TreeFile {
                    name: "Read Me".into(),
                    file_type: *b"TEXT",
                    creator: *b"ttxt",
                    data: b"Hello from a sparse disk.".to_vec(),
                    ..TreeFile::default()
                },
                TreeFile {
                    name: "App".into(),
                    file_type: *b"APPL",
                    creator: *b"APPx",
                    data: (0..300_000u32).map(|i| (i % 251) as u8 + 1).collect(),
                    rsrc: vec![5; 4000],
                    ..TreeFile::default()
                },
            ],
            dirs: Vec::new(),
        };
        let hfs = build_tree("Converted", &root, 4 << 20, 0).unwrap();
        let mut raw = crate::hda::build_hda(&[0x4E; 2048], &hfs);
        // The rest of a 40 MB disk is never written: zeros.
        raw.resize(40 << 20, 0);
        // A lone byte near the end, in a chunk of its own.
        raw[(39 << 20) + 12_345] = 0xA5;
        let src = tmp("conv-src");
        let dst = tmp("conv-dst");
        let _ = std::fs::remove_file(&dst);
        std::fs::write(&src, &raw).unwrap();
        let mut calls = 0;
        let mut last = 0;
        let c = convert_raw(&src, &dst, false, &mut |done, total| {
            calls += 1;
            assert_eq!(total, 40 << 20);
            assert!(done > last);
            last = done;
            true
        })
        .unwrap();
        assert_eq!(calls, 40);
        assert_eq!(last, 40 << 20);
        assert_eq!((c.size, c.chunks), (40 << 20, 40));
        assert!(c.stored >= 2 && c.stored <= 7, "{c:?}");
        assert_eq!(std::fs::metadata(&dst).unwrap().len(), c.file_bytes);
        assert!(c.file_bytes < 8 << 20, "{c:?}");
        assert!(is_sparse_file(&dst) && !is_sparse_file(&src));
        assert!(same_as_raw(&src, &dst).unwrap());
        // The same disk to the readers: map and volume, in place.
        let image = SparseImage::open(&dst).unwrap();
        assert_eq!(image.allocated_chunks() as u64, c.stored);
        let parts = crate::partition::list(&raw.as_slice());
        assert_eq!(crate::partition::list(&image), parts);
        assert!(parts.iter().any(|p| p.kind == "Apple_HFS"));
        let vol = crate::hfs_read::Volume::open(&image).unwrap();
        let names: Vec<&str> = vol.entries().iter().map(|e| e.name.as_str()).collect();
        assert!(
            names.contains(&"Read Me") && names.contains(&"App"),
            "{names:?}"
        );
        let app = vol.entries().iter().find(|e| e.name == "App").unwrap();
        assert_eq!(vol.read(app, true).unwrap(), vec![5; 4000]);
        drop(vol);
        drop(image);
        // Written as a disk afterwards: into a chunk that held data and
        // into one that was left out; both stay, the rest is untouched.
        let mut image = SparseImage::open(&dst).unwrap();
        image.write_at(1024, &[1, 2, 3]).unwrap();
        image.write_at(20 << 20, &[9; 600]).unwrap();
        image.flush().unwrap();
        assert_eq!(image.allocated_chunks() as u64, c.stored + 1);
        drop(image);
        let image = SparseImage::open(&dst).unwrap();
        let mut back = vec![0u8; 40 << 20];
        image.read_at(0, &mut back).unwrap();
        raw[1024..1027].copy_from_slice(&[1, 2, 3]);
        raw[(20 << 20)..(20 << 20) + 600].fill(9);
        assert!(back == raw, "the disk as written");
        drop(image);
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&dst);
    }

    /// A size that is not a whole number of chunks keeps its last partial
    /// chunk; what cannot be converted is refused and a stopped copy leaves
    /// no file behind.
    #[test]
    fn odd_sizes_refusals_and_a_stopped_copy() {
        let src = tmp("odd-src");
        let dst = tmp("odd-dst");
        let _ = std::fs::remove_file(&dst);
        let size = (3 << 20) + 512;
        let mut raw = vec![0u8; size];
        raw[size - 1] = 0x77;
        raw[100] = 1;
        std::fs::write(&src, &raw).unwrap();
        let c = convert_raw(&src, &dst, false, &mut |_, _| true).unwrap();
        assert_eq!((c.size, c.chunks, c.stored), (size as u64, 4, 2));
        assert!(same_as_raw(&src, &dst).unwrap());
        let mut last = [0u8; 2];
        SparseImage::open(&dst)
            .unwrap()
            .read_at(size as u64 - 2, &mut last)
            .unwrap();
        assert_eq!(last, [0, 0x77]);
        // The destination exists: refused, unless replacing was confirmed;
        // the source itself never.
        assert!(convert_raw(&src, &dst, false, &mut |_, _| true).is_err());
        assert!(convert_raw(&src, &dst, true, &mut |_, _| true).is_ok());
        assert!(convert_raw(&src, &src, true, &mut |_, _| true).is_err());
        // A sparse image as the source: refused.
        let again = tmp("odd-again");
        let _ = std::fs::remove_file(&again);
        assert!(convert_raw(&dst, &again, false, &mut |_, _| true).is_err());
        // Not whole blocks: refused.
        std::fs::write(&src, vec![1u8; 1000]).unwrap();
        assert!(convert_raw(&src, &again, false, &mut |_, _| true).is_err());
        assert!(!again.exists());
        // Stopped half way: nothing at the destination, no partial file.
        std::fs::write(&src, vec![3u8; 4 << 20]).unwrap();
        let err = convert_raw(&src, &again, false, &mut |done, _| done < 2 << 20).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert!(!again.exists());
        let mut partial = again.as_os_str().to_os_string();
        partial.push(".partial");
        assert!(!PathBuf::from(partial).exists());
        // A different source does not compare equal.
        assert!(!same_as_raw(&src, &dst).unwrap());
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&dst);
    }
}
