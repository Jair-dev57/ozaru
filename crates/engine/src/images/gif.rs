//! A GIF reader, for the pictures that are put on pages: GIF87a and GIF89a,
//! global and local palettes, interlacing and the transparent color. Of an
//! animation only the first picture is read.

use super::PngColor;
use super::png_read::DecodedPng;
use crate::base::{Error, ErrorKind, Result};

/// The most pixels a picture may have.
const MAX_PIXELS: u64 = 1 << 26;

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidImage, 0)
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

// A palette of `2^(bits + 1)` colors at `at`, and where it ends.
fn palette(data: &[u8], at: usize, bits: u8) -> Option<(Vec<[u8; 3]>, usize)> {
    let count = 1usize << (bits + 1);
    let bytes = data.get(at..at + count * 3)?;
    Some((
        bytes.chunks(3).map(|c| [c[0], c[1], c[2]]).collect(),
        at + count * 3,
    ))
}

// The data of the sub-blocks that start at `at`, and where they end.
fn sub_blocks(data: &[u8], mut at: usize) -> (Vec<u8>, usize) {
    let mut out = Vec::new();
    while let Some(&length) = data.get(at) {
        at += 1;
        if length == 0 {
            break;
        }
        let end = (at + usize::from(length)).min(data.len());
        out.extend_from_slice(&data[at..end]);
        at = end;
    }
    (out, at)
}

/// Decodes GIF's LZW: codes of `minimum + 1` to 12 bits, the least significant
/// bit first. Gives at most `count` indexes; data that ends early gives fewer.
fn decode_lzw(data: &[u8], minimum: u8, count: usize) -> Vec<u8> {
    // Room is made as the indexes come, not for all the picture says.
    let mut out = Vec::with_capacity(count.min(1 << 20));
    if !(1..=11).contains(&minimum) {
        return out;
    }
    let clear = 1usize << minimum;
    let end = clear + 1;
    // Each entry: the entry it adds to (or none) and its last index.
    let mut prefix: Vec<u16> = Vec::with_capacity(4096);
    let mut suffix: Vec<u8> = Vec::with_capacity(4096);
    let mut first: Vec<u8> = Vec::with_capacity(4096);
    let reset = |prefix: &mut Vec<u16>, suffix: &mut Vec<u8>, first: &mut Vec<u8>| {
        prefix.clear();
        suffix.clear();
        first.clear();
        for i in 0..clear + 2 {
            prefix.push(u16::MAX);
            suffix.push(i as u8);
            first.push(i as u8);
        }
    };
    reset(&mut prefix, &mut suffix, &mut first);
    let mut size = u32::from(minimum) + 1;
    let (mut bits, mut held) = (0u32, 0u32);
    let mut previous: Option<usize> = None;
    let mut stack: Vec<u8> = Vec::new();
    let mut bytes = data.iter();
    loop {
        while held < size {
            let Some(&byte) = bytes.next() else {
                return out;
            };
            bits |= u32::from(byte) << held;
            held += 8;
        }
        let code = (bits & ((1 << size) - 1)) as usize;
        bits >>= size;
        held -= size;
        if code == clear {
            reset(&mut prefix, &mut suffix, &mut first);
            size = u32::from(minimum) + 1;
            previous = None;
            continue;
        }
        if code == end {
            return out;
        }
        let known = code < prefix.len();
        let entry = match (known, previous) {
            (true, _) => code,
            (false, Some(previous)) if code == prefix.len() => {
                // The entry being made: the previous one and its own first index.
                if prefix.len() < 4096 {
                    prefix.push(previous as u16);
                    suffix.push(first[previous]);
                    first.push(first[previous]);
                }
                code
            }
            _ => return out,
        };
        if entry >= prefix.len() {
            return out;
        }
        stack.clear();
        let mut at = entry;
        loop {
            stack.push(suffix[at]);
            if prefix[at] == u16::MAX {
                break;
            }
            at = usize::from(prefix[at]);
            if stack.len() > 4096 {
                return out;
            }
        }
        for &index in stack.iter().rev() {
            if out.len() == count {
                return out;
            }
            out.push(index);
        }
        if let Some(previous) = previous
            && known
            && prefix.len() < 4096
        {
            prefix.push(previous as u16);
            suffix.push(first[entry]);
            first.push(first[previous]);
        }
        previous = Some(entry);
        if prefix.len() == (1 << size) && size < 12 {
            size += 1;
        }
    }
}

/// Reads the first picture of a GIF file, to 8-bit RGB, with the alpha apart
/// if it has a transparent color or doesn't cover the whole screen.
///
/// It is an `InvalidImage` error if it isn't a GIF, has no picture, or has
/// more than 2^26 pixels. Pixel data cut short leaves the rest transparent.
pub fn read_gif(data: &[u8]) -> Result<DecodedPng> {
    if !(data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a")) {
        return Err(invalid());
    }
    let width = usize::from(u16_at(data, 6).ok_or_else(invalid)?);
    let height = usize::from(u16_at(data, 8).ok_or_else(invalid)?);
    let flags = *data.get(10).ok_or_else(invalid)?;
    let mut at = 13;
    let mut global = Vec::new();
    if flags & 0x80 != 0 {
        (global, at) = palette(data, at, flags & 7).ok_or_else(invalid)?;
    }
    let mut transparent: Option<u8> = None;
    loop {
        match data.get(at) {
            Some(0x21) => {
                let label = *data.get(at + 1).ok_or_else(invalid)?;
                // The graphic control extension gives the transparent color.
                if label == 0xF9 && data.get(at + 2) == Some(&4) {
                    let packed = *data.get(at + 3).ok_or_else(invalid)?;
                    if packed & 1 != 0 {
                        transparent = data.get(at + 6).copied();
                    }
                }
                at = sub_blocks(data, at + 2).1;
            }
            Some(0x2C) => break,
            _ => return Err(invalid()),
        }
    }
    let left = usize::from(u16_at(data, at + 1).ok_or_else(invalid)?);
    let top = usize::from(u16_at(data, at + 3).ok_or_else(invalid)?);
    let frame_w = usize::from(u16_at(data, at + 5).ok_or_else(invalid)?);
    let frame_h = usize::from(u16_at(data, at + 7).ok_or_else(invalid)?);
    let frame_flags = *data.get(at + 9).ok_or_else(invalid)?;
    at += 10;
    let mut colors = global;
    if frame_flags & 0x80 != 0 {
        (colors, at) = palette(data, at, frame_flags & 7).ok_or_else(invalid)?;
    }
    // A screen of no size is the size of its picture.
    let (width, height) = if width == 0 || height == 0 {
        (left + frame_w, top + frame_h)
    } else {
        (width, height)
    };
    if width == 0 || height == 0 || (width as u64) * (height as u64) > MAX_PIXELS {
        return Err(invalid());
    }
    if (frame_w as u64) * (frame_h as u64) > MAX_PIXELS {
        return Err(invalid());
    }
    let minimum = *data.get(at).ok_or_else(invalid)?;
    let (compressed, _) = sub_blocks(data, at + 1);
    let indexes = decode_lzw(&compressed, minimum, frame_w * frame_h);
    // The rows in the order they are stored: interlaced ones by four passes.
    let rows: Vec<usize> = if frame_flags & 0x40 != 0 {
        [(0, 8), (4, 8), (2, 4), (1, 2)]
            .iter()
            .flat_map(|&(start, step)| (start..frame_h).step_by(step))
            .collect()
    } else {
        (0..frame_h).collect()
    };
    let mut rgb = vec![0u8; width * height * 3];
    let mut alpha = vec![0u8; width * height];
    for (stored, &row) in rows.iter().enumerate() {
        let y = top + row;
        if y >= height {
            continue;
        }
        for column in 0..frame_w {
            let x = left + column;
            let Some(&index) = indexes.get(stored * frame_w + column) else {
                break;
            };
            if x >= width || Some(index) == transparent {
                continue;
            }
            let color = colors.get(usize::from(index)).copied().unwrap_or([0, 0, 0]);
            let at = (y * width + x) * 3;
            rgb[at..at + 3].copy_from_slice(&color);
            alpha[y * width + x] = 255;
        }
    }
    let opaque = alpha.iter().all(|&a| a == 255);
    Ok(DecodedPng {
        width: width as u32,
        height: height as u32,
        color: PngColor::Rgb,
        pixels: rgb,
        alpha: (!opaque).then_some(alpha),
    })
}
