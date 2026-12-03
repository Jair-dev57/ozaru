//! Subsetting TrueType and OpenType fonts (the OpenType specification:
//! `glyf`, `loca`, `head` and the table directory).
//!
//! The glyphs left out lose their outlines but keep their numbers, so the
//! character maps, the metrics and a PDF's `/CIDToGIDMap` stay right without
//! being written again.

use std::collections::{BTreeMap, BTreeSet};

use super::cff::subset_cff_glyphs;
use crate::fonts::outline::{Cff, TrueType};

// Tables a PDF reader never uses: layout features, kerning (the PDF gives
// the positions), device metrics and the signature, which subsetting breaks.
const DROPPED: [&[u8; 4]; 15] = [
    b"FFTM", b"DSIG", b"GSUB", b"GPOS", b"GDEF", b"BASE", b"JSTF", b"MATH", b"kern", b"morx",
    b"mort", b"feat", b"hdmx", b"LTSH", b"VDMX",
];

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// `data`, a TrueType or OpenType font, with only the glyphs of `keep`, the
/// glyphs they are made of, and glyph 0. `None` if the font can't be read,
/// is a collection, has nothing to leave out, or the glyphs kept wouldn't
/// come out the same.
///
/// Besides their outlines, the glyphs left out lose their metrics, their
/// names and their characters, which compress to almost nothing.
pub(crate) fn subset_sfnt(data: &[u8], keep: &BTreeSet<u16>) -> Option<Vec<u8>> {
    if data.get(..4)? == b"ttcf" {
        return None;
    }
    let count = usize::from(u16_at(data, 4)?);
    let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
    for i in 0..count {
        let at = 12 + 16 * i;
        let tag: [u8; 4] = data.get(at..at + 4)?.try_into().ok()?;
        let offset = u32_at(data, at + 8)? as usize;
        let length = u32_at(data, at + 12)? as usize;
        let table = data.get(offset..offset.checked_add(length)?)?;
        if !DROPPED.contains(&&tag) {
            tables.insert(tag, table.to_vec());
        }
    }
    let original = TrueType::parse(data)?;
    let glyphs = original.glyph_count();

    let kept: BTreeSet<u16> = if let Some(cff) = tables.get(b"CFF ") {
        let (subset, kept) = subset_cff_glyphs(cff, keep)?;
        tables.insert(*b"CFF ", subset);
        kept
    } else {
        let (subset, kept) = subset_glyf(&tables, keep, glyphs)?;
        // Subsets that keep the glyph numbers often leave the metrics and
        // names of every glyph: those alone are worth writing again.
        let more = metrics(&tables, &kept, glyphs)
            .is_some_and(|hmtx| Some(&hmtx) != tables.get(b"hmtx"))
            || tables
                .get(b"post")
                .and_then(|post| names(post, &kept))
                .is_some_and(|post| Some(&post) != tables.get(b"post"));
        match subset {
            Some((glyf, loca, long)) => {
                tables
                    .get_mut(b"head")?
                    .get_mut(50..52)?
                    .copy_from_slice(&u16::from(long).to_be_bytes());
                tables.insert(*b"loca", loca);
                tables.insert(*b"glyf", glyf);
            }
            None if more => {}
            None => return None,
        }
        kept
    };
    if let Some(hmtx) = metrics(&tables, &kept, glyphs) {
        tables.insert(*b"hmtx", hmtx);
    }
    if let Some(post) = tables.get(b"post").and_then(|post| names(post, &kept)) {
        tables.insert(*b"post", post);
    }
    if let Some(cmap) = tables
        .get(b"cmap")
        .and_then(|cmap| characters(cmap, &original, &kept))
    {
        tables.insert(*b"cmap", cmap);
    }

    let out = write_sfnt(data.get(..4)?, &mut tables)?;
    // The glyphs kept are drawn, and found by their characters and names, as
    // they were.
    let subset = TrueType::parse(&out)?;
    let drawn = match (original.cff_table(), subset.cff_table()) {
        // `subset_cff` compares them.
        (Some(_), Some(after)) => Cff::parse(after).is_some(),
        (None, None) => kept
            .iter()
            .all(|&gid| original.outline(gid) == subset.outline(gid)),
        _ => false,
    };
    let found = original.maps.iter().all(|map| {
        let after = subset.map(map.platform, map.encoding);
        map.codes().into_iter().all(|code| match map.glyph(code) {
            Some(gid) if kept.contains(&gid) => after.and_then(|m| m.glyph(code)) == Some(gid),
            _ => true,
        })
    }) && kept.iter().all(|&gid| {
        original
            .glyph_name(gid)
            .is_none_or(|name| subset.glyph_name(gid) == Some(name))
    });
    (drawn && found).then_some(out)
}

// The `glyf` and `loca` tables with only the glyphs of `keep` and their
// components, and whether `loca` is long, or `None` if no outline would be
// left out; and the glyphs kept. `None` if damaged.
#[allow(clippy::type_complexity)]
fn subset_glyf(
    tables: &BTreeMap<[u8; 4], Vec<u8>>,
    keep: &BTreeSet<u16>,
    glyphs: usize,
) -> Option<(Option<(Vec<u8>, Vec<u8>, bool)>, BTreeSet<u16>)> {
    let long_loca = u16_at(tables.get(b"head")?, 50)? != 0;
    let loca = tables.get(b"loca")?;
    let glyf = tables.get(b"glyf")?;
    let range = |gid: usize| -> Option<std::ops::Range<usize>> {
        let (start, end) = if long_loca {
            (
                u32_at(loca, 4 * gid)? as usize,
                u32_at(loca, 4 * gid + 4)? as usize,
            )
        } else {
            (
                usize::from(u16_at(loca, 2 * gid)?) * 2,
                usize::from(u16_at(loca, 2 * gid + 2)?) * 2,
            )
        };
        (start <= end && end <= glyf.len()).then_some(start..end)
    };
    // The glyphs kept and their components, however deep.
    let mut kept: BTreeSet<u16> = BTreeSet::new();
    let mut waiting: Vec<u16> = keep.iter().copied().collect();
    waiting.push(0);
    while let Some(gid) = waiting.pop() {
        if usize::from(gid) >= glyphs || !kept.insert(gid) {
            continue;
        }
        for part in components(&glyf[range(usize::from(gid))?]) {
            if !kept.contains(&part) {
                waiting.push(part);
            }
        }
    }
    let mut removable = false;
    for gid in 0..glyphs {
        if !kept.contains(&(gid as u16)) && !range(gid)?.is_empty() {
            removable = true;
            break;
        }
    }
    if !removable {
        return Some((None, kept));
    }
    let mut new_glyf = Vec::new();
    let mut offsets = Vec::with_capacity(glyphs + 1);
    for gid in 0..glyphs {
        offsets.push(new_glyf.len());
        if kept.contains(&(gid as u16)) {
            new_glyf.extend_from_slice(&glyf[range(gid)?]);
            while new_glyf.len() % 4 != 0 {
                new_glyf.push(0);
            }
        }
    }
    offsets.push(new_glyf.len());
    let short = new_glyf.len() <= 0x1FFFE;
    let mut new_loca = Vec::with_capacity(offsets.len() * 4);
    for offset in offsets {
        if short {
            new_loca.extend_from_slice(&((offset / 2) as u16).to_be_bytes());
        } else {
            new_loca.extend_from_slice(&(offset as u32).to_be_bytes());
        }
    }
    Some((Some((new_glyf, new_loca, !short)), kept))
}

// `hmtx` with the advance and side bearing of the glyphs not kept at zero.
// The last full entry stays: the glyphs after it take its advance.
fn metrics(
    tables: &BTreeMap<[u8; 4], Vec<u8>>,
    kept: &BTreeSet<u16>,
    glyphs: usize,
) -> Option<Vec<u8>> {
    let long = usize::from(u16_at(tables.get(b"hhea")?, 34)?);
    let mut hmtx = tables.get(b"hmtx")?.clone();
    if long == 0 || hmtx.len() < 4 * long + 2 * glyphs.saturating_sub(long) {
        return None;
    }
    for gid in 0..glyphs {
        if kept.contains(&(gid as u16)) || gid + 1 == long {
            continue;
        }
        let (at, size) = if gid < long {
            (4 * gid, 4)
        } else {
            (4 * long + 2 * (gid - long), 2)
        };
        hmtx[at..at + size].fill(0);
    }
    Some(hmtx)
}

// `post` with names only for the glyphs kept: the others get `.notdef`, and
// the names nothing uses any more are left out. Only format 2 has names of
// its own.
fn names(post: &[u8], kept: &BTreeSet<u16>) -> Option<Vec<u8>> {
    if u32_at(post, 0)? != 0x0002_0000 {
        return None;
    }
    let count = usize::from(u16_at(post, 32)?);
    let indices: Vec<u16> = (0..count)
        .map(|gid| u16_at(post, 34 + 2 * gid))
        .collect::<Option<_>>()?;
    let mut strings: Vec<&[u8]> = Vec::new();
    let mut at = 34 + 2 * count;
    while at < post.len() {
        let length = usize::from(post[at]);
        strings.push(post.get(at + 1..at + 1 + length)?);
        at += 1 + length;
    }
    let mut out = post[..32].to_vec();
    out.extend_from_slice(&(count as u16).to_be_bytes());
    let mut new_strings: Vec<&[u8]> = Vec::new();
    let mut moved: BTreeMap<u16, u16> = BTreeMap::new();
    for (gid, &index) in indices.iter().enumerate() {
        let new = if !kept.contains(&(gid as u16)) {
            0
        } else if index < 258 {
            index
        } else {
            let string = *strings.get(usize::from(index - 258))?;
            *moved.entry(index).or_insert_with(|| {
                new_strings.push(string);
                (258 + new_strings.len() - 1) as u16
            })
        };
        out.extend_from_slice(&new.to_be_bytes());
    }
    for string in new_strings {
        out.push(string.len() as u8);
        out.extend_from_slice(string);
    }
    Some(out)
}

// `cmap` with only the characters of the glyphs kept, each subtable in
// format 4, or 12 for characters past the first 65 536. `None` if the
// engine doesn't read every subtable of the font.
fn characters(cmap: &[u8], font: &TrueType, kept: &BTreeSet<u16>) -> Option<Vec<u8>> {
    if usize::from(u16_at(cmap, 2)?) != font.maps.len() {
        return None;
    }
    let mut subtables = Vec::new();
    for map in &font.maps {
        let pairs: Vec<(u32, u16)> = map
            .codes()
            .into_iter()
            .filter_map(|code| map.glyph(code).map(|gid| (code, gid)))
            .filter(|(_, gid)| kept.contains(gid))
            .collect();
        let table = if pairs.last().is_some_and(|&(code, _)| code > 0xFFFF) {
            format_12(&pairs)
        } else {
            format_4(&pairs)?
        };
        subtables.push((map.platform, map.encoding, table));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&(subtables.len() as u16).to_be_bytes());
    let mut offset = 4 + 8 * subtables.len();
    for (platform, encoding, table) in &subtables {
        out.extend_from_slice(&platform.to_be_bytes());
        out.extend_from_slice(&encoding.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        offset += table.len();
    }
    for (_, _, table) in subtables {
        out.extend(table);
    }
    Some(out)
}

// Runs of characters whose glyphs follow one another: the first character,
// the last, and the first glyph.
fn runs(pairs: &[(u32, u16)]) -> Vec<(u32, u32, u16)> {
    let mut runs: Vec<(u32, u32, u16)> = Vec::new();
    for &(code, gid) in pairs {
        match runs.last_mut() {
            Some((first, last, glyph))
                if code == *last + 1 && u32::from(gid) == u32::from(*glyph) + (code - *first) =>
            {
                *last = code;
            }
            _ => runs.push((code, code, gid)),
        }
    }
    runs
}

fn format_4(pairs: &[(u32, u16)]) -> Option<Vec<u8>> {
    let mut segments = runs(pairs);
    segments.push((0xFFFF, 0xFFFF, 1));
    let count = segments.len();
    if count > 0x7FFF {
        return None;
    }
    let power = count.ilog2();
    let search = 2u16 << power;
    let mut out = Vec::new();
    for value in [
        4u16,
        (16 + 8 * count) as u16,
        0,
        (2 * count) as u16,
        search,
        power as u16,
        (2 * count) as u16 - search,
    ] {
        out.extend_from_slice(&value.to_be_bytes());
    }
    for &(_, last, _) in &segments {
        out.extend_from_slice(&(last as u16).to_be_bytes());
    }
    out.extend_from_slice(&0u16.to_be_bytes());
    for &(first, _, _) in &segments {
        out.extend_from_slice(&(first as u16).to_be_bytes());
    }
    for &(first, _, gid) in &segments {
        let delta = gid.wrapping_sub(first as u16);
        out.extend_from_slice(&delta.to_be_bytes());
    }
    for _ in &segments {
        out.extend_from_slice(&0u16.to_be_bytes());
    }
    Some(out)
}

fn format_12(pairs: &[(u32, u16)]) -> Vec<u8> {
    let groups = runs(pairs);
    let mut out = Vec::new();
    out.extend_from_slice(&12u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&((16 + 12 * groups.len()) as u32).to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&(groups.len() as u32).to_be_bytes());
    for (first, last, gid) in groups {
        out.extend_from_slice(&first.to_be_bytes());
        out.extend_from_slice(&last.to_be_bytes());
        out.extend_from_slice(&u32::from(gid).to_be_bytes());
    }
    out
}

// The glyphs a composite glyph is made of.
fn components(glyph: &[u8]) -> Vec<u16> {
    let mut parts = Vec::new();
    if glyph.len() < 10 || i16::from_be_bytes([glyph[0], glyph[1]]) >= 0 {
        return parts;
    }
    let mut i = 10;
    while let (Some(flags), Some(gid)) = (u16_at(glyph, i), u16_at(glyph, i + 2)) {
        parts.push(gid);
        i += 4 + if flags & 1 != 0 { 4 } else { 2 };
        i += if flags & 0x08 != 0 {
            2
        } else if flags & 0x40 != 0 {
            4
        } else if flags & 0x80 != 0 {
            8
        } else {
            0
        };
        if flags & 0x20 == 0 {
            break;
        }
    }
    parts
}

fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

// A font file of `tables`, with their checksums and the one of the file.
fn write_sfnt(version: &[u8], tables: &mut BTreeMap<[u8; 4], Vec<u8>>) -> Option<Vec<u8>> {
    if let Some(head) = tables.get_mut(b"head") {
        head.get_mut(8..12)?.copy_from_slice(&[0; 4]);
    }
    let count = tables.len();
    let power = (count.max(1)).ilog2();
    let search = 16u16 << power;
    let mut out = Vec::new();
    out.extend_from_slice(version);
    out.extend_from_slice(&(count as u16).to_be_bytes());
    out.extend_from_slice(&search.to_be_bytes());
    out.extend_from_slice(&(power as u16).to_be_bytes());
    out.extend_from_slice(&((count as u16) * 16 - search).to_be_bytes());
    let mut offset = 12 + 16 * count;
    let mut head_at = None;
    for (tag, table) in tables.iter() {
        out.extend_from_slice(tag);
        out.extend_from_slice(&checksum(table).to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(table.len() as u32).to_be_bytes());
        if tag == b"head" {
            head_at = Some(offset);
        }
        offset += table.len().next_multiple_of(4);
    }
    for table in tables.values() {
        out.extend_from_slice(table);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    if let Some(at) = head_at {
        let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
        out.get_mut(at + 8..at + 12)?
            .copy_from_slice(&adjustment.to_be_bytes());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composite_glyphs_name_their_parts() {
        // Two parts: the first with word arguments and a scale, the last with
        // byte arguments.
        let glyph = [
            0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, // header, -1 contours
            0x00, 0x29, 0, 7, 0, 1, 0, 2, 0x40, 0, // words, scale, more
            0x00, 0x00, 0, 9, 1, 2, // bytes, last
        ];
        assert_eq!(components(&glyph), vec![7, 9]);
        assert!(components(&[0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_empty());
    }

    #[test]
    fn the_file_checksum_comes_out_as_the_specification_wants() {
        let mut tables = BTreeMap::new();
        tables.insert(*b"head", vec![1u8; 54]);
        tables.insert(*b"abcd", vec![2u8; 3]);
        let out = write_sfnt(&[0, 1, 0, 0], &mut tables).unwrap();
        assert_eq!(checksum(&out), 0xB1B0_AFBA);
        assert_eq!(out.len() % 4, 0);
    }
}
