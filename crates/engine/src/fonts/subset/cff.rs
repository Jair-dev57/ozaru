//! Subsetting CFF fonts (Adobe Technical Note #5176): the charstrings of the
//! glyphs left out become `endchar` and the subroutines nothing kept calls
//! become `return`, so glyph numbers, CIDs and subroutine numbers stay.

use std::collections::{BTreeSet, HashSet};

use crate::fonts::BaseEncoding;
use crate::fonts::outline::{Cff, read_index};

// Operators of the Top DICT whose operands are offsets in the font.
const CHARSET: u16 = 15;
const ENCODING: u16 = 16;
const CHARSTRINGS: u16 = 17;
const PRIVATE: u16 = 18;
const SUBRS: u16 = 19;
const CHARSTRING_TYPE: u16 = 0x0C06;
const SYNTHETIC_BASE: u16 = 0x0C14;
const FD_ARRAY: u16 = 0x0C24;
const FD_SELECT: u16 = 0x0C25;

const ENDCHAR: &[u8] = &[14];
const RETURN: &[u8] = &[11];

/// One entry of a DICT: its operator, the bytes of its operands as written,
/// and their values.
#[derive(Debug, Clone)]
struct Entry {
    operator: u16,
    raw: Vec<u8>,
    values: Vec<f64>,
}

impl Entry {
    fn integer(&self, index: usize) -> Option<usize> {
        let value = *self.values.get(index)?;
        (value >= 0.0 && value.fract() == 0.0).then_some(value as usize)
    }
}

// The entries of a DICT, with their operands as written. `None` if damaged.
fn read_entries(data: &[u8]) -> Option<Vec<Entry>> {
    let mut entries = Vec::new();
    let mut start = 0;
    let mut values = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let b0 = data[i];
        match b0 {
            0..=21 => {
                let raw = data[start..i].to_vec();
                let operator = if b0 == 12 {
                    i += 1;
                    0x0C00 + u16::from(*data.get(i)?)
                } else {
                    u16::from(b0)
                };
                i += 1;
                entries.push(Entry {
                    operator,
                    raw,
                    values: std::mem::take(&mut values),
                });
                start = i;
            }
            28 => {
                values.push(f64::from(i16::from_be_bytes(
                    data.get(i + 1..i + 3)?.try_into().ok()?,
                )));
                i += 3;
            }
            29 => {
                values.push(f64::from(i32::from_be_bytes(
                    data.get(i + 1..i + 5)?.try_into().ok()?,
                )));
                i += 5;
            }
            30 => {
                // A real: its value never matters here.
                i += 1;
                while i < data.len() {
                    let byte = data[i];
                    i += 1;
                    if byte & 0x0F == 0x0F || byte >> 4 == 0x0F {
                        break;
                    }
                }
                values.push(0.5);
            }
            32..=246 => {
                values.push(f64::from(b0) - 139.0);
                i += 1;
            }
            247..=250 => {
                let b1 = f64::from(*data.get(i + 1)?);
                values.push((f64::from(b0) - 247.0) * 256.0 + b1 + 108.0);
                i += 2;
            }
            251..=254 => {
                let b1 = f64::from(*data.get(i + 1)?);
                values.push(-(f64::from(b0) - 251.0) * 256.0 - b1 - 108.0);
                i += 2;
            }
            _ => return None,
        }
    }
    Some(entries)
}

// A DICT written out: the operands of the operators `numbers` gives values
// for as five-byte integers, the others as they were.
fn write_entries(entries: &[Entry], numbers: &dyn Fn(u16) -> Option<Vec<usize>>) -> Vec<u8> {
    let mut out = Vec::new();
    for entry in entries {
        match numbers(entry.operator) {
            Some(values) => {
                for value in values {
                    out.push(29);
                    out.extend_from_slice(&(value as i32).to_be_bytes());
                }
            }
            None => out.extend_from_slice(&entry.raw),
        }
        if entry.operator >= 0x0C00 {
            out.extend_from_slice(&[12, (entry.operator & 0xFF) as u8]);
        } else {
            out.push(entry.operator as u8);
        }
    }
    out
}

fn find(entries: &[Entry], operator: u16) -> Option<&Entry> {
    entries.iter().find(|entry| entry.operator == operator)
}

// An INDEX of `items`.
fn write_index(items: &[&[u8]]) -> Vec<u8> {
    let mut out = (items.len() as u16).to_be_bytes().to_vec();
    if items.is_empty() {
        return out;
    }
    let total: usize = items.iter().map(|item| item.len()).sum::<usize>() + 1;
    let size = match total {
        0..=0xFF => 1,
        0x100..=0xFFFF => 2,
        0x1_0000..=0xFF_FFFF => 3,
        _ => 4,
    };
    out.push(size as u8);
    let mut offset = 1usize;
    let push = |out: &mut Vec<u8>, value: usize| {
        out.extend_from_slice(&(value as u32).to_be_bytes()[4 - size..]);
    };
    push(&mut out, offset);
    for item in items {
        offset += item.len();
        push(&mut out, offset);
    }
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

// How many bytes the charset at `at` takes, for `glyphs` glyphs.
fn charset_length(data: &[u8], at: usize, glyphs: usize) -> Option<usize> {
    let format = *data.get(at)?;
    if format == 0 {
        return Some(1 + 2 * glyphs.saturating_sub(1));
    }
    let wide = match format {
        1 => false,
        2 => true,
        _ => return None,
    };
    let mut covered = 1;
    let mut i = at + 1;
    while covered < glyphs {
        let left = if wide {
            usize::from(u16::from_be_bytes(data.get(i + 2..i + 4)?.try_into().ok()?))
        } else {
            usize::from(*data.get(i + 2)?)
        };
        covered += left + 1;
        i += if wide { 4 } else { 3 };
    }
    Some(i - at)
}

// How many bytes the encoding at `at` takes, supplements included.
fn encoding_length(data: &[u8], at: usize) -> Option<usize> {
    let format = *data.get(at)?;
    let count = usize::from(*data.get(at + 1)?);
    let mut length = match format & 0x7F {
        0 => 2 + count,
        1 => 2 + 2 * count,
        _ => return None,
    };
    if format & 0x80 != 0 {
        length += 1 + 3 * usize::from(*data.get(at + length)?);
    }
    Some(length)
}

// How many bytes the FDSelect at `at` takes, for `glyphs` glyphs.
fn fd_select_length(data: &[u8], at: usize, glyphs: usize) -> Option<usize> {
    match *data.get(at)? {
        0 => Some(1 + glyphs),
        3 => {
            let ranges = usize::from(u16::from_be_bytes(
                data.get(at + 1..at + 3)?.try_into().ok()?,
            ));
            Some(3 + 3 * ranges + 2)
        }
        _ => None,
    }
}

// Whether a charstring draws nothing: `endchar`, perhaps after a width.
fn is_empty_glyph(charstring: &[u8]) -> bool {
    let width = match charstring.first() {
        Some(32..=246) => 1,
        Some(247..=254) => 2,
        Some(28) => 3,
        Some(255) => 5,
        _ => 0,
    };
    charstring.get(width..) == Some(ENDCHAR)
}

fn standard_glyph(cff: &Cff, code: u8) -> Option<u16> {
    let name = BaseEncoding::Standard.glyph_name(code)?;
    cff.glyph_by_name(name.as_bytes())
}

// A private DICT and its local subroutines, read.
struct Private {
    entries: Vec<Entry>,
    subrs: Vec<std::ops::Range<usize>>,
}

fn read_private(data: &[u8], size: usize, offset: usize) -> Option<Private> {
    let entries = read_entries(data.get(offset..offset.checked_add(size)?)?)?;
    let subrs = match find(&entries, SUBRS) {
        Some(entry) => read_index(data, offset + entry.integer(0)?)?.0,
        None => Vec::new(),
    };
    Some(Private { entries, subrs })
}

/// `data`, a CFF font, with only the glyphs of `keep`, the glyphs accented
/// characters among them are made of, and glyph 0. `None` if the font can't
/// be read or the glyphs kept wouldn't come out the same.
pub(crate) fn subset_cff(data: &[u8], keep: &BTreeSet<u16>) -> Option<Vec<u8>> {
    subset_cff_glyphs(data, keep).map(|(out, _)| out)
}

/// As [`subset_cff`], and the glyphs kept.
pub(crate) fn subset_cff_glyphs(
    data: &[u8],
    keep: &BTreeSet<u16>,
) -> Option<(Vec<u8>, BTreeSet<u16>)> {
    let cff = Cff::parse(data)?;
    let glyphs = cff.glyph_count();
    let standard = |code: u8| standard_glyph(&cff, code);

    // What the glyphs kept use.
    let mut kept: BTreeSet<u16> = keep
        .iter()
        .copied()
        .filter(|&gid| usize::from(gid) < glyphs)
        .collect();
    kept.insert(0);
    let mut global_used = HashSet::new();
    let mut local_used = HashSet::new();
    let mut every_subr = false;
    for gid in kept.clone() {
        match cff.glyph_uses(gid, &standard) {
            Some(uses) => {
                for (global, private, index) in uses.subrs {
                    if global {
                        global_used.insert(index);
                    } else {
                        local_used.insert((private, index));
                    }
                }
                kept.extend(uses.parts);
            }
            // A glyph that can't be drawn may still call anything.
            None => every_subr = true,
        }
    }

    let header = usize::from(*data.get(2)?);
    let (_, names_end) = read_index(data, header)?;
    let (tops, tops_end) = read_index(data, names_end)?;
    let (_, strings_end) = read_index(data, tops_end)?;
    let (global_subrs, _) = read_index(data, strings_end)?;
    if tops.len() != 1 {
        return None;
    }
    let top = read_entries(&data[tops[0].clone()])?;
    if find(&top, SYNTHETIC_BASE).is_some()
        || find(&top, CHARSTRING_TYPE).is_some_and(|entry| entry.integer(0) != Some(2))
    {
        return None;
    }
    let charstrings_at = find(&top, CHARSTRINGS)?.integer(0)?;
    let (charstrings, _) = read_index(data, charstrings_at)?;
    // Glyphs already empty, as subsets that keep the numbers leave them,
    // are nothing to take out.
    let removable = charstrings
        .iter()
        .enumerate()
        .any(|(gid, range)| !is_empty_glyph(&data[range.clone()]) && !kept.contains(&(gid as u16)));
    if !removable {
        return None;
    }

    // The pieces kept as they are.
    let piece =
        |operator: u16, predefined: usize, length: &dyn Fn(usize) -> Option<usize>| match find(
            &top, operator,
        ) {
            Some(entry) => {
                let at = entry.integer(0)?;
                if at <= predefined {
                    return Some(None);
                }
                Some(Some(data.get(at..at + length(at)?)?.to_vec()))
            }
            None => Some(None),
        };
    let charset = piece(CHARSET, 2, &|at| charset_length(data, at, glyphs))?;
    let encoding = piece(ENCODING, 1, &|at| encoding_length(data, at))?;
    let fd_select = piece(FD_SELECT, 0, &|at| fd_select_length(data, at, glyphs))?;

    // The private DICTs: the font's own, or those of the FDArray.
    let font_dicts: Option<Vec<Vec<Entry>>> = match find(&top, FD_ARRAY) {
        Some(entry) => {
            let (fonts, _) = read_index(data, entry.integer(0)?)?;
            Some(
                fonts
                    .into_iter()
                    .map(|range| read_entries(&data[range]))
                    .collect::<Option<_>>()?,
            )
        }
        None => None,
    };
    let private_of = |entries: &[Entry]| -> Option<Option<Private>> {
        match find(entries, PRIVATE) {
            Some(entry) => Some(Some(read_private(
                data,
                entry.integer(0)?,
                entry.integer(1)?,
            )?)),
            None => Some(None),
        }
    };
    let privates: Vec<Option<Private>> = match &font_dicts {
        Some(dicts) => dicts
            .iter()
            .map(|dict| private_of(dict))
            .collect::<Option<_>>()?,
        None => vec![private_of(&top)?],
    };

    // The INDEXes written again.
    let new_charstrings: Vec<&[u8]> = charstrings
        .iter()
        .enumerate()
        .map(|(gid, range)| {
            if kept.contains(&(gid as u16)) {
                &data[range.clone()]
            } else {
                ENDCHAR
            }
        })
        .collect();
    let subrs_index = |ranges: &[std::ops::Range<usize>], global: bool, private: usize| {
        let items: Vec<&[u8]> = ranges
            .iter()
            .enumerate()
            .map(|(index, range)| {
                let used = every_subr
                    || if global {
                        global_used.contains(&index)
                    } else {
                        local_used.contains(&(private, index))
                    };
                if used { &data[range.clone()] } else { RETURN }
            })
            .collect();
        write_index(&items)
    };
    let global_index = subrs_index(&global_subrs, true, 0);
    let charstrings_index = write_index(&new_charstrings);
    // Each private DICT followed by its subroutines.
    let private_blocks: Vec<Option<Vec<u8>>> = privates
        .iter()
        .enumerate()
        .map(|(index, private)| {
            private.as_ref().map(|private| {
                let has_subrs = find(&private.entries, SUBRS).is_some();
                let size =
                    write_entries(&private.entries, &|op| (op == SUBRS).then(|| vec![0])).len();
                let mut block =
                    write_entries(&private.entries, &|op| (op == SUBRS).then(|| vec![size]));
                if has_subrs {
                    block.extend(subrs_index(&private.subrs, false, index));
                }
                block
            })
        })
        .collect();
    let private_size = |index: usize| -> usize {
        privates[index].as_ref().map_or(0, |private| {
            write_entries(&private.entries, &|op| (op == SUBRS).then(|| vec![0])).len()
        })
    };

    // Where everything goes: the Top DICT and the FDArray have offsets of a
    // fixed size, so their lengths are known before the offsets are.
    let mut offsets = Offsets::default();
    let top_with = |offsets: &Offsets| {
        write_entries(&top, &|op| match op {
            CHARSET => offsets.charset.map(|at| vec![at]),
            ENCODING => offsets.encoding.map(|at| vec![at]),
            CHARSTRINGS => Some(vec![offsets.charstrings]),
            PRIVATE if font_dicts.is_none() => {
                Some(vec![private_size(0), offsets.privates.first().copied()?])
            }
            FD_ARRAY => Some(vec![offsets.fd_array]),
            FD_SELECT => offsets.fd_select.map(|at| vec![at]),
            _ => None,
        })
    };
    let fd_array_with = |offsets: &Offsets| -> Vec<u8> {
        let dicts: Vec<Vec<u8>> = font_dicts
            .iter()
            .flatten()
            .enumerate()
            .map(|(index, dict)| {
                write_entries(dict, &|op| {
                    (op == PRIVATE).then(|| {
                        vec![
                            private_size(index),
                            offsets.privates.get(index).copied().unwrap_or(0),
                        ]
                    })
                })
            })
            .collect();
        let items: Vec<&[u8]> = dicts.iter().map(Vec::as_slice).collect();
        write_index(&items)
    };
    offsets.charset = charset.as_ref().map(|_| 0);
    offsets.encoding = encoding.as_ref().map(|_| 0);
    offsets.fd_select = fd_select.as_ref().map(|_| 0);
    offsets.privates = vec![0; privates.len()];
    let top_length = write_index(&[&top_with(&offsets)]).len();
    let fd_array_length = fd_array_with(&offsets).len();

    let mut at = header + (names_end - header) + top_length + (strings_end - tops_end);
    at += global_index.len();
    let mut place = |length: usize| {
        let here = at;
        at += length;
        here
    };
    offsets.charset = charset.as_ref().map(|piece| place(piece.len()));
    offsets.encoding = encoding.as_ref().map(|piece| place(piece.len()));
    offsets.fd_select = fd_select.as_ref().map(|piece| place(piece.len()));
    offsets.charstrings = place(charstrings_index.len());
    if font_dicts.is_some() {
        offsets.fd_array = place(fd_array_length);
    }
    offsets.privates = private_blocks
        .iter()
        .map(|block| place(block.as_ref().map_or(0, Vec::len)))
        .collect();

    let mut out = Vec::with_capacity(at);
    out.extend_from_slice(&data[..names_end]);
    out.extend(write_index(&[&top_with(&offsets)]));
    out.extend_from_slice(&data[tops_end..strings_end]);
    out.extend(global_index);
    for piece in [&charset, &encoding, &fd_select].into_iter().flatten() {
        out.extend_from_slice(piece);
    }
    out.extend(charstrings_index);
    if font_dicts.is_some() {
        out.extend(fd_array_with(&offsets));
    }
    for block in private_blocks.into_iter().flatten() {
        out.extend(block);
    }
    if out.len() != at {
        return None;
    }

    // The glyphs kept are drawn as they were.
    let subset = Cff::parse(&out)?;
    let subset_standard = |code: u8| standard_glyph(&subset, code);
    let same = subset.glyph_count() == glyphs
        && kept
            .iter()
            .all(|&gid| cff.outline(gid, &standard) == subset.outline(gid, &subset_standard));
    same.then_some((out, kept))
}

#[derive(Debug, Default)]
struct Offsets {
    charset: Option<usize>,
    encoding: Option<usize>,
    fd_select: Option<usize>,
    charstrings: usize,
    fd_array: usize,
    privates: Vec<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    // A CFF font of three glyphs: `.notdef`, glyph 1 drawn by global
    // subroutine 0, and glyph 2 by local subroutine 1.
    fn sample() -> Vec<u8> {
        let global: Vec<&[u8]> = vec![&[189, 139, 5, 139, 189, 5, 11]];
        let local: Vec<&[u8]> = vec![&[159, 139, 5, 11], &[139, 159, 5, 11]];
        let charstrings: Vec<&[u8]> = vec![
            &[14],
            &[149, 149, 21, 32, 29, 14],
            &[149, 149, 21, 33, 10, 14],
        ];
        let names = write_index(&[b"T"]);
        let strings = write_index(&[]);
        let global = write_index(&global);
        let charstrings = write_index(&charstrings);
        let private = [141u8, 19];
        let local = write_index(&local);
        let int = |value: usize| {
            let mut bytes = vec![29];
            bytes.extend_from_slice(&(value as i32).to_be_bytes());
            bytes
        };
        // The Top DICT takes 17 bytes, its INDEX 22.
        let start = 4 + names.len() + 22 + strings.len() + global.len();
        let private_at = start + charstrings.len();
        let mut top = int(start);
        top.push(17);
        top.extend(int(private.len()));
        top.extend(int(private_at));
        top.push(18);
        let mut font = vec![1, 0, 4, 1];
        font.extend(names);
        font.extend(write_index(&[&top]));
        font.extend(strings);
        font.extend(global);
        font.extend(charstrings);
        font.extend(private);
        font.extend(local);
        font
    }

    #[test]
    fn subroutines_nothing_kept_calls_become_returns() {
        let font = sample();
        let cff = Cff::parse(&font).unwrap();
        let none = |_: u8| None;
        assert!(!cff.outline(1, &none).unwrap().segments.is_empty());
        let (subset, kept) = subset_cff_glyphs(&font, &BTreeSet::from([1])).unwrap();
        assert_eq!(kept, BTreeSet::from([0, 1]));
        // Glyph 2 and both local subroutines go; the offset of the subroutines
        // takes four bytes more.
        assert_eq!(subset.len(), font.len() - 5 - 3 - 3 + 4);
        let read = Cff::parse(&subset).unwrap();
        assert_eq!(read.outline(1, &none), cff.outline(1, &none));
        assert!(read.outline(2, &none).unwrap().segments.is_empty());
        // Glyph 2 keeps local subroutine 1, but not 0.
        let (subset, _) = subset_cff_glyphs(&font, &BTreeSet::from([2])).unwrap();
        let read = Cff::parse(&subset).unwrap();
        assert_eq!(read.outline(2, &none), cff.outline(2, &none));
        assert_eq!(subset.len(), font.len() - 6 - 5 - 3 + 4);
        // Keeping everything leaves nothing to do.
        assert!(subset_cff_glyphs(&font, &BTreeSet::from([1, 2])).is_none());
        assert!(subset_cff(b"\x01\x00\x04", &BTreeSet::new()).is_none());
    }

    #[test]
    fn glyphs_of_endchar_alone_are_empty() {
        assert!(is_empty_glyph(&[14]));
        assert!(is_empty_glyph(&[200, 14]));
        assert!(is_empty_glyph(&[247, 1, 14]));
        assert!(is_empty_glyph(&[28, 1, 2, 14]));
        assert!(is_empty_glyph(&[255, 0, 1, 0, 0, 14]));
        assert!(!is_empty_glyph(&[32, 29, 14]));
        assert!(!is_empty_glyph(&[]));
    }

    #[test]
    fn the_lengths_of_charsets_encodings_and_fd_selects_are_read() {
        // Format 0 for 3 glyphs; format 1, two ranges of 2 and 1 left.
        assert_eq!(charset_length(&[0, 0, 1, 0, 2], 0, 3), Some(5));
        assert_eq!(charset_length(&[1, 0, 1, 2, 0, 9, 1], 0, 6), Some(7));
        assert_eq!(charset_length(&[2, 0, 1, 0, 4], 0, 6), Some(5));
        assert_eq!(charset_length(&[7], 0, 6), None);
        assert_eq!(encoding_length(&[0, 3, 65, 66, 67], 0), Some(5));
        assert_eq!(encoding_length(&[1, 2, 65, 1, 97, 0], 0), Some(6));
        assert_eq!(encoding_length(&[0x80, 1, 65, 1, 66, 0, 5], 0), Some(7));
        assert_eq!(fd_select_length(&[0, 0, 0, 1], 0, 3), Some(4));
        assert_eq!(fd_select_length(&[3, 0, 1, 0, 0, 0, 0, 3], 0, 3), Some(8));
        assert_eq!(fd_select_length(&[2], 0, 3), None);
    }

    #[test]
    fn an_index_takes_offsets_as_small_as_they_fit() {
        assert_eq!(write_index(&[]), vec![0, 0]);
        assert_eq!(
            write_index(&[b"ab", b"c"]),
            vec![0, 2, 1, 1, 3, 4, b'a', b'b', b'c']
        );
        let big = vec![0u8; 300];
        let index = write_index(&[&big]);
        assert_eq!(&index[..7], &[0, 1, 2, 0, 1, 1, 45]);
        assert_eq!(read_index(&index, 0).unwrap().0, vec![7..307]);
    }

    #[test]
    fn dict_entries_are_written_back_as_they_were_or_as_five_byte_numbers() {
        // 100 0 0 100 FontMatrix-ish operands, a real, and Private 5 1000.
        let dict = [
            239, 139, 0x0C, 0x07, 30, 0x1F, 0x0A, 144, 28, 0x03, 0xE8, 18,
        ];
        let entries = read_entries(&dict).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[2].values, vec![5.0, 1000.0]);
        assert_eq!(write_entries(&entries, &|_| None), dict.to_vec());
        let moved = write_entries(&entries, &|op| (op == PRIVATE).then(|| vec![5, 70_000]));
        let again = read_entries(&moved).unwrap();
        assert_eq!(again[2].values, vec![5.0, 70_000.0]);
        assert!(read_entries(&[28, 1]).is_none());
    }
}
