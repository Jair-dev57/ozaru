//! Tier 1: the coefficients of a code-block from its coding passes (ITU-T
//! T.800, Annex D): the significance propagation, magnitude refinement and
//! cleanup passes, with the MQ coder or raw (the bypass mode).

use crate::filters::jbig2::arithmetic::{Contexts, Decoder};

/// Which kind of subband a code-block is in, for its contexts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Ll,
    /// Horizontally high-pass.
    Hl,
    /// Vertically high-pass.
    Lh,
    Hh,
}

/// The options of the code-block style (Table A.19).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub bypass: bool,
    pub reset: bool,
    pub terminate_all: bool,
    pub vertically_causal: bool,
    pub segmentation_symbols: bool,
}

impl Style {
    pub fn from_byte(byte: u8) -> Self {
        Self {
            bypass: byte & 0x01 != 0,
            reset: byte & 0x02 != 0,
            terminate_all: byte & 0x04 != 0,
            vertically_causal: byte & 0x08 != 0,
            segmentation_symbols: byte & 0x20 != 0,
        }
    }
}

/// A codeword segment: its bytes and how many passes it holds.
#[derive(Debug, Clone, Default)]
pub struct Segment {
    pub data: Vec<u8>,
    pub passes: u32,
}

// The contexts: 0 to 8 significance, 9 to 13 sign, 14 to 16 refinement, 17
// run length and 18 uniform.
const RUN_LENGTH: usize = 17;
const UNIFORM: usize = 18;

// Flags of each sample.
const SIGNIFICANT: u8 = 1;
const VISITED: u8 = 2;
const REFINED: u8 = 4;
const NEGATIVE: u8 = 8;

fn reset(contexts: &mut Contexts) {
    *contexts = Contexts::new(19);
    contexts.set(0, 4);
    contexts.set(RUN_LENGTH, 3);
    contexts.set(UNIFORM, 46);
}

// Reads the bits of a raw segment, most significant first; after a 0xFF byte
// the next has only 7 bits.
struct RawReader<'a> {
    data: &'a [u8],
    at: usize,
    byte: u8,
    bits: u8,
    previous: u8,
}

impl RawReader<'_> {
    fn bit(&mut self) -> u32 {
        if self.bits == 0 {
            self.byte = self.data.get(self.at).copied().unwrap_or(0xFF);
            self.at += 1;
            self.bits = if self.previous == 0xFF { 7 } else { 8 };
            self.previous = self.byte;
        }
        self.bits -= 1;
        u32::from((self.byte >> self.bits) & 1)
    }
}

enum Coder<'r, 'a> {
    Mq(&'r mut Decoder<'a>),
    Raw(&'r mut RawReader<'a>),
}

/// A code-block being decoded: `width` by `height` samples.
pub struct Block {
    width: usize,
    height: usize,
    // With a border of one sample on each side, so neighbors are always there.
    flags: Vec<u8>,
    /// The magnitude of each sample, the bit of plane `p` at `p + 1`.
    pub magnitude: Vec<u32>,
    /// The last plane each significant sample was decoded at: its value is
    /// known to that plane, and is reconstructed halfway into the rest.
    pub known: Vec<u8>,
    style: Style,
    // The significance context for each count of horizontal (0 to 2),
    // vertical (0 to 2) and diagonal (0 to 4) neighbors.
    contexts: [u8; 45],
}

impl Block {
    fn stride(&self) -> usize {
        self.width + 2
    }

    fn at(&self, x: usize, y: usize) -> usize {
        (y + 1) * self.stride() + x + 1
    }

    /// Whether sample `(x, y)` is negative.
    pub fn negative(&self, x: usize, y: usize) -> bool {
        self.flags[self.at(x, y)] & NEGATIVE != 0
    }

    // The flags of the neighbors of `(x, y)`, those in the stripe below left
    // out in the vertically causal mode.
    fn neighbors(&self, x: usize, y: usize) -> [u8; 8] {
        let s = self.stride();
        let i = self.at(x, y);
        let below_hidden = self.style.vertically_causal && y % 4 == 3;
        let below = |f: u8| if below_hidden { 0 } else { f };
        [
            self.flags[i - s - 1],
            self.flags[i - s],
            self.flags[i - s + 1],
            self.flags[i - 1],
            self.flags[i + 1],
            below(self.flags[i + s - 1]),
            below(self.flags[i + s]),
            below(self.flags[i + s + 1]),
        ]
    }

    // The significance of the neighbors of `(x, y)`: horizontal, vertical
    // and diagonal counts, those in the stripe below left out in the
    // vertically causal mode.
    #[inline]
    fn counts(&self, x: usize, y: usize) -> (usize, usize, usize) {
        let s = self.stride();
        let i = self.at(x, y);
        let f = &self.flags;
        let sig = |k: usize| usize::from(f[k] & SIGNIFICANT);
        let below = !(self.style.vertically_causal && y % 4 == 3);
        let h = sig(i - 1) + sig(i + 1);
        let mut v = sig(i - s);
        let mut d = sig(i - s - 1) + sig(i - s + 1);
        if below {
            v += sig(i + s);
            d += sig(i + s - 1) + sig(i + s + 1);
        }
        (h, v, d)
    }

    // The context of significance coding of `(x, y)` (Table D.1), from a
    // table made for the block's orientation.
    #[inline]
    fn zero_context(&self, x: usize, y: usize) -> usize {
        let (h, v, d) = self.counts(x, y);
        usize::from(self.contexts[h * 15 + v * 5 + d])
    }

    // The context of the sign of `(x, y)` and the bit it is flipped with
    // (Table D.3).
    fn sign_context(&self, x: usize, y: usize) -> (usize, u32) {
        let n = self.neighbors(x, y);
        let contribution = |f: u8| -> i32 {
            if f & SIGNIFICANT == 0 {
                0
            } else if f & NEGATIVE != 0 {
                -1
            } else {
                1
            }
        };
        let h = (contribution(n[3]) + contribution(n[4])).clamp(-1, 1);
        let v = (contribution(n[1]) + contribution(n[6])).clamp(-1, 1);
        match (h, v) {
            (1, 1) => (13, 0),
            (1, 0) => (12, 0),
            (1, -1) => (11, 0),
            (0, 1) => (10, 0),
            (0, 0) => (9, 0),
            (0, -1) => (10, 1),
            (-1, 1) => (11, 1),
            (-1, 0) => (12, 1),
            _ => (13, 1),
        }
    }

    fn decode_bit(coder: &mut Coder<'_, '_>, contexts: &mut Contexts, context: usize) -> u32 {
        match coder {
            Coder::Mq(decoder) => decoder.decode(contexts, context),
            Coder::Raw(reader) => reader.bit(),
        }
    }

    fn decode_sign(
        &mut self,
        coder: &mut Coder<'_, '_>,
        contexts: &mut Contexts,
        x: usize,
        y: usize,
    ) {
        let negative = match coder {
            Coder::Raw(reader) => reader.bit(),
            Coder::Mq(decoder) => {
                let (context, flip) = self.sign_context(x, y);
                decoder.decode(contexts, context) ^ flip
            }
        };
        let i = self.at(x, y);
        self.flags[i] |= SIGNIFICANT | if negative == 1 { NEGATIVE } else { 0 };
    }

    fn significance_pass(
        &mut self,
        coder: &mut Coder<'_, '_>,
        contexts: &mut Contexts,
        plane: u32,
    ) {
        for top in (0..self.height).step_by(4) {
            for x in 0..self.width {
                for y in top..(top + 4).min(self.height) {
                    let i = self.at(x, y);
                    if self.flags[i] & SIGNIFICANT != 0 {
                        continue;
                    }
                    let context = self.zero_context(x, y);
                    if context == 0 {
                        continue;
                    }
                    if Self::decode_bit(coder, contexts, context) == 1 {
                        self.magnitude[y * self.width + x] |= 2 << plane;
                        self.known[y * self.width + x] = plane as u8;
                        self.decode_sign(coder, contexts, x, y);
                    }
                    self.flags[i] |= VISITED;
                }
            }
        }
    }

    fn refinement_pass(&mut self, coder: &mut Coder<'_, '_>, contexts: &mut Contexts, plane: u32) {
        for top in (0..self.height).step_by(4) {
            for x in 0..self.width {
                for y in top..(top + 4).min(self.height) {
                    let i = self.at(x, y);
                    let flags = self.flags[i];
                    if flags & SIGNIFICANT == 0 || flags & VISITED != 0 {
                        continue;
                    }
                    let context = if flags & REFINED != 0 {
                        16
                    } else if self.neighbors(x, y).iter().any(|f| f & SIGNIFICANT != 0) {
                        15
                    } else {
                        14
                    };
                    if Self::decode_bit(coder, contexts, context) == 1 {
                        self.magnitude[y * self.width + x] |= 2 << plane;
                    }
                    self.known[y * self.width + x] = plane as u8;
                    self.flags[i] |= REFINED;
                }
            }
        }
    }

    fn cleanup_pass(&mut self, decoder: &mut Decoder<'_>, contexts: &mut Contexts, plane: u32) {
        let mut coder = Coder::Mq(decoder);
        for top in (0..self.height).step_by(4) {
            for x in 0..self.width {
                let mut y = top;
                let end = (top + 4).min(self.height);
                // A whole column of four with nothing around takes a run.
                if end - top == 4
                    && (top..end).all(|y| {
                        self.flags[self.at(x, y)] & (SIGNIFICANT | VISITED) == 0
                            && self.zero_context(x, y) == 0
                    })
                {
                    if Self::decode_bit(&mut coder, contexts, RUN_LENGTH) == 0 {
                        continue;
                    }
                    let first = Self::decode_bit(&mut coder, contexts, UNIFORM) << 1
                        | Self::decode_bit(&mut coder, contexts, UNIFORM);
                    y = top + first as usize;
                    self.magnitude[y * self.width + x] |= 2 << plane;
                    self.known[y * self.width + x] = plane as u8;
                    self.decode_sign(&mut coder, contexts, x, y);
                    y += 1;
                }
                while y < end {
                    let i = self.at(x, y);
                    if self.flags[i] & (SIGNIFICANT | VISITED) == 0 {
                        let context = self.zero_context(x, y);
                        if Self::decode_bit(&mut coder, contexts, context) == 1 {
                            self.magnitude[y * self.width + x] |= 2 << plane;
                            self.known[y * self.width + x] = plane as u8;
                            self.decode_sign(&mut coder, contexts, x, y);
                        }
                    }
                    y += 1;
                }
            }
        }
        if self.style.segmentation_symbols {
            for _ in 0..4 {
                Self::decode_bit(&mut coder, contexts, UNIFORM);
            }
        }
        for flags in &mut self.flags {
            *flags &= !VISITED;
        }
    }
}

// The significance contexts of Table D.1 for `orientation`, by the counts of
// horizontal, vertical and diagonal significant neighbors.
fn zero_contexts(orientation: Orientation) -> [u8; 45] {
    std::array::from_fn(|i| {
        let (h, v, d) = (i / 15, i / 5 % 3, i % 5);
        let (h, v) = match orientation {
            Orientation::Hl => (v, h),
            _ => (h, v),
        };
        if orientation == Orientation::Hh {
            let hv = h + v;
            return match d {
                3.. => 8,
                2 if hv >= 1 => 7,
                2 => 6,
                1 if hv >= 2 => 5,
                1 if hv == 1 => 4,
                1 => 3,
                _ if hv >= 2 => 2,
                _ if hv == 1 => 1,
                _ => 0,
            };
        }
        match (h, v, d) {
            (2, _, _) => 8,
            (1, 1.., _) => 7,
            (1, 0, 1..) => 6,
            (1, 0, 0) => 5,
            (0, 2, _) => 4,
            (0, 1, _) => 3,
            (0, 0, 2..) => 2,
            (0, 0, 1) => 1,
            _ => 0,
        }
    })
}

/// Decodes a code-block of `width` by `height` samples from its `segments`,
/// whose first pass is the cleanup of plane `top` (counted from 0).
/// Decoding stops at plane 0, or when the passes end, or after `max_bits`
/// decisions, against damaged data.
pub fn decode_block(
    width: usize,
    height: usize,
    segments: &[Segment],
    top: u32,
    orientation: Orientation,
    style: Style,
    max_bits: u64,
) -> Block {
    let mut block = Block {
        width,
        height,
        flags: vec![0; (width + 2) * (height + 2)],
        magnitude: vec![0; width * height],
        known: vec![0; width * height],
        style,
        contexts: zero_contexts(orientation),
    };
    let mut contexts = Contexts::new(19);
    reset(&mut contexts);
    let mut pass = 0u32;
    let mut decisions = 0u64;
    for segment in segments {
        let mut decoder = Decoder::new(&segment.data);
        let mut raw = RawReader {
            data: &segment.data,
            at: 0,
            byte: 0,
            bits: 0,
            previous: 0,
        };
        for _ in 0..segment.passes {
            // Pass 0 is the cleanup of the top plane, then three by plane.
            let plane_down = pass.div_ceil(3);
            if plane_down > top {
                return block;
            }
            let plane = top - plane_down;
            let kind = if pass == 0 { 2 } else { (pass - 1) % 3 };
            // In the bypass mode, from the fifth plane on, the first two passes
            // are raw.
            let is_raw = style.bypass && pass >= 10 && kind != 2;
            match (kind, is_raw) {
                (0, true) => {
                    block.significance_pass(&mut Coder::Raw(&mut raw), &mut contexts, plane)
                }
                (1, true) => block.refinement_pass(&mut Coder::Raw(&mut raw), &mut contexts, plane),
                (0, false) => {
                    block.significance_pass(&mut Coder::Mq(&mut decoder), &mut contexts, plane)
                }
                (1, false) => {
                    block.refinement_pass(&mut Coder::Mq(&mut decoder), &mut contexts, plane)
                }
                _ => block.cleanup_pass(&mut decoder, &mut contexts, plane),
            }
            if style.reset {
                reset(&mut contexts);
            }
            pass += 1;
            decisions += (width * height) as u64;
            if decisions > max_bits {
                return block;
            }
        }
    }
    block
}
