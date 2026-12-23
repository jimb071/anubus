//! Serde helpers for byte arrays longer than the 32 elements serde's own
//! implementations cover (register files, the palette): they are stored
//! as byte strings.

use serde::{Deserialize, Deserializer, Serializer};

pub fn serialize<S: Serializer, const N: usize>(v: &[u8; N], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_bytes(v)
}

pub fn deserialize<'de, D: Deserializer<'de>, const N: usize>(d: D) -> Result<[u8; N], D::Error> {
    let v = Vec::<u8>::deserialize(d)?;
    v.try_into()
        .map_err(|_| serde::de::Error::custom("a register file of the wrong size"))
}

/// An array of zeros (for fields that are not stored).
pub fn zeros<const N: usize>() -> [u8; N] {
    [0; N]
}

/// The 256-entry palette as 768 bytes.
pub mod palette {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[[u8; 3]; 256], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bytes(v.as_flattened())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[[u8; 3]; 256], D::Error> {
        let v = Vec::<u8>::deserialize(d)?;
        if v.len() != 768 {
            return Err(serde::de::Error::custom("a palette of the wrong size"));
        }
        let mut out = [[0u8; 3]; 256];
        for (o, c) in out.iter_mut().zip(v.as_chunks::<3>().0) {
            *o = *c;
        }
        Ok(out)
    }
}
