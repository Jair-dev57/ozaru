//! Tier 2: the packets of a tile (ITU-T T.800, Annex B): the geometry of
//! resolutions, subbands, precincts and code-blocks, the packet headers with
//! their tag trees, and the order of the packets.

use super::t1::{Orientation, Segment, Style};

/// Reads the bits of a packet header: most significant first, and after a
/// 0xFF byte the next holds only 7 bits.
pub struct BitReader<'a> {
    data: &'a [u8],
    pub at: usize,
    byte: u8,
    bits: u8,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8], at: usize) -> Self {
        Self {
            data,
            at,
            byte: 0,
            bits: 0,
        }
    }

    pub fn bit(&mut self) -> Option<u32> {
        if self.bits == 0 {
            let previous = self.byte;
            self.byte = *self.data.get(self.at)?;
            self.at += 1;
            self.bits = if previous == 0xFF { 7 } else { 8 };
        }
        self.bits -= 1;
        Some(u32::from((self.byte >> self.bits) & 1))
    }

    pub fn bits(&mut self, count: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            value = value << 1 | self.bit()?;
        }
        Some(value)
    }

    /// Skips to the next byte; a 0xFF at the end is followed by a stuffed byte.
    pub fn align(&mut self) {
        if self.byte == 0xFF {
            self.at += 1;
        }
        self.bits = 0;
        self.byte = 0;
    }
}

/// A tag tree (B.10.2): values at the leaves, each node the least of its
/// children, read from the root down as far as needed.
#[derive(Debug, Clone)]
pub struct TagTree {
    // Levels from the leaves up: (width, height, start in nodes).
    levels: Vec<(usize, usize, usize)>,
    value: Vec<u32>,
    low: Vec<u32>,
    known: Vec<bool>,
}

impl TagTree {
    pub fn new(width: usize, height: usize) -> Self {
        let mut levels = Vec::new();
        let (mut w, mut h, mut start) = (width.max(1), height.max(1), 0);
        loop {
            levels.push((w, h, start));
            start += w * h;
            if w == 1 && h == 1 {
                break;
            }
            w = w.div_ceil(2);
            h = h.div_ceil(2);
        }
        Self {
            levels,
            value: vec![0; start],
            low: vec![0; start],
            known: vec![false; start],
        }
    }

    /// Reads as much as needed to tell whether the leaf `(x, y)` is below
    /// `threshold`: its value if it is, `None` if it isn't yet known to be.
    pub fn decode(
        &mut self,
        reader: &mut BitReader<'_>,
        x: usize,
        y: usize,
        threshold: u32,
    ) -> Option<Option<u32>> {
        // The path from the root to the leaf.
        let path: Vec<usize> = self
            .levels
            .iter()
            .enumerate()
            .map(|(level, &(w, _, start))| start + (y >> level) * w + (x >> level))
            .rev()
            .collect();
        let mut low = 0;
        for node in path.iter().copied() {
            if self.low[node] < low {
                self.low[node] = low;
            }
            while !self.known[node] && self.low[node] < threshold {
                if reader.bit()? == 1 {
                    self.value[node] = self.low[node];
                    self.known[node] = true;
                } else {
                    self.low[node] += 1;
                }
            }
            low = if self.known[node] {
                self.value[node]
            } else {
                self.low[node]
            };
            if !self.known[node] {
                return Some(None);
            }
        }
        let leaf = *path.last().expect("a tree has a leaf");
        Some(self.known[leaf].then_some(self.value[leaf]))
    }
}

/// A code-block: where it is in its subband, and what the packets gave.
#[derive(Debug, Clone)]
pub struct CodeBlock {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
    pub included: bool,
    pub zero_planes: u32,
    pub length_bits: u32,
    pub passes: u32,
    pub segments: Vec<Segment>,
}

/// A precinct of a resolution: the code-blocks of each of its subbands, in
/// a grid, with their tag trees.
#[derive(Debug, Clone)]
pub struct Precinct {
    /// For each subband of the resolution: the grid size, the indexes of its
    /// code-blocks in the subband, and the two tag trees.
    pub bands: Vec<PrecinctBand>,
}

#[derive(Debug, Clone)]
pub struct PrecinctBand {
    pub width: usize,
    pub height: usize,
    pub blocks: Vec<usize>,
    pub inclusion: TagTree,
    pub zero_planes: TagTree,
}

/// A subband of a resolution.
#[derive(Debug, Clone)]
pub struct Subband {
    pub orientation: Orientation,
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
    pub blocks: Vec<CodeBlock>,
    /// The number of magnitude bit planes, Mb.
    pub planes: u32,
    /// The size of a quantization step, for the 9/7 filter.
    pub step: f32,
}

/// A resolution of a tile-component.
#[derive(Debug, Clone)]
pub struct Resolution {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
    /// The exponents of the precinct size.
    pub precinct_width: u32,
    pub precinct_height: u32,
    /// The number of precincts across and down.
    pub across: usize,
    pub down: usize,
    pub subbands: Vec<Subband>,
    pub precincts: Vec<Precinct>,
}

/// The coding style of a component in a tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodingStyle {
    pub levels: u32,
    pub block_width: u32,
    pub block_height: u32,
    pub style: Style,
    pub reversible: bool,
    /// The precinct size exponents of each resolution, from the lowest.
    pub precincts: Vec<(u32, u32)>,
    pub uses_sop: bool,
    pub uses_eph: bool,
}

/// The quantization of a component: the guard bits and, for each subband in
/// order (LL, then HL, LH, HH of each level from the lowest), its exponent
/// and mantissa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quantization {
    pub guard: u32,
    pub derived: bool,
    pub steps: Vec<(u32, u32)>,
}

impl Quantization {
    // The exponent and mantissa of subband `index` at decomposition `level`.
    fn step(&self, index: usize, level: u32, levels: u32) -> (u32, u32) {
        if self.derived {
            let (e, m) = self.steps.first().copied().unwrap_or((0, 0));
            // The exponent of the other subbands follows from that of LL
            // (E-5): one less for each level closer to the image.
            ((e + level).saturating_sub(levels), m)
        } else {
            self.steps.get(index).copied().unwrap_or((0, 0))
        }
    }
}

fn ceil_div(a: usize, b: usize) -> usize {
    a.div_ceil(b)
}

/// The resolutions of a tile-component covering `(x0, y0)` to `(x1, y1)` in
/// its own coordinates, with their subbands, precincts and code-blocks.
/// `None` if it would have more code-blocks than `max_blocks`.
pub fn tile_component(
    bounds: (usize, usize, usize, usize),
    coding: &CodingStyle,
    quantization: &Quantization,
    precision: u32,
    roi_shift: u32,
    max_blocks: &mut usize,
) -> Option<Vec<Resolution>> {
    let (x0, y0, x1, y1) = bounds;
    let levels = coding.levels;
    let mut resolutions = Vec::new();
    let mut band_index = 0;
    for r in 0..=levels {
        let scale = 1usize << (levels - r);
        let (rx0, ry0, rx1, ry1) = (
            ceil_div(x0, scale),
            ceil_div(y0, scale),
            ceil_div(x1, scale),
            ceil_div(y1, scale),
        );
        let (ppx, ppy) = coding
            .precincts
            .get(r as usize)
            .copied()
            .unwrap_or((15, 15));
        let across = if rx1 > rx0 {
            ceil_div(rx1, 1 << ppx) - (rx0 >> ppx)
        } else {
            0
        };
        let down = if ry1 > ry0 {
            ceil_div(ry1, 1 << ppy) - (ry0 >> ppy)
        } else {
            0
        };
        // The subbands: LL at the lowest resolution, then HL, LH and HH.
        let kinds: &[(Orientation, usize, usize)] = if r == 0 {
            &[(Orientation::Ll, 0, 0)]
        } else {
            &[
                (Orientation::Hl, 1, 0),
                (Orientation::Lh, 0, 1),
                (Orientation::Hh, 1, 1),
            ]
        };
        let level = if r == 0 { levels } else { levels - r + 1 };
        let (cbw, cbh) = if r == 0 {
            (coding.block_width.min(ppx), coding.block_height.min(ppy))
        } else {
            (
                coding.block_width.min(ppx.saturating_sub(1)),
                coding.block_height.min(ppy.saturating_sub(1)),
            )
        };
        let mut subbands = Vec::new();
        for &(orientation, xo, yo) in kinds {
            let s = 1usize << level;
            let half = if level == 0 { 0 } else { 1usize << (level - 1) };
            let bx0 = ceil_div(x0.saturating_sub(half * xo), s);
            let by0 = ceil_div(y0.saturating_sub(half * yo), s);
            let bx1 = ceil_div(x1.saturating_sub(half * xo), s);
            let by1 = ceil_div(y1.saturating_sub(half * yo), s);
            let gain = match orientation {
                Orientation::Ll => 0,
                Orientation::Hl | Orientation::Lh => 1,
                Orientation::Hh => 2,
            };
            let (exponent, mantissa) = quantization.step(band_index, level, levels);
            band_index += 1;
            let planes = (quantization.guard + exponent).saturating_sub(1) + roi_shift;
            let range = precision + gain;
            let step =
                (2.0f32).powi(range as i32 - exponent as i32) * (1.0 + mantissa as f32 / 2048.0);
            subbands.push(Subband {
                orientation,
                x0: bx0,
                y0: by0,
                x1: bx1.max(bx0),
                y1: by1.max(by0),
                blocks: Vec::new(),
                planes,
                step,
            });
        }
        // The precincts, and the code-blocks of each subband inside them.
        let mut precincts = Vec::with_capacity(across * down);
        let (pxs, pys) = if r == 0 {
            (ppx, ppy)
        } else {
            (ppx.saturating_sub(1), ppy.saturating_sub(1))
        };
        for py in 0..down {
            for px in 0..across {
                let mut bands = Vec::new();
                for band in subbands.iter_mut() {
                    // The precinct in the coordinates of the subband.
                    let cx0 = (((rx0 >> ppx) + px) << pxs).max(band.x0);
                    let cy0 = (((ry0 >> ppy) + py) << pys).max(band.y0);
                    let cx1 = (((rx0 >> ppx) + px + 1) << pxs).min(band.x1);
                    let cy1 = (((ry0 >> ppy) + py + 1) << pys).min(band.y1);
                    let (gx0, gy0) = (cx0 >> cbw, cy0 >> cbh);
                    let (gw, gh) = if cx1 > cx0 && cy1 > cy0 {
                        (ceil_div(cx1, 1 << cbw) - gx0, ceil_div(cy1, 1 << cbh) - gy0)
                    } else {
                        (0, 0)
                    };
                    if gw * gh > *max_blocks {
                        return None;
                    }
                    *max_blocks -= gw * gh;
                    let mut indexes = Vec::with_capacity(gw * gh);
                    for j in 0..gh {
                        for i in 0..gw {
                            let bx = ((gx0 + i) << cbw).max(cx0);
                            let by = ((gy0 + j) << cbh).max(cy0);
                            let ex = ((gx0 + i + 1) << cbw).min(cx1);
                            let ey = ((gy0 + j + 1) << cbh).min(cy1);
                            indexes.push(band.blocks.len());
                            band.blocks.push(CodeBlock {
                                x0: bx,
                                y0: by,
                                x1: ex,
                                y1: ey,
                                included: false,
                                zero_planes: 0,
                                length_bits: 3,
                                passes: 0,
                                segments: Vec::new(),
                            });
                        }
                    }
                    bands.push(PrecinctBand {
                        width: gw,
                        height: gh,
                        blocks: indexes,
                        inclusion: TagTree::new(gw, gh),
                        zero_planes: TagTree::new(gw, gh),
                    });
                }
                precincts.push(Precinct { bands });
            }
        }
        resolutions.push(Resolution {
            x0: rx0,
            y0: ry0,
            x1: rx1,
            y1: ry1,
            precinct_width: ppx,
            precinct_height: ppy,
            across,
            down,
            subbands,
            precincts,
        });
    }
    Some(resolutions)
}

// The most passes a segment may hold that starts at pass `pass` (Table D.9).
fn segment_limit(style: Style, pass: u32) -> u32 {
    if style.terminate_all {
        1
    } else if style.bypass {
        if pass < 10 {
            10 - pass
        } else if (pass - 10).is_multiple_of(3) {
            2
        } else {
            1
        }
    } else {
        u32::MAX
    }
}

// What a packet gives a code-block: its subband, its index, and for each
// segment it adds to, the segment, the length and the passes.
type Part = (usize, usize, Vec<(usize, usize, u32)>);

/// Reads the packet of `layer` for a precinct of a resolution, at `reader`:
/// its header, then the bytes of its code-blocks. `None` where the data ends.
pub fn read_packet(
    data: &[u8],
    at: &mut usize,
    resolution: &mut Resolution,
    precinct: usize,
    layer: u32,
    coding: &CodingStyle,
) -> Option<()> {
    // A start of packet marker may come first.
    if coding.uses_sop && data.get(*at..*at + 2) == Some(&[0xFF, 0x91]) {
        *at += 6;
    }
    let mut reader = BitReader::new(data, *at);
    // What each code-block gets: (subband, block, [(segment, length, passes)]).
    let mut parts: Vec<Part> = Vec::new();
    if reader.bit()? == 1 {
        let Resolution {
            subbands,
            precincts,
            ..
        } = resolution;
        let precinct = precincts.get_mut(precinct)?;
        for (b, band) in precinct.bands.iter_mut().enumerate() {
            for j in 0..band.height {
                for i in 0..band.width {
                    let index = band.blocks[j * band.width + i];
                    let block = &mut subbands[b].blocks[index];
                    let included = if block.included {
                        reader.bit()? == 1
                    } else {
                        match band.inclusion.decode(&mut reader, i, j, layer + 1)? {
                            Some(value) => value <= layer,
                            None => false,
                        }
                    };
                    if !included {
                        continue;
                    }
                    if !block.included {
                        // The zero bit planes, the whole tree down to the leaf.
                        let mut threshold = 1;
                        loop {
                            if let Some(value) =
                                band.zero_planes.decode(&mut reader, i, j, threshold)?
                            {
                                block.zero_planes = value;
                                break;
                            }
                            threshold += 1;
                            if threshold > 64 {
                                return None;
                            }
                        }
                        block.included = true;
                    }
                    // The number of new passes (Table B.4).
                    let passes = if reader.bit()? == 0 {
                        1
                    } else if reader.bit()? == 0 {
                        2
                    } else {
                        let two = reader.bits(2)?;
                        if two < 3 {
                            3 + two
                        } else {
                            let five = reader.bits(5)?;
                            if five < 31 {
                                6 + five
                            } else {
                                37 + reader.bits(7)?
                            }
                        }
                    };
                    // The length indicator grows by the ones before a zero.
                    while reader.bit()? == 1 {
                        block.length_bits += 1;
                        if block.length_bits > 32 {
                            return None;
                        }
                    }
                    let mut lengths = Vec::new();
                    let mut left = passes;
                    let mut pass = block.passes;
                    // Continue the last segment if it has room.
                    let mut segment = match block.segments.last() {
                        Some(last)
                            if last.passes < segment_limit(coding.style, pass - last.passes) =>
                        {
                            block.segments.len() - 1
                        }
                        _ => {
                            block.segments.push(Segment::default());
                            block.segments.len() - 1
                        }
                    };
                    while left > 0 {
                        let start = pass - block.segments[segment].passes;
                        let room =
                            segment_limit(coding.style, start) - block.segments[segment].passes;
                        let take = room.min(left);
                        let bits = block.length_bits + (31 - take.leading_zeros());
                        let length = reader.bits(bits)? as usize;
                        lengths.push((segment, length, take));
                        block.segments[segment].passes += take;
                        pass += take;
                        left -= take;
                        if left > 0 {
                            block.segments.push(Segment::default());
                            segment = block.segments.len() - 1;
                        }
                    }
                    block.passes = pass;
                    parts.push((b, index, lengths));
                }
            }
        }
    }
    reader.align();
    *at = reader.at;
    if coding.uses_eph && data.get(*at..*at + 2) == Some(&[0xFF, 0x92]) {
        *at += 2;
    }
    for (b, index, lengths) in parts {
        for (segment, length, _) in lengths {
            let end = at.checked_add(length)?;
            let bytes = data.get(*at..end.min(data.len()))?;
            resolution.subbands[b].blocks[index].segments[segment]
                .data
                .extend_from_slice(bytes);
            *at = end;
            if end > data.len() {
                return None;
            }
        }
    }
    Some(())
}
