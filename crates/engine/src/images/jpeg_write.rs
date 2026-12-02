//! A JPEG writer (ITU T.81, baseline sequential, with the tables of its annex
//! K), for pages drawn as pictures: gray or color, the color as YCbCr with its
//! chroma halved both ways (4:2:0), and the quality scaled as the Independent
//! JPEG Group does.

/// The luminance quantization table of annex K, in natural order.
const LUMA_Q: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113,
    92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
/// The chrominance quantization table of annex K.
const CHROMA_Q: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];
/// The zigzag order: the natural index of each coefficient as it is written.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

// The Huffman tables of annex K: the number of codes of each length from 1 to
// 16, and the symbols in order.
const DC_LUMA_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_LUMA_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const DC_CHROMA_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_CHROMA_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_LUMA_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const AC_LUMA_VALUES: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];
const AC_CHROMA_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const AC_CHROMA_VALUES: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
    0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
    0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
    0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

// The code and its length for each symbol of a table.
struct Huffman {
    codes: [(u16, u8); 256],
}

impl Huffman {
    fn new(bits: &[u8; 16], values: &[u8]) -> Self {
        let mut codes = [(0u16, 0u8); 256];
        let mut code = 0u16;
        let mut index = 0;
        for (length, &count) in bits.iter().enumerate() {
            for _ in 0..count {
                codes[usize::from(values[index])] = (code, length as u8 + 1);
                code += 1;
                index += 1;
            }
            code <<= 1;
        }
        Self { codes }
    }
}

struct BitWriter {
    out: Vec<u8>,
    bits: u32,
    count: u32,
}

impl BitWriter {
    fn put(&mut self, value: u16, length: u8) {
        self.bits = (self.bits << length) | u32::from(value) & ((1 << length) - 1);
        self.count += u32::from(length);
        while self.count >= 8 {
            let byte = (self.bits >> (self.count - 8)) as u8;
            self.out.push(byte);
            // A 0xFF in the data is followed by a zero byte.
            if byte == 0xFF {
                self.out.push(0);
            }
            self.count -= 8;
        }
        self.bits &= (1 << self.count) - 1;
    }

    fn flush(&mut self) {
        if self.count > 0 {
            let pad = 8 - self.count as u8;
            self.put((1 << pad) - 1, pad);
        }
    }
}

// The quantization table for `quality` (1 to 100), as libjpeg scales it.
fn scaled(table: &[u16; 64], quality: u8) -> [u16; 64] {
    let quality = u32::from(quality.clamp(1, 100));
    let scale = if quality < 50 {
        5000 / quality
    } else {
        200 - quality * 2
    };
    table.map(|q| ((u32::from(q) * scale + 50) / 100).clamp(1, 255) as u16)
}

// cos((2x + 1) u pi / 16), times 1/sqrt(2) when u is 0.
fn cosines() -> [[f32; 8]; 8] {
    let mut table = [[0.0f32; 8]; 8];
    for (u, row) in table.iter_mut().enumerate() {
        for (x, value) in row.iter_mut().enumerate() {
            let c = if u == 0 {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                1.0
            };
            *value = c * ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0).cos();
        }
    }
    table
}

// The forward DCT of a block of samples, already moved to around zero.
fn dct(block: &[f32; 64], cos: &[[f32; 8]; 8]) -> [f32; 64] {
    let mut rows = [0.0f32; 64];
    for y in 0..8 {
        for u in 0..8 {
            let mut sum = 0.0;
            for x in 0..8 {
                sum += block[y * 8 + x] * cos[u][x];
            }
            rows[y * 8 + u] = sum / 2.0;
        }
    }
    let mut out = [0.0f32; 64];
    for u in 0..8 {
        for v in 0..8 {
            let mut sum = 0.0;
            for y in 0..8 {
                sum += rows[y * 8 + u] * cos[v][y];
            }
            out[v * 8 + u] = sum / 2.0;
        }
    }
    out
}

// The number of bits of `value` and its bits as JPEG writes them.
fn magnitude(value: i32) -> (u8, u16) {
    let size = (32 - value.unsigned_abs().leading_zeros()) as u8;
    let bits = if value < 0 { value - 1 } else { value };
    (size, (bits as u32 & ((1u32 << size) - 1)) as u16)
}

struct Component {
    quant: [u16; 64],
    dc: Huffman,
    ac: Huffman,
    previous: i32,
}

fn encode_block(
    writer: &mut BitWriter,
    block: &[f32; 64],
    component: &mut Component,
    cos: &[[f32; 8]; 8],
) {
    let coefficients = dct(block, cos);
    let quantized: [i32; 64] = std::array::from_fn(|i| {
        let natural = ZIGZAG[i];
        (coefficients[natural] / f32::from(component.quant[natural])).round() as i32
    });
    let difference = quantized[0] - component.previous;
    component.previous = quantized[0];
    let (size, bits) = magnitude(difference);
    let (code, length) = component.dc.codes[usize::from(size)];
    writer.put(code, length);
    if size > 0 {
        writer.put(bits, size);
    }
    let mut zeros = 0;
    for &value in &quantized[1..] {
        if value == 0 {
            zeros += 1;
            continue;
        }
        while zeros >= 16 {
            let (code, length) = component.ac.codes[0xF0];
            writer.put(code, length);
            zeros -= 16;
        }
        let (size, bits) = magnitude(value);
        let (code, length) = component.ac.codes[usize::from((zeros << 4) as u8 | size)];
        writer.put(code, length);
        writer.put(bits, size);
        zeros = 0;
    }
    if zeros > 0 {
        let (code, length) = component.ac.codes[0];
        writer.put(code, length);
    }
}

/// Writes a JPEG of `width` by `height` pixels: `pixels` are gray samples, or
/// red, green and blue, 8 bits each, rows from the top. `quality` goes from 1
/// to 100 (75 to 90 is usual), and `dpi`, if given, goes into the file.
///
/// `None` if a side is 0 or more than 65,535 pixels, which JPEG can't hold, or
/// `pixels` doesn't have `width` times `height` pixels of the kind.
pub fn write_jpeg(
    width: u32,
    height: u32,
    gray: bool,
    pixels: &[u8],
    quality: u8,
    dpi: Option<u16>,
) -> Option<Vec<u8>> {
    let (w, h) = (width as usize, height as usize);
    let channels = if gray { 1 } else { 3 };
    if w == 0 || h == 0 || w > 65_535 || h > 65_535 || pixels.len() != w * h * channels {
        return None;
    }
    let mut out = vec![0xFF, 0xD8];
    // JFIF, with the density in dots per inch if it is known.
    let density = dpi.unwrap_or(72);
    out.extend_from_slice(&[
        0xFF,
        0xE0,
        0,
        16,
        b'J',
        b'F',
        b'I',
        b'F',
        0,
        1,
        1,
        u8::from(dpi.is_some()),
    ]);
    out.extend_from_slice(&density.to_be_bytes());
    out.extend_from_slice(&density.to_be_bytes());
    out.extend_from_slice(&[0, 0]);
    let luma = scaled(&LUMA_Q, quality);
    let chroma = scaled(&CHROMA_Q, quality);
    for (id, table) in [(0u8, &luma), (1, &chroma)]
        .iter()
        .take(if gray { 1 } else { 2 })
    {
        out.extend_from_slice(&[0xFF, 0xDB, 0, 67, *id]);
        out.extend(ZIGZAG.iter().map(|&n| table[n] as u8));
    }
    // The frame: one component, or three with the chroma halved.
    let count = channels as u8;
    out.extend_from_slice(&[0xFF, 0xC0]);
    out.extend_from_slice(&(8 + 3 * u16::from(count)).to_be_bytes());
    out.push(8);
    out.extend_from_slice(&(height as u16).to_be_bytes());
    out.extend_from_slice(&(width as u16).to_be_bytes());
    out.push(count);
    if gray {
        out.extend_from_slice(&[1, 0x11, 0]);
    } else {
        out.extend_from_slice(&[1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    }
    let tables: [(u8, &[u8; 16], &[u8]); 4] = [
        (0x00, &DC_LUMA_BITS, &DC_LUMA_VALUES),
        (0x10, &AC_LUMA_BITS, &AC_LUMA_VALUES),
        (0x01, &DC_CHROMA_BITS, &DC_CHROMA_VALUES),
        (0x11, &AC_CHROMA_BITS, &AC_CHROMA_VALUES),
    ];
    for (class, bits, values) in tables.iter().take(if gray { 2 } else { 4 }) {
        out.extend_from_slice(&[0xFF, 0xC4]);
        out.extend_from_slice(&((3 + 16 + values.len()) as u16).to_be_bytes());
        out.push(*class);
        out.extend_from_slice(*bits);
        out.extend_from_slice(values);
    }
    out.extend_from_slice(&[0xFF, 0xDA]);
    out.extend_from_slice(&(6 + 2 * u16::from(count)).to_be_bytes());
    out.push(count);
    if gray {
        out.extend_from_slice(&[1, 0x00]);
    } else {
        out.extend_from_slice(&[1, 0x00, 2, 0x11, 3, 0x11]);
    }
    out.extend_from_slice(&[0, 63, 0]);

    let cos = cosines();
    let mut y_component = Component {
        quant: luma,
        dc: Huffman::new(&DC_LUMA_BITS, &DC_LUMA_VALUES),
        ac: Huffman::new(&AC_LUMA_BITS, &AC_LUMA_VALUES),
        previous: 0,
    };
    let chroma_component = || Component {
        quant: chroma,
        dc: Huffman::new(&DC_CHROMA_BITS, &DC_CHROMA_VALUES),
        ac: Huffman::new(&AC_CHROMA_BITS, &AC_CHROMA_VALUES),
        previous: 0,
    };
    let (mut cb_component, mut cr_component) = (chroma_component(), chroma_component());
    let mut writer = BitWriter {
        out,
        bits: 0,
        count: 0,
    };
    // A sample of each plane, the edges repeated past the picture.
    let sample = |x: usize, y: usize| -> [f32; 3] {
        let (x, y) = (x.min(w - 1), y.min(h - 1));
        if gray {
            let v = f32::from(pixels[y * w + x]);
            return [v, 0.0, 0.0];
        }
        let at = (y * w + x) * 3;
        let [r, g, b] = [pixels[at], pixels[at + 1], pixels[at + 2]].map(f32::from);
        [
            0.299 * r + 0.587 * g + 0.114 * b,
            -0.168_736 * r - 0.331_264 * g + 0.5 * b + 128.0,
            0.5 * r - 0.418_688 * g - 0.081_312 * b + 128.0,
        ]
    };
    let unit = if gray { 8 } else { 16 };
    for my in (0..h).step_by(unit) {
        for mx in (0..w).step_by(unit) {
            let blocks = if gray { 1 } else { 2 };
            for by in 0..blocks {
                for bx in 0..blocks {
                    let block: [f32; 64] = std::array::from_fn(|i| {
                        sample(mx + bx * 8 + i % 8, my + by * 8 + i / 8)[0] - 128.0
                    });
                    encode_block(&mut writer, &block, &mut y_component, &cos);
                }
            }
            if !gray {
                // The chroma of 16 by 16 pixels, averaged by 2 by 2.
                let mut cb = [0.0f32; 64];
                let mut cr = [0.0f32; 64];
                for i in 0..64 {
                    let (x, y) = (mx + (i % 8) * 2, my + (i / 8) * 2);
                    let mut sum = [0.0f32; 2];
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let s = sample(x + dx, y + dy);
                        sum[0] += s[1];
                        sum[1] += s[2];
                    }
                    cb[i] = sum[0] / 4.0 - 128.0;
                    cr[i] = sum[1] / 4.0 - 128.0;
                }
                encode_block(&mut writer, &cb, &mut cb_component, &cos);
                encode_block(&mut writer, &cr, &mut cr_component, &cos);
            }
        }
    }
    writer.flush();
    let mut out = writer.out;
    out.extend_from_slice(&[0xFF, 0xD9]);
    Some(out)
}
