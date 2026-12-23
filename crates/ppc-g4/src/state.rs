//! Save states: serde helpers for the machine's parts.

/// Arrays longer than the 32 elements serde's own implementations cover
/// (the OpenPIC's source registers, the PMU's parameter RAM, KeyLargo's
/// GPIO inputs), stored as sequences.
pub mod array {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer, T: Serialize, const N: usize>(
        v: &[T; N],
        s: S,
    ) -> Result<S::Ok, S::Error> {
        v.as_slice().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>, T: Deserialize<'de>, const N: usize>(
        d: D,
    ) -> Result<[T; N], D::Error> {
        Vec::<T>::deserialize(d)?
            .try_into()
            .map_err(|_| serde::de::Error::custom("an array of the wrong size"))
    }
}
