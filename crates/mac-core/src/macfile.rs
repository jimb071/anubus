//! A Macintosh file outside a volume: its Mac Roman name, Finder info,
//! dates, lock and both forks. What MacBinary, BinHex and AppleDouble carry
//! across host file systems, and what the disk manager imports and exports.

/// Finder flags (`fdFlags` / `frFlags`).
pub mod flags {
    pub const ON_DESK: u16 = 0x0001;
    /// Bits 1-3: the label (colour) number, 0-7.
    pub const LABEL_MASK: u16 = 0x000E;
    pub const SHARED: u16 = 0x0040;
    pub const NO_INITS: u16 = 0x0080;
    pub const INITED: u16 = 0x0100;
    pub const CUSTOM_ICON: u16 = 0x0400;
    pub const STATIONERY: u16 = 0x0800;
    pub const NAME_LOCKED: u16 = 0x1000;
    pub const BUNDLE: u16 = 0x2000;
    pub const INVISIBLE: u16 = 0x4000;
    pub const ALIAS: u16 = 0x8000;
}

/// A file with everything the Mac keeps about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacFile {
    /// Mac Roman.
    pub name: Vec<u8>,
    /// `FInfo`: type, creator, Finder flags, icon position, folder.
    pub finder_info: [u8; 16],
    /// `FXInfo`.
    pub ext_info: [u8; 16],
    /// Mac times (seconds since 1904); 0 when unknown.
    pub created: u32,
    pub modified: u32,
    pub backup: u32,
    /// The file is locked (catalog `filFlags` bit 0).
    pub locked: bool,
    pub data: Vec<u8>,
    pub rsrc: Vec<u8>,
}

impl MacFile {
    /// A file named `name` (Mac Roman) of `file_type` and `creator`.
    pub fn new(name: &[u8], file_type: [u8; 4], creator: [u8; 4]) -> MacFile {
        let mut f = MacFile {
            name: name.to_vec(),
            ..MacFile::default()
        };
        f.set_type(file_type);
        f.set_creator(creator);
        f
    }

    pub fn file_type(&self) -> [u8; 4] {
        self.finder_info[0..4].try_into().unwrap_or([0; 4])
    }

    pub fn creator(&self) -> [u8; 4] {
        self.finder_info[4..8].try_into().unwrap_or([0; 4])
    }

    pub fn flags(&self) -> u16 {
        u16::from_be_bytes([self.finder_info[8], self.finder_info[9]])
    }

    /// The icon's position (vertical, horizontal).
    pub fn location(&self) -> (i16, i16) {
        let f = &self.finder_info;
        (
            i16::from_be_bytes([f[10], f[11]]),
            i16::from_be_bytes([f[12], f[13]]),
        )
    }

    pub fn set_type(&mut self, t: [u8; 4]) {
        self.finder_info[0..4].copy_from_slice(&t);
    }

    pub fn set_creator(&mut self, c: [u8; 4]) {
        self.finder_info[4..8].copy_from_slice(&c);
    }

    pub fn set_flags(&mut self, f: u16) {
        self.finder_info[8..10].copy_from_slice(&f.to_be_bytes());
    }

    pub fn set_location(&mut self, (v, h): (i16, i16)) {
        self.finder_info[10..12].copy_from_slice(&v.to_be_bytes());
        self.finder_info[12..14].copy_from_slice(&h.to_be_bytes());
    }

    /// The name as Unicode.
    pub fn name_text(&self) -> String {
        crate::hfs_read::mac_roman(&self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_live_where_finfo_has_them() {
        let mut f = MacFile::new(b"Doc", *b"TEXT", *b"ttxt");
        f.set_flags(flags::INVISIBLE | flags::INITED);
        f.set_location((-3, 400));
        assert_eq!(&f.finder_info[0..10], b"TEXTttxt\x41\x00");
        assert_eq!(f.location(), (-3, 400));
        assert_eq!((f.file_type(), f.creator()), (*b"TEXT", *b"ttxt"));
    }
}
