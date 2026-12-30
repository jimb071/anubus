//! The MFS volume writer: a whole 400K floppy in the Macintosh File System
//! of 1984, the only one the 64K ROM of the Macintosh 128K and 512K reads.
//! There are no folders. It takes the same description as the HFS writer
//! ([`crate::hfs_build`]).
//!
//! Layout (512-byte blocks), as the Mac's own Disk Initialization makes it:
//! boot blocks 0-1, the master directory block and the 12-bit allocation
//! block map in 2-3, the file directory in 4-15, then 391 allocation blocks
//! of 1 KB numbered from 2, and a copy of blocks 2-3 in the last two.

use crate::hfs_build::{BuildError, Built, Forks, Sink, VolumeSpec};
use crate::hfs_read::mac_roman;

/// The one volume size written: a 400K floppy.
pub const SIZE: u64 = 400 * 1024;

const MDB: usize = 2 * 512;
const DIR: usize = 4 * 512;
const DIR_BLOCKS: usize = 12;
const DATA: usize = 16 * 512;
const AL: usize = 1024;
const AL_COUNT: usize = 391;
const MAC_EPOCH_OFFSET: u64 = 2_082_844_800;

fn put16(v: &mut [u8], o: usize, x: u16) {
    v[o..o + 2].copy_from_slice(&x.to_be_bytes());
}

fn put32(v: &mut [u8], o: usize, x: u32) {
    v[o..o + 4].copy_from_slice(&x.to_be_bytes());
}

/// An empty volume named `name` (Mac Roman), as its bytes.
pub fn blank(name: &[u8], now_unix: u64) -> Result<Vec<u8>, BuildError> {
    let spec = VolumeSpec {
        name: name.to_vec(),
        ..VolumeSpec::default()
    };
    let mut out = Vec::new();
    build(&spec, SIZE, now_unix, &mut out, &mut |_, _, _| Ok(()))?;
    Ok(out)
}

/// Write the volume `spec` describes, `size` bytes ([`SIZE`]), through
/// `sink`. The files go into the directory in the order given, numbered
/// from 1 (MFS file numbers are the volume's own; nothing outside refers
/// to them).
pub fn build(
    spec: &VolumeSpec,
    size: u64,
    now_unix: u64,
    sink: &mut dyn Sink,
    forks: &mut Forks<'_>,
) -> Result<Built, BuildError> {
    if size != SIZE {
        return Err(BuildError::Invalid("an MFS volume is a 400K floppy".into()));
    }
    if !spec.dirs.is_empty() {
        return Err(BuildError::Invalid("an MFS volume has no folders".into()));
    }
    if spec.name.is_empty() || spec.name.len() > 27 {
        return Err(BuildError::BadName(mac_roman(&spec.name)));
    }
    let now = (now_unix + MAC_EPOCH_OFFSET) as u32;
    let or_now = |t: u32| if t == 0 { now } else { t };
    let mut img = vec![0u8; SIZE as usize];
    let boot = spec.boot_blocks.len().min(1024);
    img[..boot].copy_from_slice(&spec.boot_blocks[..boot]);

    // The map's entry for each allocation block: 0 free, 1 a fork's last
    // block, else the number of the fork's next one.
    let mut map = [0u16; AL_COUNT];
    let mut used = 0usize;
    let mut at = DIR;
    for (i, f) in spec.files.iter().enumerate() {
        if f.name.is_empty() || f.name.len() > 255 {
            return Err(BuildError::BadName(mac_roman(&f.name)));
        }
        // (first block, physical length) of the two forks.
        let mut placed = [(0u16, 0u32); 2];
        for (rsrc, len) in [(false, f.data_len), (true, f.rsrc_len)] {
            if len == 0 {
                continue;
            }
            let n = usize::try_from(len.div_ceil(AL as u64)).map_err(|_| BuildError::TooLarge)?;
            if n > AL_COUNT - used {
                return Err(BuildError::TooLarge);
            }
            for (b, v) in map.iter_mut().enumerate().skip(used).take(n) {
                *v = if b + 1 == used + n { 1 } else { b as u16 + 3 };
            }
            let start = DATA + used * AL;
            let end = start + len as usize;
            let mut pos = start;
            forks(i, rsrc, &mut |bytes| {
                let to = pos + bytes.len();
                if to > end {
                    return Err(std::io::Error::other("a fork is longer than its length"));
                }
                img[pos..to].copy_from_slice(bytes);
                pos = to;
                Ok(())
            })?;
            if pos != end {
                return Err(BuildError::Invalid(format!(
                    "\"{}\": a fork is shorter than its length",
                    mac_roman(&f.name)
                )));
            }
            placed[usize::from(rsrc)] = (used as u16 + 2, (n * AL) as u32);
            used += n;
        }
        // An entry never runs over a block's end.
        let size = 51 + f.name.len();
        if at % 512 + size > 512 {
            at = at.next_multiple_of(512);
        }
        if at + size > DIR + DIR_BLOCKS * 512 {
            return Err(BuildError::Invalid(
                "too many files for a 400K MFS disk's directory".into(),
            ));
        }
        let e = &mut img[at..at + size];
        e[0] = 0x80 | (f.cat_flags & 1);
        e[2..18].copy_from_slice(&f.finder_info);
        put32(e, 18, i as u32 + 1);
        for (o, (first, physical), len) in
            [(22, placed[0], f.data_len), (32, placed[1], f.rsrc_len)]
        {
            put16(e, o, first);
            put32(e, o + 2, len as u32);
            put32(e, o + 6, physical);
        }
        let date = |t: u32| if spec.keep_dates { t } else { or_now(t) };
        put32(e, 42, date(f.created));
        put32(e, 46, date(f.modified));
        e[50] = f.name.len() as u8;
        e[51..].copy_from_slice(&f.name);
        at = (at + size).next_multiple_of(2);
    }

    let next_id = spec.files.len() as u32 + 1;
    let m = &mut img[MDB..MDB + 1024];
    put16(m, 0, 0xD2D7);
    put32(m, 2, or_now(spec.created));
    put32(m, 6, spec.backup);
    put16(m, 10, spec.attributes);
    put16(m, 12, spec.files.len() as u16);
    put16(m, 14, (DIR / 512) as u16);
    put16(m, 16, DIR_BLOCKS as u16);
    put16(m, 18, AL_COUNT as u16);
    put32(m, 20, AL as u32);
    put32(m, 24, 8 * AL as u32); // the clump size
    put16(m, 28, (DATA / 512) as u16);
    put32(m, 30, next_id);
    put16(m, 34, (AL_COUNT - used) as u16);
    m[36] = spec.name.len() as u8;
    m[37..37 + spec.name.len()].copy_from_slice(&spec.name);
    for (i, v) in map.into_iter().enumerate() {
        let o = 64 + i * 3 / 2;
        if i % 2 == 0 {
            m[o] = (v >> 4) as u8;
            m[o + 1] |= ((v & 0xF) << 4) as u8;
        } else {
            m[o] |= (v >> 8) as u8;
            m[o + 1] = v as u8;
        }
    }
    let end = img.len();
    img.copy_within(MDB..MDB + 1024, end - 1024);
    sink.write_at(0, &img)?;
    Ok(Built {
        al_size: AL as u64,
        total_blocks: AL_COUNT as u64,
        free_blocks: (AL_COUNT - used) as u64,
        catalog_nodes: 0,
        next_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hfs_build::{DirSpec, FileSpec};
    use crate::hfs_read::{Format, Volume};

    fn file(i: usize, data: usize, rsrc: usize) -> FileSpec {
        FileSpec {
            cnid: 16 + i as u32,
            parent: 2,
            name: format!("File number {i}").into_bytes(),
            finder_info: *b"TEXTttxt\0\0\0\x64\0\x32\0\0",
            created: 1000,
            modified: 2000,
            data_len: data as u64,
            rsrc_len: rsrc as u64,
            ..FileSpec::default()
        }
    }

    fn bytes(i: usize, rsrc: bool, len: u64) -> Vec<u8> {
        (0..len as usize)
            .map(|b| (b * 7 + i * 31 + usize::from(rsrc)) as u8)
            .collect()
    }

    fn write(spec: &VolumeSpec) -> Result<(Vec<u8>, Built), BuildError> {
        let mut out = Vec::new();
        let built = build(spec, SIZE, 0, &mut out, &mut |i, rsrc, to| {
            let f = &spec.files[i];
            to(&bytes(i, rsrc, if rsrc { f.rsrc_len } else { f.data_len }))
        })?;
        Ok((out, built))
    }

    /// Enough files for several directory blocks, read back whole.
    #[test]
    fn a_volume_reads_back() {
        let sizes = [(0, 0), (1, 1024), (1025, 0), (5000, 70_000)];
        let mut spec = VolumeSpec {
            name: b"Old Disk".to_vec(),
            boot_blocks: vec![0x4C; 1024],
            ..VolumeSpec::default()
        };
        spec.files = (0..40)
            .map(|i| file(i, sizes[i % 4].0, sizes[i % 4].1 / 10))
            .collect();
        let (d, built) = write(&spec).unwrap();
        assert_eq!(d.len() as u64, SIZE);
        assert_eq!(d[1024..2048], d[d.len() - 1024..], "the spare copy");
        let v = Volume::open(&d).unwrap();
        assert_eq!((v.format, v.name.as_str()), (Format::Mfs, "Old Disk"));
        assert_eq!(v.info.boot_blocks, vec![0x4C; 1024]);
        assert_eq!(v.info.free_blocks, built.free_blocks);
        let files: Vec<_> = v.children(2).collect();
        assert_eq!(files.len(), 40);
        for e in files {
            let i = (e.id - 16) as usize;
            assert_eq!(e.raw_name, spec.files[i].name);
            assert_eq!(e.finder_info, spec.files[i].finder_info);
            assert_eq!((e.created, e.modified), (1000, 2000));
            assert_eq!(v.read(e, false).unwrap(), bytes(i, false, e.data_len));
            assert_eq!(v.read(e, true).unwrap(), bytes(i, true, e.rsrc_len));
        }
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        let with = |files: Vec<FileSpec>| VolumeSpec {
            name: b"D".to_vec(),
            files,
            ..VolumeSpec::default()
        };
        assert_eq!(
            write(&with(vec![file(0, 391 * 1024, 0)]))
                .unwrap()
                .1
                .free_blocks,
            0
        );
        assert_eq!(
            write(&with(vec![file(0, 391 * 1024, 1)])).unwrap_err(),
            BuildError::TooLarge
        );
        let many = with((0..200).map(|i| file(i, 0, 0)).collect());
        assert!(write(&many).unwrap_err().to_string().contains("too many"));
        let mut dirs = with(vec![]);
        dirs.dirs.push(DirSpec::default());
        assert!(write(&dirs).unwrap_err().to_string().contains("no folders"));
        let mut v = Vec::new();
        assert!(build(&with(vec![]), 800 * 1024, 0, &mut v, &mut |_, _, _| Ok(())).is_err());
    }
}
