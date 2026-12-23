//! Disk image loading: raw sector images (.img/.dsk/.hda/.hfv) and
//! Disk Copy 4.2 (84-byte header, stripped automatically).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskFormat {
    Raw,
    DiskCopy42,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DiskError {
    /// Raw image whose size is not a multiple of 512 bytes.
    BadSize(usize),
    /// DC4.2 header is present but the file is shorter than it declares.
    Truncated,
}

impl std::fmt::Display for DiskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiskError::BadSize(n) => write!(f, "image size {n} is not a multiple of 512"),
            DiskError::Truncated => write!(f, "Disk Copy 4.2 image is truncated"),
        }
    }
}

impl std::error::Error for DiskError {}

#[derive(Debug)]
pub struct DiskImage {
    pub format: DiskFormat,
    /// Disk Copy volume name, if any.
    pub name: Option<String>,
    /// Plain 512-byte-sector data.
    pub data: Vec<u8>,
    /// Optional 12-byte-per-sector tag data (DC4.2 only).
    pub tags: Vec<u8>,
}

pub const DC42_HEADER_LEN: usize = 84;

fn be32(b: &[u8], at: usize) -> usize {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
}

/// DC4.2 detection: magic 0x0100 at offset 82, name length <= 63, and the
/// declared sizes fit within the file.
fn is_dc42(b: &[u8]) -> bool {
    b.len() >= DC42_HEADER_LEN && b[0] <= 63 && b[82] == 0x01 && b[83] == 0x00
}

impl DiskImage {
    /// A startup disk: its boot blocks start with `LK`, which the ROM
    /// checks before it runs them. A disk without them (a data floppy, or
    /// one just initialized: the Mac writes boot blocks only with a System
    /// Folder) is ejected by the ROM when it is in the drive at power-on.
    pub fn is_startup_disk(&self) -> bool {
        self.data.starts_with(b"LK")
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<DiskImage, DiskError> {
        if is_dc42(bytes) {
            let data_len = be32(bytes, 64);
            let tag_len = be32(bytes, 68);
            let data_end = DC42_HEADER_LEN + data_len;
            if bytes.len() < data_end + tag_len {
                return Err(DiskError::Truncated);
            }
            let name_len = usize::from(bytes[0]);
            let name = String::from_utf8_lossy(&bytes[1..=name_len]).into_owned();
            return Ok(DiskImage {
                format: DiskFormat::DiskCopy42,
                name: Some(name),
                data: bytes[DC42_HEADER_LEN..data_end].to_vec(),
                tags: bytes[data_end..data_end + tag_len].to_vec(),
            });
        }
        // A disk image kept in MacBinary (as images downloaded from Mac
        // archives are): the image is the data fork. It is never written
        // back (it is not raw), so the wrapper stays as it was.
        if let Some(mb) = crate::macbinary::decode(bytes, false) {
            if !mb.data.is_empty() && mb.rsrc.len() < mb.data.len() {
                return DiskImage::from_bytes(&mb.data);
            }
        }
        if !bytes.len().is_multiple_of(512) {
            return Err(DiskError::BadSize(bytes.len()));
        }
        Ok(DiskImage {
            format: DiskFormat::Raw,
            name: None,
            data: bytes.to_vec(),
            tags: Vec::new(),
        })
    }

    pub fn load(
        path: impl AsRef<std::path::Path>,
    ) -> Result<DiskImage, Box<dyn std::error::Error>> {
        Ok(Self::from_bytes(&std::fs::read(path)?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dc42(data: &[u8], tags: &[u8]) -> Vec<u8> {
        let mut v = vec![0u8; DC42_HEADER_LEN];
        v[0] = 4;
        v[1..5].copy_from_slice(b"Test");
        v[64..68].copy_from_slice(&(data.len() as u32).to_be_bytes());
        v[68..72].copy_from_slice(&(tags.len() as u32).to_be_bytes());
        v[80] = 3;
        v[81] = 0x24;
        v[82] = 1;
        v.extend_from_slice(data);
        v.extend_from_slice(tags);
        v
    }

    #[test]
    fn a_disk_copy_image_in_macbinary_is_its_data_fork() {
        let data: Vec<u8> = (0..409_600u32).map(|i| (i % 251) as u8).collect();
        let image = dc42(&data, &[]);
        let wrapped = crate::macbinary::encode(&crate::macbinary::MacBinary {
            name: b"System Disk.image".to_vec(),
            file_type: *b"dImg",
            creator: *b"dCpy",
            data: image,
            rsrc: vec![1; 300],
            version: 2,
            ..Default::default()
        });
        let img = DiskImage::from_bytes(&wrapped).unwrap();
        assert_eq!(img.format, DiskFormat::DiskCopy42);
        assert_eq!(img.data, data);
        assert_ne!(
            img.data.len(),
            wrapped.len(),
            "so it is never written back as raw"
        );
    }

    #[test]
    fn strips_dc42_header() {
        let data = vec![0xAB; 1024];
        let img = DiskImage::from_bytes(&dc42(&data, &[1; 24])).unwrap();
        assert_eq!(img.format, DiskFormat::DiskCopy42);
        assert_eq!(img.name.as_deref(), Some("Test"));
        assert_eq!(img.data, data);
        assert_eq!(img.tags.len(), 24);
    }

    #[test]
    fn raw_passthrough_and_errors() {
        let img = DiskImage::from_bytes(&[0u8; 1024]).unwrap();
        assert_eq!(img.format, DiskFormat::Raw);
        assert_eq!(
            DiskImage::from_bytes(&[0u8; 100]).unwrap_err(),
            DiskError::BadSize(100)
        );
        let mut t = dc42(&[0; 512], &[]);
        t.truncate(t.len() - 1);
        assert_eq!(DiskImage::from_bytes(&t).unwrap_err(), DiskError::Truncated);
    }
}
