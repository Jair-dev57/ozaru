//! Simple writers of pictures: BMP, PNM (PGM and PPM) and TIFF, for pages
//! drawn as pictures. PNG and JPEG have their own modules.

use crate::filters::deflate_zlib;

/// A BMP of `width` by `height` pixels: `pixels` are gray samples or red, green
/// and blue, rows from the top. Gray is written with a palette of grays.
pub fn write_bmp(width: u32, height: u32, gray: bool, pixels: &[u8], dpi: Option<u16>) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let bits: usize = if gray { 8 } else { 24 };
    let stride = (w * bits / 8).div_ceil(4) * 4;
    let palette = if gray { 256 * 4 } else { 0 };
    let offset = 14 + 40 + palette;
    let size = offset + stride * h;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(offset as u32).to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(bits as u16).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&((stride * h) as u32).to_le_bytes());
    // Pixels per meter.
    let density = (f64::from(dpi.unwrap_or(72)) / 0.0254).round() as u32;
    out.extend_from_slice(&density.to_le_bytes());
    out.extend_from_slice(&density.to_le_bytes());
    out.extend_from_slice(&(if gray { 256u32 } else { 0 }).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    if gray {
        for value in 0..=255u8 {
            out.extend_from_slice(&[value, value, value, 0]);
        }
    }
    // Rows from the bottom, blue before red.
    for y in (0..h).rev() {
        let start = out.len();
        if gray {
            out.extend_from_slice(&pixels[y * w..(y + 1) * w]);
        } else {
            for pixel in pixels[y * w * 3..(y + 1) * w * 3].chunks(3) {
                out.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
            }
        }
        out.resize(start + stride, 0);
    }
    out
}

/// A PGM (gray) or PPM (color) file, in binary.
pub fn write_pnm(width: u32, height: u32, gray: bool, pixels: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "{}\n{width} {height}\n255\n",
        if gray { "P5" } else { "P6" }
    )
    .into_bytes();
    out.extend_from_slice(pixels);
    out
}

/// A TIFF of one page, compressed with Deflate: gray or RGB samples, with the
/// alpha as an extra sample (not multiplied into the colors) if given.
pub fn write_tiff(
    width: u32,
    height: u32,
    gray: bool,
    pixels: &[u8],
    alpha: Option<&[u8]>,
    dpi: Option<u16>,
) -> Vec<u8> {
    let colors = if gray { 1 } else { 3 };
    let samples = colors + usize::from(alpha.is_some());
    let interleaved: Vec<u8> = match alpha {
        None => pixels.to_vec(),
        Some(alpha) => pixels
            .chunks(colors)
            .zip(alpha)
            .flat_map(|(color, &a)| color.iter().copied().chain(std::iter::once(a)))
            .collect(),
    };
    let data = deflate_zlib(&interleaved, 6);
    // The header, the data, then the values that don't fit in an entry, then
    // the directory.
    let mut out = b"II*\0".to_vec();
    out.extend_from_slice(&0u32.to_le_bytes());
    let data_at = out.len() as u32;
    out.extend_from_slice(&data);
    if out.len() % 2 == 1 {
        out.push(0);
    }
    let bits_at = out.len() as u32;
    for _ in 0..samples {
        out.extend_from_slice(&8u16.to_le_bytes());
    }
    let resolution_at = out.len() as u32;
    out.extend_from_slice(&u32::from(dpi.unwrap_or(72)).to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    let directory = out.len() as u32;
    out[4..8].copy_from_slice(&directory.to_le_bytes());
    // (tag, type, count, value): type 3 is SHORT, 4 LONG and 5 RATIONAL.
    let mut entries: Vec<(u16, u16, u32, u32)> = vec![
        (256, 4, 1, width),
        (257, 4, 1, height),
        (
            258,
            3,
            samples as u32,
            if samples <= 2 {
                8 | if samples == 2 { 8 << 16 } else { 0 }
            } else {
                bits_at
            },
        ),
        (259, 3, 1, 8),
        (262, 3, 1, if gray { 1 } else { 2 }),
        (273, 4, 1, data_at),
        (277, 3, 1, samples as u32),
        (278, 4, 1, height),
        (279, 4, 1, data.len() as u32),
        (282, 5, 1, resolution_at),
        (283, 5, 1, resolution_at),
        (296, 3, 1, 2),
    ];
    if alpha.is_some() {
        // An unassociated alpha.
        entries.push((338, 3, 1, 2));
    }
    entries.sort_by_key(|entry| entry.0);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, kind, count, value) in entries {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}
