//! A BMP reader, for the pictures that are put on pages: the headers of OS/2
//! and of Windows (12 to 124 bytes), 1 to 32 bits for each pixel, palettes,
//! bit masks, and RLE4 and RLE8 compression, rows from the bottom or the top.

use super::PngColor;
use super::png_read::{DecodedPng, read_png};
use crate::base::{Error, ErrorKind, Result};

/// The most pixels a picture may have.
const MAX_PIXELS: u64 = 1 << 26;

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidImage, 0)
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

// A bit mask of a channel: where it starts and how many bits it has.
#[derive(Clone, Copy)]
struct Mask {
    mask: u32,
    shift: u32,
    bits: u32,
}

impl Mask {
    fn new(mask: u32) -> Self {
        if mask == 0 {
            return Self {
                mask,
                shift: 0,
                bits: 0,
            };
        }
        let shift = mask.trailing_zeros();
        let bits = (mask >> shift).trailing_ones();
        Self { mask, shift, bits }
    }

    // The channel of `value` on 8 bits.
    fn get(self, value: u32) -> u8 {
        if self.bits == 0 {
            return 0;
        }
        let raw = (value & self.mask) >> self.shift;
        let max = (1u64 << self.bits) - 1;
        ((u64::from(raw) * 255 + max / 2) / max) as u8
    }
}

/// Reads a BMP file, to 8-bit RGB with the alpha apart when it has one.
///
/// It is an `InvalidImage` error if it isn't a BMP, is damaged before its
/// pixels or has more than 2^26 pixels, and an `UnsupportedImage` one for a
/// BMP that holds a JPEG. Pixel data cut short gives black where it is
/// missing.
pub fn read_bmp(data: &[u8]) -> Result<DecodedPng> {
    if !data.starts_with(b"BM") {
        return Err(invalid());
    }
    let offset = u32_at(data, 10).ok_or_else(invalid)? as usize;
    let header = u32_at(data, 14).ok_or_else(invalid)? as usize;
    let core = header == 12;
    let (width, height, bits, compression, used) = if core {
        (
            i64::from(u16_at(data, 18).ok_or_else(invalid)?),
            i64::from(u16_at(data, 20).ok_or_else(invalid)?),
            u16_at(data, 24).ok_or_else(invalid)?,
            0,
            0,
        )
    } else if header >= 40 {
        (
            i64::from(u32_at(data, 18).ok_or_else(invalid)? as i32),
            i64::from(u32_at(data, 22).ok_or_else(invalid)? as i32),
            u16_at(data, 28).ok_or_else(invalid)?,
            u32_at(data, 30).ok_or_else(invalid)?,
            u32_at(data, 46).ok_or_else(invalid)?,
        )
    } else {
        return Err(invalid());
    };
    let top_down = height < 0;
    let (width, height) = (width.unsigned_abs(), height.unsigned_abs());
    if width == 0 || height == 0 || width * height > MAX_PIXELS {
        return Err(invalid());
    }
    let (width, height) = (width as usize, height as usize);
    match compression {
        4 => return Err(Error::new(ErrorKind::UnsupportedImage, 0)),
        5 => {
            let png = read_png(data.get(offset..).ok_or_else(invalid)?)?;
            return Ok(png);
        }
        0..=3 | 6 => {}
        _ => return Err(invalid()),
    }
    // The masks: in the header from version 2, after it in version 1.
    let masks_at = 14 + header;
    let mut masks = None;
    if compression == 3 || compression == 6 {
        let at = if header >= 52 { 54 } else { masks_at };
        let red = u32_at(data, at).ok_or_else(invalid)?;
        let green = u32_at(data, at + 4).ok_or_else(invalid)?;
        let blue = u32_at(data, at + 8).ok_or_else(invalid)?;
        let alpha = if header >= 56 || compression == 6 {
            u32_at(data, at + 12).unwrap_or(0)
        } else {
            0
        };
        masks = Some([
            Mask::new(red),
            Mask::new(green),
            Mask::new(blue),
            Mask::new(alpha),
        ]);
    } else if header >= 56 && bits == 32 {
        // A header of version 3 or later may give an alpha mask with plain RGB.
        let alpha = u32_at(data, 66).unwrap_or(0);
        if alpha != 0 {
            masks = Some([
                Mask::new(0x00FF_0000),
                Mask::new(0x0000_FF00),
                Mask::new(0x0000_00FF),
                Mask::new(alpha),
            ]);
        }
    }
    // The palette.
    let mut palette: Vec<[u8; 3]> = Vec::new();
    if bits <= 8 {
        let entry = if core { 3 } else { 4 };
        let mut at = masks_at;
        if header == 40 && compression == 3 {
            at += 12;
        }
        let count = if used == 0 || used > 256 {
            1usize << bits
        } else {
            used as usize
        };
        for index in 0..count {
            let start = at + index * entry;
            // The palette ends where the pixels start.
            if offset > at && start + 3 > offset {
                break;
            }
            match data.get(start..start + 3) {
                Some(bgr) => palette.push([bgr[2], bgr[1], bgr[0]]),
                None => break,
            }
        }
        if palette.is_empty() {
            return Err(invalid());
        }
    }
    let pixels_data = data.get(offset..).unwrap_or(&[]);
    // The index of each pixel for palettes, row by row from the top.
    let mut rgb = vec![0u8; width * height * 3];
    let mut alpha: Option<Vec<u8>> = None;
    let row_of = |y: usize| if top_down { y } else { height - 1 - y };
    let color = |index: usize| palette.get(index).copied().unwrap_or([0, 0, 0]);
    match (compression, bits) {
        (1, 8) | (2, 4) => {
            let indexes = decode_rle(pixels_data, width, height, bits == 4);
            for (line, row) in indexes.chunks(width).enumerate() {
                let y = row_of(line);
                for (x, &index) in row.iter().enumerate() {
                    let at = (y * width + x) * 3;
                    rgb[at..at + 3].copy_from_slice(&color(usize::from(index)));
                }
            }
        }
        (0, 1 | 2 | 4 | 8) => {
            let stride = (width * usize::from(bits)).div_ceil(32) * 4;
            for line in 0..height {
                let y = row_of(line);
                let row = pixels_data
                    .get(line * stride..(line + 1) * stride)
                    .unwrap_or(&[]);
                for x in 0..width {
                    let bit = x * usize::from(bits);
                    let Some(&byte) = row.get(bit / 8) else { break };
                    let index =
                        (byte >> (8 - usize::from(bits) - bit % 8)) & ((1u16 << bits) - 1) as u8;
                    let at = (y * width + x) * 3;
                    rgb[at..at + 3].copy_from_slice(&color(usize::from(index)));
                }
            }
        }
        (0 | 3 | 6, 16 | 24 | 32) => {
            let bytes = usize::from(bits) / 8;
            let stride = (width * bytes).div_ceil(4) * 4;
            let masks = masks.unwrap_or(match bits {
                16 => [
                    Mask::new(0x7C00),
                    Mask::new(0x03E0),
                    Mask::new(0x001F),
                    Mask::new(0),
                ],
                _ => [
                    Mask::new(0x00FF_0000),
                    Mask::new(0x0000_FF00),
                    Mask::new(0x0000_00FF),
                    Mask::new(0),
                ],
            });
            let mut opacity = vec![255u8; width * height];
            let mut any = false;
            for line in 0..height {
                let y = row_of(line);
                let row = pixels_data
                    .get(line * stride..(line + 1) * stride)
                    .unwrap_or(&[]);
                for x in 0..width {
                    let Some(raw) = row.get(x * bytes..x * bytes + bytes) else {
                        break;
                    };
                    let value = match bytes {
                        2 => u32::from(u16::from_le_bytes([raw[0], raw[1]])),
                        3 => u32::from_le_bytes([raw[0], raw[1], raw[2], 0]),
                        _ => u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]),
                    };
                    let at = (y * width + x) * 3;
                    rgb[at] = masks[0].get(value);
                    rgb[at + 1] = masks[1].get(value);
                    rgb[at + 2] = masks[2].get(value);
                    if masks[3].bits > 0 {
                        let a = masks[3].get(value);
                        opacity[y * width + x] = a;
                        any |= a != 255;
                    }
                }
            }
            if any {
                alpha = Some(opacity);
            }
        }
        _ => return Err(invalid()),
    }
    let gray = !palette.is_empty() && palette.iter().all(|[r, g, b]| r == g && g == b);
    let (color, pixels) = if gray && alpha.is_none() {
        (PngColor::Gray, rgb.chunks(3).map(|p| p[0]).collect())
    } else {
        (PngColor::Rgb, rgb)
    };
    Ok(DecodedPng {
        width: width as u32,
        height: height as u32,
        color,
        pixels,
        alpha,
    })
}

// The palette indexes of an RLE8 or RLE4 picture, row by row from the first
// row of the file; 0 where the data skips or ends.
fn decode_rle(data: &[u8], width: usize, height: usize, four: bool) -> Vec<u8> {
    let mut out = vec![0u8; width * height];
    let (mut x, mut y) = (0usize, 0usize);
    let mut at = 0;
    let put = |x: usize, y: usize, value: u8, out: &mut Vec<u8>| {
        if x < width && y < height {
            out[y * width + x] = value;
        }
    };
    while at + 1 < data.len() && y < height {
        let (count, value) = (data[at], data[at + 1]);
        at += 2;
        if count > 0 {
            for i in 0..usize::from(count) {
                let index = if four {
                    if i % 2 == 0 { value >> 4 } else { value & 15 }
                } else {
                    value
                };
                put(x, y, index, &mut out);
                x += 1;
            }
            continue;
        }
        match value {
            0 => {
                x = 0;
                y += 1;
            }
            1 => break,
            2 => {
                let (Some(&dx), Some(&dy)) = (data.get(at), data.get(at + 1)) else {
                    break;
                };
                at += 2;
                x += usize::from(dx);
                y += usize::from(dy);
            }
            n => {
                let n = usize::from(n);
                let bytes = if four { n.div_ceil(2) } else { n };
                let Some(run) = data.get(at..at + bytes) else {
                    break;
                };
                for i in 0..n {
                    let index = if four {
                        let byte = run[i / 2];
                        if i % 2 == 0 { byte >> 4 } else { byte & 15 }
                    } else {
                        run[i]
                    };
                    put(x, y, index, &mut out);
                    x += 1;
                }
                at += bytes + bytes % 2;
            }
        }
    }
    out
}
