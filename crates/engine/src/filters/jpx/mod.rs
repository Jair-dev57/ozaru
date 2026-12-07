//! A JPEG 2000 decoder (ITU-T T.800 | ISO/IEC 15444-1), for `/JPXDecode`.

mod dwt;
mod t1;
mod t2;

use self::dwt::{Band, synthesize_level};
use self::t1::{Style, decode_block};
use self::t2::{
    CodeBlock, CodingStyle, Quantization, Resolution, Subband, read_packet, tile_component,
};
use crate::base::{Error, ErrorKind, Limit, Limits, Result};

/// The most code-blocks a picture may have.
const MAX_BLOCKS: usize = 1 << 20;
/// The most tiles.
const MAX_TILES: usize = 1 << 16;
/// The most components.
const MAX_COMPONENTS: usize = 256;

/// The colors of a JPEG 2000 picture, as its JP2 header says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JpxColor {
    Gray,
    Rgb,
    Cmyk,
    /// Not said, or not one of these: the components are as they are.
    Unknown,
}

/// A JPEG 2000 picture, decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JpxImage {
    pub width: usize,
    pub height: usize,
    /// The color components of each pixel: 1, 3 or 4, or as many as it has.
    pub components: usize,
    /// The samples of the color components, 8 bits each, one pixel after the
    /// other, rows from the top.
    pub data: Vec<u8>,
    /// An opacity channel, if the picture has one.
    pub alpha: Option<Vec<u8>>,
    pub color: JpxColor,
}

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidJpxData, 0)
}

fn unsupported() -> Error {
    Error::new(ErrorKind::UnsupportedFilter, 0)
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

// What the JP2 boxes say besides the codestream.
#[derive(Default)]
struct Header {
    color: Option<JpxColor>,
    ycc: bool,
    // Palette: its entries for each output channel, and their depths.
    palette: Option<(Vec<Vec<u32>>, Vec<u32>)>,
    // Component mapping: for each channel, (component, from the palette, column).
    mapping: Vec<(usize, bool, usize)>,
    // Channel definitions: (channel, type, association).
    definitions: Vec<(usize, u16, u16)>,
}

// The boxes of `data` from `at` to `end`: (type, start of contents, end).
fn boxes(data: &[u8], mut at: usize, end: usize) -> Vec<([u8; 4], usize, usize)> {
    let mut found = Vec::new();
    while at + 8 <= end {
        let Some(length) = u32_at(data, at) else {
            break;
        };
        let kind: [u8; 4] = data[at + 4..at + 8].try_into().expect("four bytes");
        let (start, stop) = match length {
            0 => (at + 8, end),
            1 => {
                let Some(high) = u32_at(data, at + 8) else {
                    break;
                };
                let Some(low) = u32_at(data, at + 12) else {
                    break;
                };
                let long = (u64::from(high) << 32 | u64::from(low)) as usize;
                (at + 16, at.saturating_add(long))
            }
            n => (at + 8, at.saturating_add(n as usize)),
        };
        // The header of a long box may not fit in what is left.
        if start > end {
            break;
        }
        if stop < start || stop > end {
            found.push((kind, start, end));
            break;
        }
        found.push((kind, start, stop));
        at = stop;
    }
    found
}

// The codestream of a JP2 file, and what its header says; a codestream alone
// is given as it is.
fn read_jp2(data: &[u8]) -> Result<(&[u8], Header)> {
    if data.starts_with(&[0xFF, 0x4F]) {
        return Ok((data, Header::default()));
    }
    let mut header = Header::default();
    let mut codestream = None;
    for (kind, start, end) in boxes(data, 0, data.len()) {
        match &kind {
            b"jp2h" => {
                for (kind, start, end) in boxes(data, start, end) {
                    let body = &data[start..end];
                    match &kind {
                        b"colr" if body.first() == Some(&1) => {
                            header.color = match u32_at(body, 3) {
                                Some(16 | 20 | 21) => Some(JpxColor::Rgb),
                                Some(17) => Some(JpxColor::Gray),
                                Some(12) => Some(JpxColor::Cmyk),
                                Some(18 | 24) => {
                                    header.ycc = true;
                                    Some(JpxColor::Rgb)
                                }
                                _ => Some(JpxColor::Unknown),
                            };
                        }
                        b"pclr" => {
                            let entries = usize::from(u16_at(body, 0).unwrap_or(0));
                            let channels = usize::from(*body.get(2).unwrap_or(&0));
                            let depths: Vec<u32> = (0..channels)
                                .map(|i| {
                                    u32::from(body.get(3 + i).copied().unwrap_or(7) & 0x7F) + 1
                                })
                                .collect();
                            let mut at = 3 + channels;
                            let mut columns = vec![Vec::with_capacity(entries); channels];
                            for _ in 0..entries.min(4096) {
                                for (c, &depth) in depths.iter().enumerate() {
                                    let bytes = depth.div_ceil(8) as usize;
                                    let mut value = 0u32;
                                    for i in 0..bytes {
                                        value = value << 8
                                            | u32::from(body.get(at + i).copied().unwrap_or(0));
                                    }
                                    at += bytes;
                                    columns[c].push(value);
                                }
                            }
                            header.palette = Some((columns, depths));
                        }
                        b"cmap" => {
                            header.mapping = body
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .map(|c| {
                                    (
                                        usize::from(u16::from_be_bytes([c[0], c[1]])),
                                        c[2] == 1,
                                        usize::from(c[3]),
                                    )
                                })
                                .collect();
                        }
                        b"cdef" => {
                            let count = usize::from(u16_at(body, 0).unwrap_or(0));
                            header.definitions = (0..count)
                                .filter_map(|i| {
                                    let at = 2 + i * 6;
                                    Some((
                                        usize::from(u16_at(body, at)?),
                                        u16_at(body, at + 2)?,
                                        u16_at(body, at + 4)?,
                                    ))
                                })
                                .collect();
                        }
                        _ => {}
                    }
                }
            }
            b"jp2c" => {
                codestream = Some(&data[start..end]);
                break;
            }
            _ => {}
        }
    }
    Ok((codestream.ok_or_else(invalid)?, header))
}

#[derive(Debug, Clone, Copy)]
struct Component {
    precision: u32,
    signed: bool,
    dx: usize,
    dy: usize,
}

#[derive(Clone)]
struct TileStyle {
    // The style common to all components, as COD gives it.
    progression: u8,
    layers: u32,
    mct: bool,
    coding: Vec<CodingStyle>,
    quantization: Vec<Quantization>,
    roi: Vec<u32>,
}

// Reads the coding style of COD (or COC, without the parts in `cod`).
fn read_coding(body: &[u8], cod: bool) -> Option<(CodingStyle, u8, u32, bool)> {
    let scod = *body.first()?;
    let (mut at, progression, layers, mct) = if cod {
        (
            4,
            *body.get(1)?,
            u32::from(u16_at(body, 2)?),
            *body.get(4)? != 0,
        )
    } else {
        (0, 0, 0, false)
    };
    if cod {
        at = 5;
    } else {
        at += 1;
    }
    let levels = u32::from(*body.get(at)?);
    let block_width = u32::from(*body.get(at + 1)?) + 2;
    let block_height = u32::from(*body.get(at + 2)?) + 2;
    let style = Style::from_byte(*body.get(at + 3)?);
    let reversible = *body.get(at + 4)? == 1;
    if levels > 32 || block_width > 10 || block_height > 10 || block_width + block_height > 12 {
        return None;
    }
    let precincts = if scod & 1 != 0 {
        (0..=levels as usize)
            .map(|r| {
                body.get(at + 5 + r)
                    .map(|&b| (u32::from(b & 0x0F), u32::from(b >> 4)))
            })
            .collect::<Option<Vec<_>>>()?
    } else {
        vec![(15, 15); levels as usize + 1]
    };
    Some((
        CodingStyle {
            levels,
            block_width,
            block_height,
            style,
            reversible,
            precincts,
            uses_sop: scod & 2 != 0,
            uses_eph: scod & 4 != 0,
        },
        progression,
        layers,
        mct,
    ))
}

fn read_quantization(body: &[u8]) -> Option<Quantization> {
    let sq = *body.first()?;
    let guard = u32::from(sq >> 5);
    let kind = sq & 0x1F;
    let steps = match kind {
        0 => body[1..].iter().map(|&b| (u32::from(b >> 3), 0)).collect(),
        1 | 2 => body[1..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| {
                let value = u16::from_be_bytes([c[0], c[1]]);
                (u32::from(value >> 11), u32::from(value & 0x7FF))
            })
            .collect(),
        _ => return None,
    };
    Some(Quantization {
        guard,
        derived: kind == 1,
        steps,
    })
}

// Applies a COD, COC, QCD, QCC or RGN marker to `style`.
fn apply_marker(style: &mut TileStyle, marker: u8, body: &[u8], components: usize) -> Result<()> {
    let component = |at: usize| -> Option<usize> {
        if components < 257 {
            body.get(at).map(|&b| usize::from(b))
        } else {
            u16_at(body, at).map(usize::from)
        }
    };
    let skip = if components < 257 { 1 } else { 2 };
    match marker {
        0x52 => {
            let (coding, progression, layers, mct) = read_coding(body, true).ok_or_else(invalid)?;
            style.progression = progression;
            style.layers = layers.max(1);
            style.mct = mct;
            style.coding = vec![coding; components];
        }
        0x53 => {
            let c = component(0).ok_or_else(invalid)?;
            let mut rest = vec![*body.get(skip).ok_or_else(invalid)?];
            rest.extend_from_slice(body.get(skip + 1..).ok_or_else(invalid)?);
            let (coding, ..) = read_coding(&rest, false).ok_or_else(invalid)?;
            if let Some(slot) = style.coding.get_mut(c) {
                *slot = coding;
            }
        }
        0x5C => {
            let quantization = read_quantization(body).ok_or_else(invalid)?;
            style.quantization = vec![quantization; components];
        }
        0x5D => {
            let c = component(0).ok_or_else(invalid)?;
            let quantization =
                read_quantization(body.get(skip..).ok_or_else(invalid)?).ok_or_else(invalid)?;
            if let Some(slot) = style.quantization.get_mut(c) {
                *slot = quantization;
            }
        }
        0x5E => {
            let c = component(0).ok_or_else(invalid)?;
            if body.get(skip) != Some(&0) {
                return Err(unsupported());
            }
            let shift = u32::from(*body.get(skip + 1).ok_or_else(invalid)?);
            if let Some(slot) = style.roi.get_mut(c) {
                *slot = shift;
            }
        }
        // Progression order changes and packed headers aren't read.
        0x5F..=0x61 => return Err(unsupported()),
        _ => {}
    }
    Ok(())
}

/// Decodes a JPEG 2000 file (JP2) or codestream (J2K), as `/JPXDecode` holds.
///
/// It is an `InvalidJpxData` error if there is no codestream or its headers are
/// damaged, an `UnsupportedFilter` error for progression order changes,
/// packed packet headers and regions of interest other than the maximum
/// shift, and a `LimitExceeded` error past `limits.max_decoded_length`
/// samples. Data cut short or damaged gives what was decoded.
pub fn decode_jpx(data: &[u8], limits: Limits) -> Result<JpxImage> {
    let (stream, header) = read_jp2(data)?;
    if !stream.starts_with(&[0xFF, 0x4F, 0xFF, 0x51]) {
        return Err(invalid());
    }
    // SIZ.
    let siz = &stream[4..];
    let length = usize::from(u16_at(siz, 0).ok_or_else(invalid)?);
    let siz = siz.get(..length).ok_or_else(invalid)?;
    let field = |at: usize| u32_at(siz, at).map(|v| v as usize).ok_or_else(invalid);
    let (xsiz, ysiz, xo, yo) = (field(4)?, field(8)?, field(12)?, field(16)?);
    let (xt, yt, xto, yto) = (field(20)?, field(24)?, field(28)?, field(32)?);
    let count = usize::from(u16_at(siz, 36).ok_or_else(invalid)?);
    if xsiz <= xo
        || ysiz <= yo
        || xt == 0
        || yt == 0
        || count == 0
        || count > MAX_COMPONENTS
        || xto > xo
        || yto > yo
    {
        return Err(invalid());
    }
    let components: Vec<Component> = (0..count)
        .map(|c| {
            let at = 38 + c * 3;
            let s = *siz.get(at)?;
            Some(Component {
                precision: u32::from(s & 0x7F) + 1,
                signed: s & 0x80 != 0,
                dx: usize::from(*siz.get(at + 1)?).max(1),
                dy: usize::from(*siz.get(at + 2)?).max(1),
            })
        })
        .collect::<Option<_>>()
        .ok_or_else(invalid)?;
    if components.iter().any(|c| c.precision > 30) {
        return Err(unsupported());
    }
    let (width, height) = (xsiz - xo, ysiz - yo);
    if width.saturating_mul(height).saturating_mul(count) > limits.max_decoded_length {
        return Err(Error::new(
            ErrorKind::LimitExceeded(Limit::DecodedLength),
            0,
        ));
    }
    let tiles_x = (xsiz - xto).div_ceil(xt);
    let tiles_y = (ysiz - yto).div_ceil(yt);
    if tiles_x.saturating_mul(tiles_y) > MAX_TILES {
        return Err(invalid());
    }
    // The main header, then the tile-parts.
    let mut main = TileStyle {
        progression: 0,
        layers: 1,
        mct: false,
        coding: Vec::new(),
        quantization: Vec::new(),
        roi: vec![0; count],
    };
    let mut at = 4 + length;
    let mut tiles: Vec<Option<(TileStyle, Vec<u8>)>> = vec![None; tiles_x * tiles_y];
    while let Some(marker) = u16_at(stream, at) {
        if marker == 0xFFD9 {
            break;
        }
        if marker == 0xFF90 {
            // SOT: the tile, the length of the tile-part.
            let index = usize::from(u16_at(stream, at + 4).ok_or_else(invalid)?);
            let part_length = u32_at(stream, at + 6).ok_or_else(invalid)? as usize;
            let end = if part_length == 0 {
                stream.len()
            } else {
                (at + part_length).min(stream.len())
            };
            let tile = tiles.get_mut(index).ok_or_else(invalid)?;
            let (style, data) = tile.get_or_insert_with(|| (main.clone(), Vec::new()));
            let mut cursor = at + 12;
            while let Some(marker) = u16_at(stream, cursor) {
                if marker == 0xFF93 {
                    cursor += 2;
                    break;
                }
                let length = usize::from(u16_at(stream, cursor + 2).ok_or_else(invalid)?);
                let body = stream
                    .get(cursor + 4..cursor + 2 + length)
                    .ok_or_else(invalid)?;
                apply_marker(style, marker as u8, body, count)?;
                cursor += 2 + length;
            }
            data.extend_from_slice(stream.get(cursor..end).unwrap_or(&[]));
            if end <= at {
                break;
            }
            at = end;
            continue;
        }
        if marker >> 8 != 0xFF {
            break;
        }
        let length = usize::from(u16_at(stream, at + 2).ok_or_else(invalid)?);
        let body = stream.get(at + 4..at + 2 + length).ok_or_else(invalid)?;
        apply_marker(&mut main, marker as u8, body, count)?;
        at += 2 + length;
    }
    if main.coding.is_empty() || main.quantization.is_empty() {
        return Err(invalid());
    }
    // The planes of each component, in its own coordinates.
    let planes_size: Vec<(usize, usize, usize, usize)> = components
        .iter()
        .map(|c| {
            (
                xo.div_ceil(c.dx),
                yo.div_ceil(c.dy),
                xsiz.div_ceil(c.dx),
                ysiz.div_ceil(c.dy),
            )
        })
        .collect();
    let mut planes: Vec<Vec<f32>> = planes_size
        .iter()
        .map(|&(x0, y0, x1, y1)| vec![0.0; (x1 - x0) * (y1 - y0)])
        .collect();
    let mut blocks_left = MAX_BLOCKS;
    let max_bits = (limits.max_decoded_length as u64).saturating_mul(64);
    // The tiles with their packets read.
    let mut read: Vec<(TileStyle, Vec<TileComponent>)> = Vec::new();
    for (index, tile) in tiles.into_iter().enumerate() {
        let Some((style, data)) = tile else { continue };
        let (p, q) = (index % tiles_x, index / tiles_x);
        let tx0 = (xto + p * xt).max(xo);
        let ty0 = (yto + q * yt).max(yo);
        let tx1 = (xto + (p + 1) * xt).min(xsiz);
        let ty1 = (yto + (q + 1) * yt).min(ysiz);
        if tx1 <= tx0 || ty1 <= ty0 {
            continue;
        }
        let mut tile_components = Vec::with_capacity(count);
        for (c, component) in components.iter().enumerate() {
            let bounds = (
                tx0.div_ceil(component.dx),
                ty0.div_ceil(component.dy),
                tx1.div_ceil(component.dx),
                ty1.div_ceil(component.dy),
            );
            let coding = style.coding.get(c).ok_or_else(invalid)?;
            let quantization = style.quantization.get(c).ok_or_else(invalid)?;
            let resolutions = tile_component(
                bounds,
                coding,
                quantization,
                component.precision,
                style.roi[c],
                &mut blocks_left,
            )
            .ok_or_else(|| Error::new(ErrorKind::LimitExceeded(Limit::DecodedLength), 0))?;
            tile_components.push((bounds, resolutions));
        }
        read_packets(
            &data,
            &style,
            &components,
            &mut tile_components,
            (tx0, ty0, tx1, ty1),
        );
        read.push((style, tile_components));
    }
    // Tier 1 for every code-block of every tile at once, then the wavelets
    // of each component of each tile, each on the next core free.
    let decoded = decode_blocks(&read, max_bits);
    let tasks: Vec<(usize, usize, Vec<Decoded<'_>>)> = decoded
        .into_iter()
        .enumerate()
        .flat_map(|(t, by_component)| {
            by_component
                .into_iter()
                .enumerate()
                .map(move |(c, blocks)| (t, c, blocks))
        })
        .collect();
    let results = in_parallel(tasks, |(t, c, blocks)| {
        let (style, tile_components) = &read[t];
        let (bounds, resolutions) = &tile_components[c];
        (
            t,
            c,
            reconstruct(bounds, resolutions, &style.coding[c], blocks),
        )
    });
    let mut samples: Vec<Vec<Vec<f32>>> = read
        .iter()
        .map(|(_, comps)| vec![Vec::new(); comps.len()])
        .collect();
    for (t, c, values) in results {
        samples[t][c] = values;
    }
    for ((style, tile_components), mut samples) in read.iter().zip(samples) {
        // The inverse component transform.
        if style.mct
            && count >= 3
            && samples[0].len() == samples[1].len()
            && samples[1].len() == samples[2].len()
        {
            let reversible = style.coding[0].reversible;
            for i in 0..samples[0].len() {
                let (y, cb, cr) = (samples[0][i], samples[1][i], samples[2][i]);
                let (r, g, b) = if reversible {
                    let g = y - ((cb + cr) / 4.0).floor();
                    (cr + g, g, cb + g)
                } else {
                    (
                        y + 1.402 * cr,
                        y - 0.344_136 * cb - 0.714_136 * cr,
                        y + 1.772 * cb,
                    )
                };
                samples[0][i] = r;
                samples[1][i] = g;
                samples[2][i] = b;
            }
        }
        for (c, ((bounds, _), tile_samples)) in tile_components.iter().zip(samples).enumerate() {
            let (px0, py0, px1, _) = planes_size[c];
            let plane_width = px1 - px0;
            let (x0, y0, x1, y1) = *bounds;
            let w = x1 - x0;
            if tile_samples.len() != w * (y1 - y0) {
                continue;
            }
            for y in y0..y1 {
                let row = (y - py0) * plane_width;
                planes[c][row + x0 - px0..row + x1 - px0]
                    .copy_from_slice(&tile_samples[(y - y0) * w..(y - y0 + 1) * w]);
            }
        }
    }
    Ok(assemble(
        &planes,
        &planes_size,
        &components,
        &header,
        (xo, yo, width, height),
    ))
}

// A component of a tile: its bounds in its own coordinates, and its
// resolutions.
type TileComponent = ((usize, usize, usize, usize), Vec<Resolution>);

// The most packets of a tile read, against damaged headers.
const MAX_PACKETS: usize = 1 << 22;

// Reads the packets of a tile in its progression order, until its data ends.
fn read_packets(
    data: &[u8],
    style: &TileStyle,
    components: &[Component],
    tile: &mut [TileComponent],
    bounds: (usize, usize, usize, usize),
) {
    let layers = style.layers;
    let counts: Vec<Vec<usize>> = tile
        .iter()
        .map(|(_, resolutions)| resolutions.iter().map(|r| r.precincts.len()).collect())
        .collect();
    let max_resolution = counts.iter().map(Vec::len).max().unwrap_or(0);
    // The packets in order: (component, resolution, precinct, layer).
    let mut order: Vec<(usize, usize, usize, u32)> = Vec::new();
    let push = |order: &mut Vec<(usize, usize, usize, u32)>, item| {
        if order.len() < MAX_PACKETS {
            order.push(item);
        }
    };
    let precincts = |c: usize, r: usize| counts[c].get(r).copied().unwrap_or(0);
    match style.progression {
        // Layer, resolution, component, position.
        0 => {
            for l in 0..layers {
                for r in 0..max_resolution {
                    for c in 0..counts.len() {
                        for p in 0..precincts(c, r) {
                            push(&mut order, (c, r, p, l));
                        }
                    }
                }
            }
        }
        // Resolution, layer, component, position.
        1 => {
            for r in 0..max_resolution {
                for l in 0..layers {
                    for c in 0..counts.len() {
                        for p in 0..precincts(c, r) {
                            push(&mut order, (c, r, p, l));
                        }
                    }
                }
            }
        }
        // Resolution, position, component, layer; position, component,
        // resolution, layer; component, position, resolution, layer.
        2..=4 => {
            let positions = positions(components, tile, bounds);
            let add = |order: &mut Vec<_>, c: usize, r: usize, p: usize| {
                for l in 0..layers {
                    push(order, (c, r, p, l));
                }
            };
            match style.progression {
                2 => {
                    for r in 0..max_resolution {
                        for &(_, _, c, rr, p) in &positions {
                            if rr == r {
                                add(&mut order, c, r, p);
                            }
                        }
                    }
                }
                3 => {
                    for &(_, _, c, r, p) in &positions {
                        add(&mut order, c, r, p);
                    }
                }
                _ => {
                    for c in 0..counts.len() {
                        for &(_, _, cc, r, p) in &positions {
                            if cc == c {
                                add(&mut order, c, r, p);
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }
    let mut at = 0;
    for (c, r, p, l) in order {
        let coding = &style.coding[c];
        let Some(resolution) = tile[c].1.get_mut(r) else {
            continue;
        };
        if read_packet(data, &mut at, resolution, p, l, coding).is_none() {
            return;
        }
    }
}

// The precincts of a tile by the position of their top left corner on the
// reference grid, then component, then resolution (B.12.1.3).
fn positions(
    components: &[Component],
    tile: &[TileComponent],
    bounds: (usize, usize, usize, usize),
) -> Vec<(usize, usize, usize, usize, usize)> {
    let (tx0, ty0, _, _) = bounds;
    let mut found = Vec::new();
    for (c, (_, resolutions)) in tile.iter().enumerate() {
        let levels = resolutions.len() - 1;
        for (r, resolution) in resolutions.iter().enumerate() {
            let shift = levels - r;
            for py in 0..resolution.down {
                for px in 0..resolution.across {
                    // The corner of the precinct in the resolution, then on the
                    // reference grid, the tile's corner for the first ones.
                    let rx = (((resolution.x0 >> resolution.precinct_width) + px)
                        << resolution.precinct_width)
                        .max(resolution.x0);
                    let ry = (((resolution.y0 >> resolution.precinct_height) + py)
                        << resolution.precinct_height)
                        .max(resolution.y0);
                    let gx = ((rx << shift) * components[c].dx).max(tx0);
                    let gy = ((ry << shift) * components[c].dy).max(ty0);
                    found.push((gy, gx, c, r, py * resolution.across + px));
                }
            }
        }
    }
    // By position (y then x), then component, then resolution.
    found.sort_by_key(|&(y, x, c, r, _)| (y, x, c, r));
    found
}

// The coefficients of a code-block, row by row: tier 1 and the
// dequantization.
fn block_values(
    block: &CodeBlock,
    band: &Subband,
    coding: &CodingStyle,
    roi: u32,
    max_bits: u64,
) -> Vec<f32> {
    let (bw, bh) = (block.x1 - block.x0, block.y1 - block.y0);
    let top = band.planes - 1 - block.zero_planes;
    let decoded = decode_block(
        bw,
        bh,
        &block.segments,
        top,
        band.orientation,
        coding.style,
        max_bits,
    );
    let mut values = vec![0.0f32; bw * bh];
    for y in 0..bh {
        for x in 0..bw {
            let m = decoded.magnitude[y * bw + x];
            if m == 0 {
                continue;
            }
            // Halfway into the planes not decoded for this sample; exact when a
            // reversible one is decoded to plane 0.
            let known = u32::from(decoded.known[y * bw + x]);
            let whole = f64::from(m >> 1);
            let mut magnitude = if coding.reversible && known == 0 {
                whole
            } else if coding.reversible {
                whole + f64::from(1u32 << (known - 1))
            } else {
                whole + f64::from(1u32 << known) / 2.0
            };
            if roi > 0 && magnitude >= f64::from(1u32 << roi.min(30)) {
                magnitude /= f64::from(1u32 << roi.min(30));
            }
            let mut value = if coding.reversible {
                magnitude
            } else {
                magnitude * f64::from(band.step)
            };
            if decoded.negative(x, y) {
                value = -value;
            }
            values[y * bw + x] = value as f32;
        }
    }
    values
}

// A code-block decoded: its resolution, its subband, where it is, and its
// coefficients.
type Decoded<'t> = (usize, usize, &'t CodeBlock, &'t Subband, Vec<f32>);

// Runs `work` on each of `items` on every core, each taking the next item
// left, and gives the results in no particular order.
fn in_parallel<T: Send, R: Send>(items: Vec<T>, work: impl Fn(T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(items.len())
        .max(1);
    if threads == 1 {
        return items.into_iter().map(work).collect();
    }
    let queue = std::sync::Mutex::new(items.into_iter());
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let (queue, work) = (&queue, &work);
                scope.spawn(move || {
                    let mut mine = Vec::new();
                    loop {
                        let next = queue.lock().ok().and_then(|mut q| q.next());
                        let Some(item) = next else { break };
                        mine.push(work(item));
                    }
                    mine
                })
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .flatten()
            .collect()
    })
}

// The code-blocks of every component of every tile, decoded on every core:
// they don't depend on each other. Grouped by tile, then by component.
fn decode_blocks<'t>(
    tiles: &'t [(TileStyle, Vec<TileComponent>)],
    max_bits: u64,
) -> Vec<Vec<Vec<Decoded<'t>>>> {
    let mut jobs: Vec<(usize, usize, usize, usize, &CodeBlock, &Subband)> = Vec::new();
    for (t, (_, tile)) in tiles.iter().enumerate() {
        for (c, (_, resolutions)) in tile.iter().enumerate() {
            for (r, resolution) in resolutions.iter().enumerate() {
                for (b, band) in resolution.subbands.iter().enumerate() {
                    for block in &band.blocks {
                        let usable = !block.segments.is_empty()
                            && band.planes > block.zero_planes
                            && band.planes - 1 - block.zero_planes <= 30
                            && block.x1 > block.x0
                            && block.y1 > block.y0;
                        if usable {
                            jobs.push((t, c, r, b, block, band));
                        }
                    }
                }
            }
        }
    }
    // Large blocks first, so the last ones to finish are small.
    jobs.sort_by_key(|&(.., block, _)| {
        std::cmp::Reverse((block.x1 - block.x0) * (block.y1 - block.y0))
    });
    let done = in_parallel(jobs, |(t, c, r, b, block, band)| {
        let style = &tiles[t].0;
        let values = block_values(block, band, &style.coding[c], style.roi[c], max_bits);
        (t, c, (r, b, block, band, values))
    });
    let mut grouped: Vec<Vec<Vec<Decoded<'t>>>> = tiles
        .iter()
        .map(|(_, tile)| (0..tile.len()).map(|_| Vec::new()).collect())
        .collect();
    for (t, c, item) in done {
        grouped[t][c].push(item);
    }
    grouped
}

// The samples of a tile-component from its decoded code-blocks: placed in
// their subbands, then the inverse wavelet transform.
fn reconstruct(
    bounds: &(usize, usize, usize, usize),
    resolutions: &[Resolution],
    coding: &CodingStyle,
    decoded: Vec<Decoded<'_>>,
) -> Vec<f32> {
    let mut bands: Vec<Vec<Band<f32>>> = resolutions
        .iter()
        .map(|resolution| {
            resolution
                .subbands
                .iter()
                .map(|band| {
                    let (w, h) = (band.x1 - band.x0, band.y1 - band.y0);
                    Band {
                        width: w,
                        height: h,
                        data: vec![0.0f32; w * h],
                    }
                })
                .collect()
        })
        .collect();
    for (r, b, block, band, block_values) in decoded {
        let target = &mut bands[r][b];
        let bw = block.x1 - block.x0;
        if block_values.len() != bw * (block.y1 - block.y0) {
            continue;
        }
        for (y, row) in block_values.chunks(bw).enumerate() {
            let start = (block.y0 - band.y0 + y) * target.width + block.x0 - band.x0;
            target.data[start..start + bw].copy_from_slice(row);
        }
    }
    // The wavelets, from the lowest resolution up.
    let mut image = bands[0][0].clone();
    for (r, resolution) in resolutions.iter().enumerate().skip(1) {
        let [hl, lh, hh] = [&bands[r][0], &bands[r][1], &bands[r][2]];
        let (x0, y0, x1, y1) = (resolution.x0, resolution.y0, resolution.x1, resolution.y1);
        image = synthesize_level(&image, hl, lh, hh, x0, y0, x1, y1, coding.reversible);
    }
    let (x0, y0, x1, y1) = *bounds;
    let mut data = image.data;
    data.resize((x1 - x0) * (y1 - y0), 0.0);
    data
}

// The picture from the planes of its components: shifted to unsigned, to 8
// bits, at the size of the picture, through the palette, with the alpha
// apart.
fn assemble(
    planes: &[Vec<f32>],
    sizes: &[(usize, usize, usize, usize)],
    components: &[Component],
    header: &Header,
    image: (usize, usize, usize, usize),
) -> JpxImage {
    let (xo, yo, width, height) = image;
    // The usual picture, of 8-bit components at its size without a palette or
    // alpha, straight to its pixels, a band of rows on each core.
    let plain = header.palette.is_none()
        && header.definitions.is_empty()
        && !header.ycc
        && !components.is_empty()
        && components.iter().enumerate().all(|(c, component)| {
            component.dx == 1
                && component.dy == 1
                && component.precision == 8
                && planes[c].len() == width * height
        });
    if plain {
        let count = components.len();
        let mut data = vec![0u8; width * height * count];
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(height)
            .max(1);
        let rows = height.div_ceil(threads);
        std::thread::scope(|scope| {
            for (band, out) in data.chunks_mut(rows * width * count).enumerate() {
                scope.spawn(move || {
                    let start = band * rows * width;
                    for (i, pixel) in out.chunks_mut(count).enumerate() {
                        for (c, sample) in pixel.iter_mut().enumerate() {
                            let shift = if components[c].signed { 0.0 } else { 128.0 };
                            *sample =
                                (planes[c][start + i] + shift).round().clamp(0.0, 255.0) as u8;
                        }
                    }
                });
            }
        });
        let color = header.color.unwrap_or(match count {
            1 => JpxColor::Gray,
            3 => JpxColor::Rgb,
            4 => JpxColor::Cmyk,
            _ => JpxColor::Unknown,
        });
        return JpxImage {
            width,
            height,
            components: count,
            data,
            alpha: None,
            color,
        };
    }
    // Each component at the size of the picture, as whole numbers.
    let full: Vec<Vec<u32>> = components
        .iter()
        .enumerate()
        .map(|(c, component)| {
            let (px0, py0, px1, _) = sizes[c];
            let plane_width = px1 - px0;
            let max = (1u64 << component.precision) - 1;
            let shift = if component.signed {
                0.0
            } else {
                (1u64 << (component.precision - 1)) as f32
            };
            let to_whole = |value: f32| (value + shift).round().clamp(0.0, max as f32) as u32;
            // A component of the picture's size is read straight.
            if component.dx == 1 && component.dy == 1 && planes[c].len() == width * height {
                return planes[c].iter().map(|&v| to_whole(v)).collect();
            }
            // A picture that starts between two samples of a component takes the
            // first one before it too, which is the component's first.
            let columns: Vec<usize> = (0..width)
                .map(|x| ((xo + x) / component.dx).saturating_sub(px0))
                .collect();
            let mut out = Vec::with_capacity(width * height);
            for y in 0..height {
                let row = ((yo + y) / component.dy).saturating_sub(py0) * plane_width;
                for &sx in &columns {
                    out.push(to_whole(planes[c].get(row + sx).copied().unwrap_or(0.0)));
                }
            }
            out
        })
        .collect();
    // Channels: through the palette and mapping if there is one.
    let mut channels: Vec<(Vec<u32>, u32)> = Vec::new();
    match (&header.palette, header.mapping.is_empty()) {
        (Some((columns, depths)), false) => {
            for &(component, from_palette, column) in &header.mapping {
                let Some(source) = full.get(component) else {
                    continue;
                };
                if from_palette {
                    let Some(entries) = columns.get(column) else {
                        continue;
                    };
                    let values = source
                        .iter()
                        .map(|&i| entries.get(i as usize).copied().unwrap_or(0))
                        .collect();
                    channels.push((values, depths[column]));
                } else {
                    channels.push((source.clone(), components[component].precision));
                }
            }
        }
        _ => {
            for (c, values) in full.into_iter().enumerate() {
                channels.push((values, components[c].precision));
            }
        }
    }
    // The opacity channel, from the channel definitions.
    let alpha_channel = header
        .definitions
        .iter()
        .find(|&&(_, kind, _)| kind == 1 || kind == 2)
        .map(|&(channel, _, _)| channel)
        .filter(|&channel| channel < channels.len());
    let to8 = |value: u32, precision: u32| -> u8 {
        if precision >= 8 {
            (value >> (precision - 8)) as u8
        } else {
            ((value * 255 + ((1 << precision) - 1) / 2) / ((1 << precision) - 1)) as u8
        }
    };
    let alpha = alpha_channel.map(|channel| {
        let (values, precision) = &channels[channel];
        values
            .iter()
            .map(|&v| to8(v, *precision))
            .collect::<Vec<u8>>()
    });
    let color_channels: Vec<&(Vec<u32>, u32)> = channels
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != alpha_channel)
        .map(|(_, c)| c)
        .collect();
    let count = color_channels.len().max(1);
    let mut data = Vec::with_capacity(width * height * count);
    for i in 0..width * height {
        for (values, precision) in &color_channels {
            data.push(to8(values[i], *precision));
        }
    }
    let mut color = header.color.unwrap_or(match count {
        1 => JpxColor::Gray,
        3 => JpxColor::Rgb,
        4 => JpxColor::Cmyk,
        _ => JpxColor::Unknown,
    });
    // sYCC is turned into RGB.
    if header.ycc && count == 3 {
        for pixel in data.as_chunks_mut::<3>().0 {
            let [y, cb, cr] = [pixel[0], pixel[1], pixel[2]].map(f32::from);
            let (cb, cr) = (cb - 128.0, cr - 128.0);
            pixel[0] = (y + 1.402 * cr).round().clamp(0.0, 255.0) as u8;
            pixel[1] = (y - 0.344_136 * cb - 0.714_136 * cr)
                .round()
                .clamp(0.0, 255.0) as u8;
            pixel[2] = (y + 1.772 * cb).round().clamp(0.0, 255.0) as u8;
        }
    }
    if color == JpxColor::Unknown && count == 1 {
        color = JpxColor::Gray;
    }
    JpxImage {
        width,
        height,
        components: count,
        data,
        alpha,
        color,
    }
}
