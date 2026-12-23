//! Resource forks: every resource's type, ID, name, attributes and data
//! (Inside Macintosh: More Macintosh Toolbox, "Resource Manager").
//!
//! ```text
//! header (16 bytes): data offset, map offset, data length, map length
//! data: per resource a 4-byte length, then its bytes
//! map: a copy of the header (16), handle (4), file ref (2), attributes
//!     (2), type list offset (2, from the map), name list offset (2)
//! type list: count - 1 (2), then per type: type (4), count - 1 (2),
//!     reference list offset (2, from the type list)
//! reference: ID (2), name offset (2, from the name list; $FFFF none),
//!     attributes (1), data offset (3, from the data), handle (4)
//! name list: Pascal strings
//! ```

/// One resource.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub kind: [u8; 4],
    pub id: i16,
    /// Mac Roman, if it has one.
    pub name: Option<Vec<u8>>,
    /// `resSysHeap` $40, `resPurgeable` $20, `resLocked` $10, `resProtected`
    /// $08, `resPreload` $04, `resChanged` $02.
    pub attrs: u8,
    pub data: Vec<u8>,
}

impl Resource {
    /// The type as text (Mac Roman).
    pub fn kind_text(&self) -> String {
        mac_core::hfs_read::mac_roman(&self.kind)
    }

    pub fn name_text(&self) -> String {
        self.name
            .as_ref()
            .map(|n| mac_core::hfs_read::mac_roman(n))
            .unwrap_or_default()
    }

    /// A compressed resource (System 7's, attribute bit 0 and the
    /// `$A89F6572` header): the decompressor (`dcmp` ID) and the unpacked
    /// size. Header version 8 keeps the ID at offset 14, version 9 at 12.
    pub fn compressed(&self) -> Option<(i16, u32)> {
        let d = &self.data;
        if self.attrs & 1 == 0 || d.get(0..4) != Some(&[0xA8, 0x9F, 0x65, 0x72]) {
            return None;
        }
        let size = u32::from_be_bytes(d.get(8..12)?.try_into().ok()?);
        let at = if *d.get(6)? == 8 { 14 } else { 12 };
        Some((
            i16::from_be_bytes(d.get(at..at + 2)?.try_into().ok()?),
            size,
        ))
    }

    /// The attributes as letters: System heap, Purgeable, Locked,
    /// Protected, preload (L), Changed, compressed (Z).
    pub fn attrs_text(&self) -> String {
        [
            (0x40, 'S'),
            (0x20, 'P'),
            (0x10, 'K'),
            (0x08, 'R'),
            (0x04, 'L'),
            (0x02, 'C'),
            (0x01, 'Z'),
        ]
        .iter()
        .map(|&(bit, c)| if self.attrs & bit != 0 { c } else { '-' })
        .collect()
    }
}

fn be16(b: &[u8], o: usize) -> Option<usize> {
    Some(usize::from(u16::from_be_bytes(
        b.get(o..o + 2)?.try_into().ok()?,
    )))
}

fn be32(b: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize)
}

/// Every resource of a resource fork, in map order; an empty fork has none.
pub fn parse(fork: &[u8]) -> Result<Vec<Resource>, String> {
    if fork.is_empty() {
        return Ok(Vec::new());
    }
    let bad = || "the resource fork's map is damaged".to_string();
    let data_off = be32(fork, 0).ok_or_else(bad)?;
    let map_off = be32(fork, 4).ok_or_else(bad)?;
    let map = fork.get(map_off..).ok_or_else(bad)?;
    let types_at = be16(map, 24).ok_or_else(bad)?;
    let names_at = be16(map, 26).ok_or_else(bad)?;
    let types = map.get(types_at..).ok_or_else(bad)?;
    let ntypes = (be16(types, 0).ok_or_else(bad)? + 1) & 0xFFFF;
    let mut out = Vec::new();
    for t in 0..ntypes {
        let e = 2 + 8 * t;
        let kind: [u8; 4] = types
            .get(e..e + 4)
            .ok_or_else(bad)?
            .try_into()
            .map_err(|_| bad())?;
        let count = be16(types, e + 4).ok_or_else(bad)? + 1;
        let refs = be16(types, e + 6).ok_or_else(bad)?;
        for r in 0..count {
            let at = refs + 12 * r;
            let rf = types.get(at..at + 12).ok_or_else(bad)?;
            let id = i16::from_be_bytes([rf[0], rf[1]]);
            let name_off = usize::from(u16::from_be_bytes([rf[2], rf[3]]));
            let attrs = rf[4];
            let off = (usize::from(rf[5]) << 16) | (usize::from(rf[6]) << 8) | usize::from(rf[7]);
            let len = be32(fork, data_off + off).ok_or_else(bad)?;
            let start = data_off + off + 4;
            let data = fork.get(start..start + len).ok_or_else(bad)?.to_vec();
            let name = (name_off != 0xFFFF)
                .then(|| {
                    let n = map.get(names_at + name_off..)?;
                    let l = usize::from(*n.first()?);
                    n.get(1..1 + l).map(<[u8]>::to_vec)
                })
                .flatten();
            out.push(Resource {
                kind,
                id,
                name,
                attrs,
                data,
            });
        }
    }
    Ok(out)
}

/// A resource fork holding `resources` (for tests and for writing files
/// with resources).
pub fn build(resources: &[Resource]) -> Vec<u8> {
    let mut data = Vec::new();
    let mut offsets = Vec::new();
    for r in resources {
        offsets.push(data.len());
        data.extend_from_slice(&(r.data.len() as u32).to_be_bytes());
        data.extend_from_slice(&r.data);
    }
    let mut kinds: Vec<[u8; 4]> = Vec::new();
    for r in resources {
        if !kinds.contains(&r.kind) {
            kinds.push(r.kind);
        }
    }
    let mut names = Vec::new();
    let mut refs = Vec::new();
    let mut type_list = vec![0u8; 2 + 8 * kinds.len()];
    type_list[0..2].copy_from_slice(&((kinds.len() as u16).wrapping_sub(1)).to_be_bytes());
    let refs_start = type_list.len();
    for (t, k) in kinds.iter().enumerate() {
        let mine: Vec<usize> = (0..resources.len())
            .filter(|&i| resources[i].kind == *k)
            .collect();
        let e = 2 + 8 * t;
        type_list[e..e + 4].copy_from_slice(k);
        type_list[e + 4..e + 6].copy_from_slice(&((mine.len() - 1) as u16).to_be_bytes());
        type_list[e + 6..e + 8].copy_from_slice(&((refs_start + refs.len()) as u16).to_be_bytes());
        for i in mine {
            let r = &resources[i];
            refs.extend_from_slice(&r.id.to_be_bytes());
            match &r.name {
                Some(n) => {
                    refs.extend_from_slice(&(names.len() as u16).to_be_bytes());
                    names.push(n.len() as u8);
                    names.extend_from_slice(n);
                }
                None => refs.extend_from_slice(&0xFFFFu16.to_be_bytes()),
            }
            refs.push(r.attrs);
            refs.extend_from_slice(&(offsets[i] as u32).to_be_bytes()[1..]);
            refs.extend_from_slice(&[0; 4]);
        }
    }
    let mut map = vec![0u8; 28];
    map[24..26].copy_from_slice(&28u16.to_be_bytes());
    let names_at = 28 + type_list.len() + refs.len();
    map[26..28].copy_from_slice(&(names_at as u16).to_be_bytes());
    map.extend_from_slice(&type_list);
    map.extend_from_slice(&refs);
    map.extend_from_slice(&names);
    let data_off = 256;
    let map_off = data_off + data.len();
    let mut fork = vec![0u8; data_off];
    fork[0..4].copy_from_slice(&(data_off as u32).to_be_bytes());
    fork[4..8].copy_from_slice(&(map_off as u32).to_be_bytes());
    fork[8..12].copy_from_slice(&(data.len() as u32).to_be_bytes());
    fork[12..16].copy_from_slice(&(map.len() as u32).to_be_bytes());
    map[0..16].copy_from_slice(&fork[0..16]);
    fork.extend_from_slice(&data);
    fork.extend_from_slice(&map);
    fork
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_built_fork_parses_back() {
        let res = vec![
            Resource {
                kind: *b"ICN#",
                id: 128,
                name: Some(b"App".to_vec()),
                attrs: 0x20,
                data: vec![1; 256],
            },
            Resource {
                kind: *b"STR ",
                id: -16396,
                name: None,
                attrs: 0,
                data: b"\x05Hello".to_vec(),
            },
            Resource {
                kind: *b"ICN#",
                id: 129,
                name: None,
                attrs: 0x10,
                data: vec![2; 256],
            },
        ];
        let fork = build(&res);
        let mut back = parse(&fork).unwrap();
        back.sort_by_key(|r| (r.kind, r.id));
        let mut want = res.clone();
        want.sort_by_key(|r| (r.kind, r.id));
        assert_eq!(back, want);
        assert_eq!(back[0].attrs_text(), "-P-----");
        let packed = Resource {
            kind: *b"PICT",
            id: 1,
            name: None,
            attrs: 0x21,
            data: vec![0xA8, 0x9F, 0x65, 0x72, 0, 0x12, 9, 1, 0, 0, 1, 0, 0, 2],
        };
        assert_eq!(packed.compressed(), Some((2, 256)));
        assert_eq!(back[0].compressed(), None);
        assert!(parse(&[]).unwrap().is_empty());
        assert!(parse(&[0xFF; 20]).is_err());
    }

    /// Real resource forks: TeachText on the System 6.0.8 disk.
    #[test]
    fn a_real_application_s_resources_parse() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../disks/System_6.0.8.dsk");
        let Ok(bytes) = mac_core::fixtures::read(&path) else {
            return;
        };
        let vol = mac_core::hfs_read::Volume::open(&bytes).unwrap();
        let e = vol
            .entries()
            .iter()
            .find(|e| e.name == "TeachText")
            .unwrap();
        let res = parse(&vol.read(e, true).unwrap()).unwrap();
        assert!(res.iter().any(|r| &r.kind == b"CODE"));
        assert!(res.iter().any(|r| &r.kind == b"ICN#"));
    }
}
