//! What a TrueType font says about how its glyphs sit together: kerning, the
//! space added or taken between some pairs of letters, and ligatures, one glyph
//! that stands for several letters such as `fi` (OpenType, tables `kern`, `GPOS`
//! and `GSUB`).
//!
//! Only what Latin text needs is read: pair adjustments of the advance (the
//! `kern` feature) and the standard ligatures (`liga`).

use std::collections::{HashMap, HashSet};

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn i16_at(data: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

// The most of anything one table can have, so a damaged font can't make the
// reading slow or large.
const MAX_ITEMS: usize = 200_000;

/// A set of letters that are drawn as one glyph.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Ligature {
    /// The glyphs after the first one.
    pub rest: Vec<u16>,
    /// The glyph that replaces them all.
    pub glyph: u16,
}

// How the adjustment of a pair is found.
#[derive(Debug, Clone)]
enum PairPos {
    // The second glyphs of each first one, with their adjustment.
    Pairs(HashMap<u16, HashMap<u16, i16>>),
    // The first glyphs it covers, the classes of both glyphs and the
    // adjustment of each pair of classes.
    Classes {
        covered: HashSet<u16>,
        first: HashMap<u16, u16>,
        second: HashMap<u16, u16>,
        second_count: usize,
        values: Vec<i16>,
    },
}

/// The kerning and ligatures of a font.
#[derive(Debug, Clone, Default)]
pub(crate) struct Shaping {
    // From the `GPOS` lookups of the `kern` feature, in their order.
    kerning: Vec<PairPos>,
    // From the older `kern` table, used only if `GPOS` has none.
    legacy: HashMap<(u16, u16), i16>,
    // By first glyph, in the order the font lists them.
    ligatures: HashMap<u16, Vec<Ligature>>,
}

impl Shaping {
    /// Reads the tables of a font that has them; a font without them, or with
    /// damaged ones, has no kerning and no ligatures.
    pub(crate) fn read(data: &[u8], tables: &HashMap<[u8; 4], (usize, usize)>) -> Self {
        let table = |tag: &[u8; 4]| -> Option<&[u8]> {
            let &(offset, length) = tables.get(tag)?;
            data.get(offset..offset + length)
        };
        let mut shaping = Self::default();
        if let Some(gpos) = table(b"GPOS") {
            shaping.kerning = read_kerning(gpos).unwrap_or_default();
        }
        if shaping.kerning.is_empty()
            && let Some(kern) = table(b"kern")
        {
            shaping.legacy = read_legacy(kern).unwrap_or_default();
        }
        if let Some(gsub) = table(b"GSUB") {
            shaping.ligatures = read_ligatures(gsub).unwrap_or_default();
        }
        shaping
    }

    /// Whether the font has any kerning.
    pub(crate) fn has_kerning(&self) -> bool {
        !self.kerning.is_empty() || !self.legacy.is_empty()
    }

    /// Whether the font has any ligatures.
    pub(crate) fn has_ligatures(&self) -> bool {
        !self.ligatures.is_empty()
    }

    /// The adjustment to the advance of glyph `left` when `right` follows it,
    /// in font units: negative brings them closer.
    pub(crate) fn kern(&self, left: u16, right: u16) -> i16 {
        for subtable in &self.kerning {
            match subtable {
                PairPos::Pairs(by_first) => {
                    if let Some(value) = by_first.get(&left).and_then(|m| m.get(&right)) {
                        return *value;
                    }
                }
                PairPos::Classes {
                    covered,
                    first,
                    second,
                    second_count,
                    values,
                } => {
                    if !covered.contains(&left) {
                        continue;
                    }
                    let a = usize::from(first.get(&left).copied().unwrap_or(0));
                    let b = usize::from(second.get(&right).copied().unwrap_or(0));
                    if let Some(value) = values.get(a * second_count + b)
                        && *value != 0
                    {
                        return *value;
                    }
                }
            }
        }
        self.legacy.get(&(left, right)).copied().unwrap_or(0)
    }

    /// The ligature the glyphs from `at` on make, with how many glyphs it
    /// takes, if there is one.
    pub(crate) fn ligature(&self, glyphs: &[u16], at: usize) -> Option<(u16, usize)> {
        let candidates = self.ligatures.get(glyphs.get(at)?)?;
        candidates.iter().find_map(|ligature| {
            let end = at + 1 + ligature.rest.len();
            (glyphs.get(at + 1..end)? == ligature.rest.as_slice())
                .then_some((ligature.glyph, 1 + ligature.rest.len()))
        })
    }
}

// The glyphs a coverage table lists, in order of its index.
fn coverage(table: &[u8], at: usize) -> Option<Vec<u16>> {
    let data = table.get(at..)?;
    let mut glyphs = Vec::new();
    match u16_at(data, 0)? {
        1 => {
            let count = usize::from(u16_at(data, 2)?);
            for i in 0..count.min(MAX_ITEMS) {
                glyphs.push(u16_at(data, 4 + 2 * i)?);
            }
        }
        2 => {
            let count = usize::from(u16_at(data, 2)?);
            for i in 0..count {
                let (start, end) = (u16_at(data, 4 + 6 * i)?, u16_at(data, 6 + 6 * i)?);
                if end < start || glyphs.len() + usize::from(end - start) > MAX_ITEMS {
                    return None;
                }
                glyphs.extend(start..=end);
            }
        }
        _ => return None,
    }
    Some(glyphs)
}

// The class of each glyph a class definition table lists.
fn classes(table: &[u8], at: usize) -> Option<HashMap<u16, u16>> {
    let data = table.get(at..)?;
    let mut map = HashMap::new();
    match u16_at(data, 0)? {
        1 => {
            let start = u16_at(data, 2)?;
            let count = usize::from(u16_at(data, 4)?);
            for i in 0..count.min(MAX_ITEMS) {
                map.insert(start.checked_add(i as u16)?, u16_at(data, 6 + 2 * i)?);
            }
        }
        2 => {
            let count = usize::from(u16_at(data, 2)?);
            for i in 0..count {
                let (start, end, class) = (
                    u16_at(data, 4 + 6 * i)?,
                    u16_at(data, 6 + 6 * i)?,
                    u16_at(data, 8 + 6 * i)?,
                );
                if end < start || map.len() + usize::from(end - start) > MAX_ITEMS {
                    return None;
                }
                for glyph in start..=end {
                    map.insert(glyph, class);
                }
            }
        }
        _ => return None,
    }
    Some(map)
}

// The lookups, by number, that the features tagged `tag` use.
fn lookups_of(table: &[u8], tag: &[u8; 4]) -> Option<Vec<usize>> {
    let features = usize::from(u16_at(table, 6)?);
    let count = usize::from(u16_at(table, features)?);
    let mut found = Vec::new();
    for i in 0..count {
        let record = features + 2 + 6 * i;
        if table.get(record..record + 4)? != tag {
            continue;
        }
        let feature = features + usize::from(u16_at(table, record + 4)?);
        let used = usize::from(u16_at(table, feature + 2)?);
        for j in 0..used {
            let lookup = usize::from(u16_at(table, feature + 4 + 2 * j)?);
            if !found.contains(&lookup) {
                found.push(lookup);
            }
        }
    }
    found.sort_unstable();
    Some(found)
}

// The subtables of lookup `number` of type `wanted`, looking through the
// extension subtables that hold them: where each starts.
fn subtables(table: &[u8], number: usize, wanted: u16, extension: u16) -> Option<Vec<usize>> {
    let lookups = usize::from(u16_at(table, 8)?);
    let lookup = lookups + usize::from(u16_at(table, lookups + 2 + 2 * number)?);
    let kind = u16_at(table, lookup)?;
    let count = usize::from(u16_at(table, lookup + 4)?);
    let mut found = Vec::new();
    for i in 0..count {
        let subtable = lookup + usize::from(u16_at(table, lookup + 6 + 2 * i)?);
        if kind == wanted {
            found.push(subtable);
        } else if kind == extension && u16_at(table, subtable + 2)? == wanted {
            found.push(subtable + u32_at(table, subtable + 4)? as usize);
        }
    }
    Some(found)
}

// The size in 16-bit values of a value record, and where its advance is.
fn value_layout(format: u16) -> (usize, Option<usize>) {
    let size = format.count_ones() as usize;
    let advance = (format & 0x0004 != 0).then(|| (format & 0x0003).count_ones() as usize);
    (size, advance)
}

fn read_kerning(gpos: &[u8]) -> Option<Vec<PairPos>> {
    let mut result = Vec::new();
    for lookup in lookups_of(gpos, b"kern")? {
        for at in subtables(gpos, lookup, 2, 9)? {
            if let Some(subtable) = pair_pos(gpos, at) {
                result.push(subtable);
            }
        }
    }
    Some(result)
}

fn pair_pos(table: &[u8], at: usize) -> Option<PairPos> {
    let format = u16_at(table, at)?;
    let covered = coverage(table, at + usize::from(u16_at(table, at + 2)?))?;
    let (first_format, second_format) = (u16_at(table, at + 4)?, u16_at(table, at + 6)?);
    let (first_size, first_advance) = value_layout(first_format);
    let (second_size, _) = value_layout(second_format);
    // Only a change of the advance of the first glyph is kerning.
    let first_advance = first_advance?;
    match format {
        1 => {
            let sets = usize::from(u16_at(table, at + 8)?);
            let mut pairs: HashMap<u16, HashMap<u16, i16>> = HashMap::new();
            for (index, first) in covered.iter().enumerate().take(sets) {
                let set = at + usize::from(u16_at(table, at + 10 + 2 * index)?);
                let count = usize::from(u16_at(table, set)?);
                let record = 1 + first_size + second_size;
                let entry = pairs.entry(*first).or_default();
                for i in 0..count.min(MAX_ITEMS) {
                    let base = set + 2 + 2 * i * record;
                    let second = u16_at(table, base)?;
                    let value = i16_at(table, base + 2 + 2 * first_advance)?;
                    if value != 0 {
                        entry.insert(second, value);
                    }
                }
            }
            Some(PairPos::Pairs(pairs))
        }
        2 => {
            let first = classes(table, at + usize::from(u16_at(table, at + 8)?))?;
            let second = classes(table, at + usize::from(u16_at(table, at + 10)?))?;
            let first_count = usize::from(u16_at(table, at + 12)?);
            let second_count = usize::from(u16_at(table, at + 14)?);
            if first_count * second_count > MAX_ITEMS {
                return None;
            }
            let record = first_size + second_size;
            let mut values = Vec::with_capacity(first_count * second_count);
            for a in 0..first_count {
                for b in 0..second_count {
                    let base = at + 16 + 2 * (a * second_count + b) * record;
                    values.push(i16_at(table, base + 2 * first_advance)?);
                }
            }
            Some(PairPos::Classes {
                covered: covered.into_iter().collect(),
                first,
                second,
                second_count,
                values,
            })
        }
        _ => None,
    }
}

// The kerning of the old `kern` table: format 0 subtables with horizontal pairs.
fn read_legacy(kern: &[u8]) -> Option<HashMap<(u16, u16), i16>> {
    let mut pairs = HashMap::new();
    let count = usize::from(u16_at(kern, 2)?);
    let mut at = 4;
    for _ in 0..count {
        let length = usize::from(u16_at(kern, at + 2)?);
        let coverage = u16_at(kern, at + 4)?;
        // Horizontal (bit 0) and format 0 (high byte), not a minimum table.
        if coverage & 0x0001 != 0 && coverage & 0x0002 == 0 && coverage >> 8 == 0 {
            let pair_count = usize::from(u16_at(kern, at + 6)?);
            for i in 0..pair_count.min(MAX_ITEMS) {
                let base = at + 14 + 6 * i;
                pairs.insert(
                    (u16_at(kern, base)?, u16_at(kern, base + 2)?),
                    i16_at(kern, base + 4)?,
                );
            }
        }
        if length == 0 {
            break;
        }
        at += length;
    }
    Some(pairs)
}

fn read_ligatures(gsub: &[u8]) -> Option<HashMap<u16, Vec<Ligature>>> {
    let mut found: HashMap<u16, Vec<Ligature>> = HashMap::new();
    for lookup in lookups_of(gsub, b"liga")? {
        for at in subtables(gsub, lookup, 4, 7)? {
            if u16_at(gsub, at)? != 1 {
                continue;
            }
            let covered = coverage(gsub, at + usize::from(u16_at(gsub, at + 2)?))?;
            let sets = usize::from(u16_at(gsub, at + 4)?);
            for (index, first) in covered.iter().enumerate().take(sets) {
                let set = at + usize::from(u16_at(gsub, at + 6 + 2 * index)?);
                let count = usize::from(u16_at(gsub, set)?);
                for i in 0..count.min(MAX_ITEMS) {
                    let ligature = set + usize::from(u16_at(gsub, set + 2 + 2 * i)?);
                    let glyph = u16_at(gsub, ligature)?;
                    let components = usize::from(u16_at(gsub, ligature + 2)?);
                    if components < 2 {
                        continue;
                    }
                    let mut rest = Vec::with_capacity(components - 1);
                    for j in 0..components - 1 {
                        rest.push(u16_at(gsub, ligature + 4 + 2 * j)?);
                    }
                    found
                        .entry(*first)
                        .or_default()
                        .push(Ligature { rest, glyph });
                }
            }
        }
    }
    // The longest first, as a font lists them, when two start the same way.
    for list in found.values_mut() {
        list.sort_by_key(|l| std::cmp::Reverse(l.rest.len()));
    }
    Some(found)
}
