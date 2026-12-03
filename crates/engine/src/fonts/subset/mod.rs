//! Subsetting embedded font programs: keeping only the glyphs a document
//! shows (ISO 32000-2, section 9.9.2).
//!
//! Which glyph a reader draws for a code depends on the kind of font and of
//! program, and readers differ where the standard leaves room: every glyph
//! any of the ways could give is kept. And each subsetter checks that the
//! glyphs kept are drawn as they were, or gives nothing.

mod cff;
mod truetype;
mod type1;

use std::collections::{BTreeSet, HashSet};

pub(crate) use cff::subset_cff;
pub(crate) use truetype::subset_sfnt;
pub(crate) use type1::subset_type1;

use super::embedded::type1_encoding;
use super::glyphlist::{GlyphList, glyph_to_unicode};
use super::outline::{Cff, TrueType};
use super::{BaseEncoding, Code, Font};
use crate::base::Limits;

/// A font program subset, and for a Type 1 font the lengths of its three
/// parts.
#[derive(Debug, Clone, PartialEq)]
pub struct SubsetProgram {
    pub data: Vec<u8>,
    pub lengths: Option<[usize; 3]>,
}

/// The program of fonts `uses` share, each with the codes the document
/// shows with it, with only the glyphs those codes may draw. `None` if the
/// program can't be read, isn't one these fonts can use, or nothing would be
/// left out.
pub fn subset_program(
    program: &[u8],
    uses: &[(&Font, &HashSet<Code>)],
    limits: Limits,
) -> Option<SubsetProgram> {
    let is_sfnt = program.starts_with(&[0, 1, 0, 0])
        || program.starts_with(b"true")
        || program.starts_with(b"OTTO");
    if is_sfnt {
        let sfnt = TrueType::parse(program)?;
        let cff = sfnt.cff_table().and_then(Cff::parse);
        let mut keep = BTreeSet::new();
        for (font, codes) in uses {
            for &code in codes.iter() {
                keep.extend(sfnt_glyphs(&sfnt, cff.as_ref(), font, code));
            }
        }
        let glyphs = cff.as_ref().map_or(sfnt.glyph_count(), Cff::glyph_count);
        if keep.len() + 1 >= glyphs {
            return None;
        }
        let data = subset_sfnt(program, &keep)?;
        return Some(SubsetProgram {
            data,
            lengths: None,
        });
    }
    if program.first() == Some(&1) && program.get(1) == Some(&0) {
        let cff = Cff::parse(program)?;
        let mut keep = BTreeSet::new();
        for (font, codes) in uses {
            for &code in codes.iter() {
                keep.extend(cff_glyphs(&cff, None, font, code));
            }
        }
        if keep.len() + 1 >= cff.glyph_count() {
            return None;
        }
        let data = subset_cff(program, &keep)?;
        return Some(SubsetProgram {
            data,
            lengths: None,
        });
    }
    let built_in = type1_encoding(program, limits);
    let mut keep = BTreeSet::new();
    for (font, codes) in uses {
        let Font::Simple(simple) = font else {
            return None;
        };
        for &code in codes.iter() {
            let Ok(byte) = u8::try_from(code.value) else {
                continue;
            };
            keep.extend(simple.glyph_name(byte).map(<[u8]>::to_vec));
            keep.extend(
                built_in
                    .as_ref()
                    .and_then(|encoding| encoding.glyph_name(byte))
                    .map(<[u8]>::to_vec),
            );
            keep.extend(
                BaseEncoding::Standard
                    .glyph_name(byte)
                    .map(|name| name.as_bytes().to_vec()),
            );
        }
    }
    let subset = subset_type1(program, &keep)?;
    Some(SubsetProgram {
        data: subset.data,
        lengths: Some(subset.lengths),
    })
}

// The names a code of a simple font may stand for: its encoding's, and those
// of the encodings readers fall back on.
fn names(font: &Font, byte: u8) -> Vec<&[u8]> {
    let mut names = Vec::new();
    if let Font::Simple(simple) = font
        && let Some(name) = simple.glyph_name(byte)
    {
        names.push(name);
    }
    for encoding in [
        BaseEncoding::Standard,
        BaseEncoding::WinAnsi,
        BaseEncoding::MacRoman,
    ] {
        if let Some(name) = encoding.glyph_name(byte) {
            names.push(name.as_bytes());
        }
    }
    names
}

// The characters a code of a simple font may stand for, by its names.
fn characters(font: &Font, byte: u8) -> HashSet<u32> {
    names(font, byte)
        .into_iter()
        .filter_map(|name| glyph_to_unicode(name, GlyphList::Adobe))
        .filter_map(|text| text.chars().next())
        .map(u32::from)
        .collect()
}

// The glyphs a code may draw in a font whose program is TrueType or OpenType.
fn sfnt_glyphs(sfnt: &TrueType, cff: Option<&Cff>, font: &Font, code: Code) -> Vec<u16> {
    if let Some(cff) = cff {
        return cff_glyphs(cff, Some(sfnt), font, code);
    }
    let mut glyphs = Vec::new();
    match font {
        Font::Simple(_) => {
            let Ok(byte) = u8::try_from(code.value) else {
                return glyphs;
            };
            let byte32 = u32::from(byte);
            for character in characters(font, byte) {
                glyphs.extend(sfnt.maps.iter().filter_map(|map| map.glyph(character)));
            }
            for name in names(font, byte) {
                glyphs.extend(sfnt.glyph_by_name(name));
            }
            for map in &sfnt.maps {
                for base in [0, 0xF000, 0xF100, 0xF200] {
                    glyphs.extend(map.glyph(base + byte32));
                }
            }
            glyphs.push(u16::from(byte));
        }
        Font::Composite(composite) => {
            let Some(cid) = composite.cid(code) else {
                return glyphs;
            };
            if let Some(map) = font.render_program().and_then(|p| p.cid_to_gid.as_ref())
                && let Some(&gid) = map.get(cid as usize)
            {
                glyphs.push(gid);
            }
            glyphs.extend(u16::try_from(cid).ok());
        }
    }
    glyphs
}

// The glyphs a code may draw in a font whose program is CFF, bare or in an
// OpenType font.
fn cff_glyphs(cff: &Cff, sfnt: Option<&TrueType>, font: &Font, code: Code) -> Vec<u16> {
    let mut glyphs = Vec::new();
    match font {
        Font::Simple(_) => {
            let Ok(byte) = u8::try_from(code.value) else {
                return glyphs;
            };
            for name in names(font, byte) {
                glyphs.extend(cff.glyph_by_name(name));
            }
            glyphs.extend(cff.builtin_glyph(byte));
            if let Some(sfnt) = sfnt {
                let byte32 = u32::from(byte);
                for character in characters(font, byte) {
                    glyphs.extend(sfnt.maps.iter().filter_map(|map| map.glyph(character)));
                }
                for map in &sfnt.maps {
                    for base in [0, 0xF000, 0xF100, 0xF200] {
                        glyphs.extend(map.glyph(base + byte32));
                    }
                }
            }
            glyphs.push(u16::from(byte));
        }
        Font::Composite(composite) => {
            let Some(cid) = composite.cid(code).and_then(|cid| u16::try_from(cid).ok()) else {
                return glyphs;
            };
            if cff.is_cid {
                glyphs.extend(cff.glyph_by_cid(cid));
            }
            glyphs.push(cid);
        }
    }
    glyphs
}
