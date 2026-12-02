//! A TIFF reader, for the pictures that are put on pages (TIFF 6.0): every
//! page of a file, in strips or tiles, without compression or with PackBits,
//! LZW, Deflate, fax (CCITT modified Huffman, Group 3 and Group 4) or JPEG;
//! bilevel, gray, palette, RGB, CMYK and YCbCr (in JPEG) pictures of 1 to 16
//! bits, the horizontal predictor and an alpha channel.

use super::PngColor;
use super::png_read::DecodedPng;
use crate::base::{Error, ErrorKind, Limits, Result};
use crate::filters::{CcittParameters, decode_ccitt, decode_flate, decode_jpeg, decode_lzw};

/// The most pixels a page may have.
const MAX_PIXELS: u64 = 1 << 26;
/// The most pixels of all pages together.
const MAX_TOTAL_PIXELS: u64 = 1 << 28;
/// The most bytes the samples of a page, or of one of its strips or tiles,
/// may take once decoded.
const MAX_BYTES: usize = 1 << 28;
/// The most pages read.
const MAX_PAGES: usize = 1000;
/// The most entries of a directory read.
const MAX_ENTRIES: usize = 4096;

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidImage, 0)
}

fn unsupported() -> Error {
    Error::new(ErrorKind::UnsupportedImage, 0)
}

struct File<'a> {
    data: &'a [u8],
    big: bool,
}

impl File<'_> {
    fn u16(&self, at: usize) -> Option<u16> {
        let bytes: [u8; 2] = self.data.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.big {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let bytes: [u8; 4] = self.data.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    }
}

// An entry of a directory: its type, its count and where its values are.
#[derive(Clone, Copy)]
struct Entry {
    kind: u16,
    count: usize,
    at: usize,
}

struct Directory<'a, 'f> {
    file: &'f File<'a>,
    entries: Vec<(u16, Entry)>,
}

impl Directory<'_, '_> {
    fn entry(&self, tag: u16) -> Option<Entry> {
        self.entries
            .iter()
            .find(|(t, _)| *t == tag)
            .map(|(_, e)| *e)
    }

    // The values of an entry of whole numbers.
    fn numbers(&self, tag: u16) -> Option<Vec<u64>> {
        let entry = self.entry(tag)?;
        let size = match entry.kind {
            1 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 => 4,
            _ => return None,
        };
        let file = self.file;
        (0..entry.count.min(1 << 20))
            .map(|i| {
                // An entry may point past the file: its values are missing.
                let at = entry.at.checked_add(i * size)?;
                match size {
                    1 => file.data.get(at).map(|&b| u64::from(b)),
                    2 => file.u16(at).map(u64::from),
                    _ => file.u32(at).map(u64::from),
                }
            })
            .collect()
    }

    fn number(&self, tag: u16) -> Option<u64> {
        self.numbers(tag)?.first().copied()
    }

    fn bytes(&self, tag: u16) -> Option<&[u8]> {
        let entry = self.entry(tag)?;
        self.file
            .data
            .get(entry.at..entry.at.checked_add(entry.count)?)
    }
}

/// Reads every page of a TIFF file, each to 8-bit gray or RGB with the alpha
/// apart when it has one.
///
/// It is an `InvalidImage` error if it isn't a TIFF, has no page, or a page is
/// damaged before its pixels or has more than 2^26 pixels, and an
/// `UnsupportedImage` one for a kind of page it doesn't read (old-style JPEG,
/// samples of floating point, YCbCr without JPEG). Strips or tiles cut short
/// or damaged leave black where they are missing.
pub fn read_tiff(data: &[u8]) -> Result<Vec<DecodedPng>> {
    let big = match data.get(..4) {
        Some(b"II*\0") => false,
        Some(b"MM\0*") => true,
        _ => return Err(invalid()),
    };
    let file = File { data, big };
    let mut next = file.u32(4).ok_or_else(invalid)? as usize;
    let mut seen = std::collections::HashSet::new();
    let mut pages = Vec::new();
    let mut total = 0u64;
    while next != 0 && pages.len() < MAX_PAGES && seen.insert(next) {
        let count = usize::from(file.u16(next).ok_or_else(invalid)?);
        let mut entries = Vec::new();
        for index in 0..count.min(MAX_ENTRIES) {
            let at = next + 2 + index * 12;
            let (Some(tag), Some(kind), Some(n)) =
                (file.u16(at), file.u16(at + 2), file.u32(at + 4))
            else {
                break;
            };
            let size = match kind {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 => 4,
                5 | 10 | 12 => 8,
                _ => continue,
            };
            let n = n as usize;
            let at = if n.saturating_mul(size) <= 4 {
                at + 8
            } else {
                file.u32(at + 8).map_or(usize::MAX, |o| o as usize)
            };
            entries.push((tag, Entry { kind, count: n, at }));
        }
        next = file.u32(next + 2 + count * 12).unwrap_or(0) as usize;
        let directory = Directory {
            file: &file,
            entries,
        };
        // Reduced pictures (thumbnails) and masks aren't pages.
        if directory.number(254).is_some_and(|kind| kind & 5 != 0) {
            continue;
        }
        let page = read_page(&directory)?;
        total += u64::from(page.width) * u64::from(page.height);
        if total > MAX_TOTAL_PIXELS {
            return Err(invalid());
        }
        pages.push(page);
    }
    if pages.is_empty() {
        return Err(invalid());
    }
    Ok(pages)
}

fn unpack_bits(data: &[u8], limit: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(limit);
    let mut at = 0;
    while at < data.len() && out.len() < limit {
        let n = data[at] as i8;
        at += 1;
        if n >= 0 {
            let count = n as usize + 1;
            let end = (at + count).min(data.len());
            out.extend_from_slice(&data[at..end]);
            at = end;
        } else if n != -128 {
            let Some(&byte) = data.get(at) else { break };
            at += 1;
            out.extend(std::iter::repeat_n(byte, (1 - n as isize) as usize));
        }
    }
    out.truncate(limit);
    out
}

fn read_page(directory: &Directory) -> Result<DecodedPng> {
    let width = directory.number(256).ok_or_else(invalid)? as usize;
    let height = directory.number(257).ok_or_else(invalid)? as usize;
    if width == 0 || height == 0 || (width as u64) * (height as u64) > MAX_PIXELS {
        return Err(invalid());
    }
    let samples = directory.number(277).unwrap_or(1).clamp(1, 16) as usize;
    let bits_all = directory.numbers(258).unwrap_or_else(|| vec![1]);
    let bits = bits_all.first().copied().unwrap_or(1) as usize;
    if !matches!(bits, 1 | 2 | 4 | 8 | 16) || bits_all.iter().any(|&b| b as usize != bits) {
        return Err(unsupported());
    }
    if directory.number(339).is_some_and(|format| format == 3) {
        return Err(unsupported());
    }
    let compression = directory.number(259).unwrap_or(1);
    let mut photometric = match directory.number(262) {
        Some(p) => p,
        None if samples >= 3 => 2,
        None => 1,
    };
    let planar = directory.number(284).unwrap_or(1) == 2 && samples > 1;
    let predictor = directory.number(317).unwrap_or(1);
    let reverse = directory.number(266) == Some(2);
    // Strips are tiles as wide as the page.
    let tiled = directory.entry(324).is_some();
    let (tile_w, tile_h, offsets, counts) = if tiled {
        (
            directory.number(322).ok_or_else(invalid)? as usize,
            directory.number(323).ok_or_else(invalid)? as usize,
            directory.numbers(324).ok_or_else(invalid)?,
            directory.numbers(325).unwrap_or_default(),
        )
    } else {
        let rows = directory
            .number(278)
            .map_or(height, |r| (r as usize).clamp(1, height));
        (
            width,
            rows,
            directory.numbers(273).ok_or_else(invalid)?,
            directory.numbers(279).unwrap_or_default(),
        )
    };
    if tile_w == 0 || tile_h == 0 || tile_w > 1 << 16 || tile_h > 1 << 16 {
        return Err(invalid());
    }
    let jpeg = compression == 7;
    if compression == 6 {
        return Err(unsupported());
    }
    if photometric == 6 && !jpeg {
        return Err(unsupported());
    }
    let tables = directory.bytes(347);
    // The samples of a chunk, and of a row of the page.
    let chunk_samples = if planar { 1 } else { samples };
    let chunk_row = (tile_w * chunk_samples * bits).div_ceil(8);
    let planes = if planar { samples } else { 1 };
    let plane_row = (width * chunk_samples * bits).div_ceil(8);
    if (plane_row as u64) * (height as u64) * (planes as u64) > MAX_BYTES as u64
        || (chunk_row as u64) * (tile_h as u64) > MAX_BYTES as u64
    {
        return Err(invalid());
    }
    let mut plane_data = vec![vec![0u8; plane_row * height]; planes];
    let across = width.div_ceil(tile_w);
    let down = height.div_ceil(tile_h);
    let per_plane = across * down;
    let file = directory.file.data;
    let limits = Limits::default();
    let ccitt_black = |fax: Vec<u8>| -> Vec<u8> { fax.iter().map(|b| !b).collect() };
    for (plane, target_plane) in plane_data.iter_mut().enumerate() {
        for chunk in 0..per_plane {
            let index = plane * per_plane + chunk;
            let (Some(&offset), count) = (offsets.get(index), counts.get(index).copied()) else {
                continue;
            };
            let offset = offset as usize;
            let end = match count {
                Some(count) => offset.saturating_add(count as usize).min(file.len()),
                None => file.len(),
            };
            let Some(raw) = file.get(offset..end) else {
                continue;
            };
            let reversed;
            let raw = if reverse {
                reversed = raw.iter().map(|b| b.reverse_bits()).collect::<Vec<u8>>();
                &reversed[..]
            } else {
                raw
            };
            let (cx, cy) = (chunk % across, chunk / across);
            // A strip at the bottom has only the rows left.
            let rows = if tiled {
                tile_h
            } else {
                tile_h.min(height - cy * tile_h)
            };
            let expected = chunk_row * rows;
            let fax = |k: i64, align: bool| {
                let parameters = CcittParameters {
                    k,
                    encoded_byte_align: align,
                    columns: tile_w,
                    rows,
                    black_is_1: false,
                };
                decode_ccitt(raw, &parameters, 0, limits).map(|d| ccitt_black(d.data))
            };
            let mut bytes = match compression {
                1 => raw.to_vec(),
                2 => fax(0, true).unwrap_or_default(),
                3 => {
                    let options = directory.number(292).unwrap_or(0);
                    fax(if options & 1 != 0 { 1 } else { 0 }, options & 4 != 0).unwrap_or_default()
                }
                4 => fax(-1, false).unwrap_or_default(),
                5 => decode_lzw(raw, None, 0, limits)
                    .map(|d| d.data)
                    .unwrap_or_default(),
                8 | 32946 => decode_flate(raw, None, 0, limits)
                    .map(|d| d.data)
                    .unwrap_or_default(),
                32773 => unpack_bits(raw, expected),
                7 => {
                    let joined;
                    let stream = match tables {
                        Some(tables) if tables.len() > 4 && raw.len() > 2 => {
                            joined = [&tables[..tables.len() - 2], &raw[2..]].concat();
                            &joined[..]
                        }
                        _ => raw,
                    };
                    let transform = match photometric {
                        6 => Some(true),
                        2 => Some(false),
                        _ => None,
                    };
                    match decode_jpeg(stream, transform, 0, limits) {
                        Ok(image) => {
                            // The decoded rows may be wider than the chunk: keep
                            // its columns.
                            let row = image.width * image.components;
                            let want = tile_w * image.components;
                            (0..rows.min(image.height))
                                .flat_map(|y| {
                                    let start = y * row;
                                    image.data[start..start + want.min(row)].to_vec()
                                })
                                .collect()
                        }
                        Err(_) => Vec::new(),
                    }
                }
                _ => return Err(unsupported()),
            };
            if jpeg && bits != 8 {
                return Err(unsupported());
            }
            bytes.resize(expected, 0);
            if predictor == 2 {
                undo_predictor(
                    &mut bytes,
                    chunk_row,
                    chunk_samples,
                    bits,
                    directory.file.big,
                );
            }
            // Into the plane, clipped at the page's right and bottom edges.
            let x0 = cx * tile_w;
            let columns = tile_w.min(width - x0);
            let copy_bits = columns * chunk_samples * bits;
            for y in 0..rows {
                let py = cy * tile_h + y;
                if py >= height {
                    break;
                }
                let source = &bytes[y * chunk_row..(y + 1) * chunk_row];
                let target = &mut target_plane[py * plane_row..(py + 1) * plane_row];
                let start_bit = x0 * chunk_samples * bits;
                if start_bit.is_multiple_of(8) && copy_bits.is_multiple_of(8) {
                    let s = start_bit / 8;
                    target[s..s + copy_bits / 8].copy_from_slice(&source[..copy_bits / 8]);
                } else {
                    for bit in 0..copy_bits {
                        let value = (source[bit / 8] >> (7 - bit % 8)) & 1;
                        let t = start_bit + bit;
                        target[t / 8] |= value << (7 - t % 8);
                    }
                }
            }
        }
    }
    // JPEG gives RGB for YCbCr.
    if jpeg && photometric == 6 {
        photometric = 2;
    }
    let max = (1u32 << bits) - 1;
    let big = directory.file.big;
    let sample = |x: usize, y: usize, s: usize| -> u32 {
        let (plane, index) = if planar { (s, 0) } else { (0, s) };
        let row = &plane_data[plane][y * plane_row..(y + 1) * plane_row];
        let position = x * chunk_samples + index;
        match bits {
            8 => u32::from(row[position]),
            16 => {
                let pair = [row[position * 2], row[position * 2 + 1]];
                u32::from(if big {
                    u16::from_be_bytes(pair)
                } else {
                    u16::from_le_bytes(pair)
                })
            }
            _ => {
                let bit = position * bits;
                u32::from(row[bit / 8] >> (8 - bits - bit % 8)) & max
            }
        }
    };
    let to8 = |value: u32| ((u64::from(value) * 255 + u64::from(max) / 2) / u64::from(max)) as u8;
    let colors = match photometric {
        0 | 1 | 3 => 1,
        2 | 6 => 3,
        5 => 4,
        _ => return Err(unsupported()),
    };
    if samples < colors {
        return Err(invalid());
    }
    let extra = directory.numbers(338).unwrap_or_default();
    let alpha_kind = if samples > colors {
        extra.first().copied().unwrap_or(0)
    } else {
        0
    };
    let has_alpha = alpha_kind == 1 || alpha_kind == 2;
    let map = if photometric == 3 {
        let map = directory.numbers(320).ok_or_else(invalid)?;
        if map.len() < 3 << bits {
            return Err(invalid());
        }
        Some(map)
    } else {
        None
    };
    let gray = matches!(photometric, 0 | 1) && !has_alpha;
    let mut pixels = Vec::with_capacity(width * height * if gray { 1 } else { 3 });
    let mut alpha = if has_alpha {
        Vec::with_capacity(width * height)
    } else {
        Vec::new()
    };
    for y in 0..height {
        for x in 0..width {
            let mut rgb = match photometric {
                0 => {
                    let v = 255 - to8(sample(x, y, 0));
                    [v, v, v]
                }
                1 => {
                    let v = to8(sample(x, y, 0));
                    [v, v, v]
                }
                3 => {
                    let map = map.as_ref().expect("a palette picture has a map");
                    let i = sample(x, y, 0) as usize;
                    let n = 1 << bits;
                    [
                        (map[i] >> 8) as u8,
                        (map[n + i] >> 8) as u8,
                        (map[2 * n + i] >> 8) as u8,
                    ]
                }
                5 => {
                    let [c, m, ye, k] = [0, 1, 2, 3].map(|s| u32::from(to8(sample(x, y, s))));
                    [c, m, ye].map(|v| (255 - (v + k).min(255)) as u8)
                }
                _ => [0, 1, 2].map(|s| to8(sample(x, y, s))),
            };
            if has_alpha {
                let a = to8(sample(x, y, colors));
                // Colors already multiplied by their alpha are divided again.
                if alpha_kind == 1 && a > 0 && a < 255 {
                    rgb = rgb.map(|v| {
                        ((u32::from(v) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
                    });
                }
                alpha.push(a);
            }
            if gray {
                pixels.push(rgb[0]);
            } else {
                pixels.extend_from_slice(&rgb);
            }
        }
    }
    let alpha = (has_alpha && alpha.iter().any(|&a| a != 255)).then_some(alpha);
    Ok(DecodedPng {
        width: width as u32,
        height: height as u32,
        color: if gray { PngColor::Gray } else { PngColor::Rgb },
        pixels,
        alpha,
    })
}

// Undoes the horizontal predictor: each sample was stored as its difference
// from the one before it in the row.
fn undo_predictor(bytes: &mut [u8], row: usize, samples: usize, bits: usize, big: bool) {
    for line in bytes.chunks_mut(row) {
        match bits {
            8 => {
                for i in samples..line.len() {
                    line[i] = line[i].wrapping_add(line[i - samples]);
                }
            }
            16 => {
                let count = line.len() / 2;
                let get = |line: &[u8], i: usize| {
                    let pair = [line[i * 2], line[i * 2 + 1]];
                    if big {
                        u16::from_be_bytes(pair)
                    } else {
                        u16::from_le_bytes(pair)
                    }
                };
                for i in samples..count {
                    let value = get(line, i).wrapping_add(get(line, i - samples));
                    let pair = if big {
                        value.to_be_bytes()
                    } else {
                        value.to_le_bytes()
                    };
                    line[i * 2..i * 2 + 2].copy_from_slice(&pair);
                }
            }
            _ => {}
        }
    }
}
