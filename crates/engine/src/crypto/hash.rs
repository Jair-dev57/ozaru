//! The hashes of signatures, by name.

use super::{Sha256, Sha384, Sha512, sha1};

/// A hash that signatures use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    /// The digest of the pieces of `parts`, one after another.
    pub fn digest(self, parts: &[&[u8]]) -> Vec<u8> {
        macro_rules! sha2 {
            ($kind:ty) => {{
                let mut hash = <$kind>::new();
                parts.iter().for_each(|part| hash.update(part));
                hash.finalize().to_vec()
            }};
        }
        match self {
            Self::Sha1 => sha1(parts).to_vec(),
            Self::Sha256 => sha2!(Sha256),
            Self::Sha384 => sha2!(Sha384),
            Self::Sha512 => sha2!(Sha512),
        }
    }

    /// The hash of an object identifier, written in numbers.
    pub fn from_oid(oid: &str) -> Option<Self> {
        Some(match oid {
            "1.3.14.3.2.26" => Self::Sha1,
            "2.16.840.1.101.3.4.2.1" => Self::Sha256,
            "2.16.840.1.101.3.4.2.2" => Self::Sha384,
            "2.16.840.1.101.3.4.2.3" => Self::Sha512,
            _ => return None,
        })
    }

    // The object identifier as it is encoded.
    pub(super) fn oid(self) -> &'static [u8] {
        match self {
            Self::Sha1 => &[0x2B, 0x0E, 0x03, 0x02, 0x1A],
            Self::Sha256 => &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01],
            Self::Sha384 => &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02],
            Self::Sha512 => &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03],
        }
    }
}
