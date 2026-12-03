//! Glyph outlines from font programs: TrueType, CFF and Type 1.

mod cff;
mod mac_names;
mod truetype;
mod type1;

pub use cff::Cff;
pub(crate) use cff::read_index;
pub(crate) use truetype::table_directory;
pub use truetype::{CharacterMap, TrueType};
pub use type1::Type1;
pub(crate) mod type1_parts {
    pub(crate) use super::type1::{EEXEC_KEY, decrypt, find, int, strip_pfb, token};
}
