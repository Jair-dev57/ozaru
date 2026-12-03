//! Optimizing images: the options of
//! [`Editor::optimize_images`](super::Editor::optimize_images), what it did,
//! and the ways an image is written again.
//!
//! Without loss, an image whose colors are all grays becomes gray, one that
//! uses few levels gets fewer bits, and one compressed with Flate gets a PNG
//! predictor when that makes it smaller. With loss, and only when asked, an
//! image shown at more dots per inch than wanted gets fewer pixels, and
//! photographs are compressed as JPEG.

use crate::filters::{deflate_zlib, deflate_zlib_parallel};
use crate::images::write_jpeg;
use crate::syntax::{Dictionary, Name, Object};

/// What [`Editor::optimize_images`](super::Editor::optimize_images) does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageOptions {
    /// Images shown at more dots per inch than this, at the largest size any
    /// page shows them, get fewer pixels, so they are shown at this. `None`
    /// keeps every pixel. Masks follow their images.
    pub max_dpi: Option<f64>,
    /// The quality from 1 to 100 of the JPEG images it writes, 75 to 90 being
    /// usual. `Some` also writes as JPEG the images compressed without loss
    /// when that is smaller, which blurs the edges of text and drawings in
    /// them a little. `None` writes JPEG only for images that were JPEG and
    /// got fewer pixels, at quality 85.
    pub jpeg_quality: Option<u8>,
    /// Writes images again without loss when that is smaller: gray if every
    /// pixel is a gray, fewer bits for each sample if they are enough, and a
    /// PNG predictor.
    pub lossless: bool,
}

impl Default for ImageOptions {
    fn default() -> Self {
        Self {
            max_dpi: None,
            jpeg_quality: None,
            lossless: true,
        }
    }
}

/// What [`Editor::optimize_images`](super::Editor::optimize_images) did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImageReport {
    /// Images written again, smaller.
    pub images: usize,
    /// Those that got fewer pixels.
    pub downsampled: usize,
    /// Those written as JPEG.
    pub jpeg: usize,
    /// The bytes of the images written again, before and after.
    pub bytes_before: usize,
    pub bytes_after: usize,
}

// The quality of the JPEG images written when none is asked for.
const DEFAULT_QUALITY: u8 = 85;

// How far over the most dots per inch an image may be before it gets fewer
// pixels: a few pixels less aren't worth another round of loss.
const DPI_MARGIN: f64 = 1.1;

/// The pixels of an image, 8 bits each: gray, or red, green and blue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pixels {
    pub width: usize,
    pub height: usize,
    pub gray: bool,
    pub data: Vec<u8>,
}

impl Pixels {
    fn samples(&self) -> usize {
        if self.gray { 1 } else { 3 }
    }
}

/// An image to optimize, read.
#[derive(Debug, Clone)]
pub(crate) struct Input {
    pub pixels: Pixels,
    /// The length of its data in the file, compressed.
    pub length: usize,
    /// Whether it was compressed with loss: JPEG.
    pub lossy: bool,
    /// Whether it is a soft mask, which is never written as JPEG.
    pub mask: bool,
    /// Whether it may become `/DeviceGray`: it is `/DeviceRGB`.
    pub may_be_gray: bool,
    /// The color space to write: the image's, or the base of its palette.
    pub color_space: Object,
    /// The largest size a page shows it at, in points, if it is shown.
    pub shown: Option<(f64, f64)>,
}

/// An image written again: the entries of its dictionary that change, and its
/// data, encoded by the filter they name.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Output {
    pub entries: Vec<(&'static str, Object)>,
    pub data: Vec<u8>,
    pub downsampled: bool,
    pub jpeg: bool,
}

// A way of writing an image: the entries of its encoding, its data, and
// whether it is JPEG.
type Candidate = (Vec<(&'static str, Object)>, Vec<u8>, bool);

/// The smallest way to write `input` that `options` allow, if it is smaller
/// than what it was.
pub(crate) fn optimize(input: &Input, options: &ImageOptions) -> Option<Output> {
    let mut pixels = input.pixels.clone();
    let mut downsampled = false;
    if let (Some(dpi), Some((width, height))) = (options.max_dpi, input.shown)
        && dpi > 0.0
        && width > 0.0
        && height > 0.0
    {
        let shown = (pixels.width as f64 * 72.0 / width).min(pixels.height as f64 * 72.0 / height);
        if shown > dpi * DPI_MARGIN {
            let factor = dpi / shown;
            let w = ((pixels.width as f64 * factor).round() as usize).max(1);
            let h = ((pixels.height as f64 * factor).round() as usize).max(1);
            pixels = downsample(&pixels, w, h);
            downsampled = true;
        }
    }
    if !downsampled && !options.lossless && options.jpeg_quality.is_none() {
        return None;
    }
    if input.may_be_gray && !pixels.gray && is_gray(&pixels) {
        pixels = Pixels {
            data: pixels.data.iter().step_by(3).copied().collect(),
            gray: true,
            ..pixels
        };
    }
    let color_space = if pixels.gray && input.may_be_gray {
        Object::Name(Name::from("DeviceGray"))
    } else {
        input.color_space.clone()
    };
    let size = |w: usize| Object::Integer(i64::try_from(w).unwrap_or(i64::MAX));
    let mut entries = vec![
        ("Width", size(pixels.width)),
        ("Height", size(pixels.height)),
        ("ColorSpace", color_space),
    ];

    let mut best: Option<Candidate> = None;
    let mut consider = |candidate: Candidate| {
        if best.as_ref().is_none_or(|b| candidate.1.len() < b.1.len()) {
            best = Some(candidate);
        }
    };
    let jpeg_wanted =
        !input.mask && (options.jpeg_quality.is_some() || (input.lossy && downsampled));
    if jpeg_wanted {
        let quality = options
            .jpeg_quality
            .unwrap_or(DEFAULT_QUALITY)
            .clamp(1, 100);
        if let (Ok(w), Ok(h)) = (u32::try_from(pixels.width), u32::try_from(pixels.height))
            && let Some(jpeg) = write_jpeg(w, h, pixels.gray, &pixels.data, quality, None)
        {
            consider((
                vec![
                    ("BitsPerComponent", Object::Integer(8)),
                    ("Filter", Object::Name(Name::from("DCTDecode"))),
                    ("DecodeParms", Object::Null),
                ],
                jpeg,
                true,
            ));
        }
    }
    // An image that was JPEG stays JPEG: without loss it would be larger.
    if !input.lossy || input.mask {
        for (bits, data, parameters) in flate_candidates(&pixels) {
            consider((
                vec![
                    ("BitsPerComponent", Object::Integer(bits)),
                    ("Filter", Object::Name(Name::from("FlateDecode"))),
                    ("DecodeParms", parameters),
                ],
                data,
                false,
            ));
        }
    }
    let (encoding, data, jpeg) = best?;
    if data.len() >= input.length {
        return None;
    }
    entries.extend(encoding);
    Some(Output {
        entries,
        data,
        downsampled,
        jpeg,
    })
}

/// `entries` written into `dictionary`: a null value removes the entry. The
/// entries that don't fit the new data, its decoded length and `/Decode`, go.
pub(crate) fn apply(dictionary: &mut Dictionary, entries: &[(&'static str, Object)]) {
    for key in ["DL", "Length"] {
        dictionary.remove(key);
    }
    for (key, value) in entries {
        if value.is_null() {
            dictionary.remove(key);
        } else {
            dictionary.insert(Name::from(*key), value.clone());
        }
    }
}

// Whether every pixel of a color image is a gray.
fn is_gray(pixels: &Pixels) -> bool {
    pixels
        .data
        .as_chunks::<3>()
        .0
        .iter()
        .all(|[r, g, b]| r == g && g == b)
}

// The ways of writing `pixels` with Flate without loss: with the fewest bits
// that hold every level they use, and, at 8 bits, with and without a PNG
// predictor. Each with its bits and `/DecodeParms`.
fn flate_candidates(pixels: &Pixels) -> Vec<(i64, Vec<u8>, Object)> {
    let samples = pixels.samples();
    let row = pixels.width * samples;
    let mut out = Vec::new();
    for bits in [1u8, 2, 4] {
        let step = 255 / ((1u16 << bits) - 1) as u8;
        if pixels.data.iter().all(|&value| value % step == 0) {
            let packed = pack(&pixels.data, row, pixels.height, bits, step);
            out.push((
                i64::from(bits),
                deflate_zlib_parallel(&packed, 6),
                Object::Null,
            ));
            return out;
        }
    }
    let predicted = png_predicted(&pixels.data, row, samples);
    // A large image is compressed whole only the way a sample of its rows
    // compresses better: compressing is most of the time spent.
    let (plain, with_predictor) = if pixels.data.len() > SAMPLED {
        let (plain, with) = sample_rows(&pixels.data, &predicted, row, pixels.height);
        let predictor = deflate_zlib(&with, 6).len() < deflate_zlib(&plain, 6).len();
        (!predictor, predictor)
    } else {
        (true, true)
    };
    if plain {
        out.push((8, deflate_zlib_parallel(&pixels.data, 6), Object::Null));
    }
    if !with_predictor {
        return out;
    }
    let mut parameters = Dictionary::new();
    parameters.insert(Name::from("Predictor"), Object::Integer(15));
    parameters.insert(
        Name::from("Colors"),
        Object::Integer(i64::try_from(samples).unwrap_or(3)),
    );
    parameters.insert(Name::from("BitsPerComponent"), Object::Integer(8));
    parameters.insert(
        Name::from("Columns"),
        Object::Integer(i64::try_from(pixels.width).unwrap_or(i64::MAX)),
    );
    out.push((
        8,
        deflate_zlib_parallel(&predicted, 6),
        Object::Dictionary(parameters),
    ));
    out
}

// Above how many bytes an image is compressed one way only.
const SAMPLED: usize = 256 << 10;

// Runs of rows spread over the image, of the plain samples and of those with
// the predictor (a byte more for each row), for a sample of about 128 KB.
fn sample_rows(data: &[u8], predicted: &[u8], row: usize, height: usize) -> (Vec<u8>, Vec<u8>) {
    const RUN: usize = 8;
    let runs = (128 << 10) / (row * RUN).max(1);
    let step = (height / runs.max(1)).max(RUN);
    let (mut plain, mut with) = (Vec::new(), Vec::new());
    let mut y = 0;
    while y < height {
        let end = (y + RUN).min(height);
        plain.extend_from_slice(&data[y * row..end * row]);
        with.extend_from_slice(&predicted[y * (row + 1)..end * (row + 1)]);
        y += step;
    }
    (plain, with)
}

// Rows of `row` samples of 8 bits, each a multiple of `step`, packed into
// `bits` bits each, every row starting on a byte.
fn pack(data: &[u8], row: usize, height: usize, bits: u8, step: u8) -> Vec<u8> {
    let per_byte = 8 / usize::from(bits);
    let stride = row.div_ceil(per_byte);
    let mut out = vec![0u8; stride * height];
    for y in 0..height {
        for x in 0..row {
            let level = data[y * row + x] / step;
            let shift = 8 - usize::from(bits) * (x % per_byte + 1);
            out[y * stride + x / per_byte] |= level << shift;
        }
    }
    out
}

// The rows of `data` with a PNG filter each (RFC 2083, section 6): the one
// whose result has the smallest sum of absolute differences, as libpng
// chooses, after a byte that names it.
fn png_predicted(data: &[u8], row: usize, samples: usize) -> Vec<u8> {
    let height = data.len().checked_div(row).unwrap_or(0);
    // Each row depends only on itself and the one above in `data`: large
    // images are done in bands, on every core.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    if data.len() < 4 << 20 || threads < 2 {
        return predicted_rows(data, row, samples, 0..height);
    }
    let band = height.div_ceil(threads);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..height)
            .step_by(band)
            .map(|start| {
                let rows = start..(start + band).min(height);
                scope.spawn(move || predicted_rows(data, row, samples, rows))
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_default())
            .collect()
    })
}

// The `rows` of `data` with their PNG filter, as `png_predicted` makes them.
fn predicted_rows(
    data: &[u8],
    row: usize,
    samples: usize,
    rows: std::ops::Range<usize>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(rows.len() * (row + 1));
    let zero = vec![0u8; row];
    let mut candidate = vec![0u8; row];
    let mut best = vec![0u8; row];
    for y in rows {
        let line = &data[y * row..(y + 1) * row];
        let above = if y == 0 {
            &zero[..]
        } else {
            &data[(y - 1) * row..y * row]
        };
        let mut best_filter = 0u8;
        let mut best_cost = u64::MAX;
        for filter in 0..5u8 {
            for x in 0..row {
                let left = if x >= samples { line[x - samples] } else { 0 };
                let up = above[x];
                let corner = if x >= samples { above[x - samples] } else { 0 };
                let predicted = match filter {
                    0 => 0,
                    1 => left,
                    2 => up,
                    3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                    _ => paeth(left, up, corner),
                };
                candidate[x] = line[x].wrapping_sub(predicted);
            }
            let cost: u64 = candidate
                .iter()
                .map(|&value| u64::from((value as i8).unsigned_abs()))
                .sum();
            if cost < best_cost {
                best_cost = cost;
                best_filter = filter;
                best.copy_from_slice(&candidate);
            }
        }
        out.push(best_filter);
        out.extend_from_slice(&best);
    }
    out
}

fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let p = i16::from(left) + i16::from(up) - i16::from(corner);
    let (pa, pb, pc) = (
        (p - i16::from(left)).abs(),
        (p - i16::from(up)).abs(),
        (p - i16::from(corner)).abs(),
    );
    if pa <= pb && pa <= pc {
        left
    } else if pb <= pc {
        up
    } else {
        corner
    }
}

/// `pixels` with `width` by `height` pixels, each the average of the area of
/// the original it covers.
pub(crate) fn downsample(pixels: &Pixels, width: usize, height: usize) -> Pixels {
    let samples = pixels.samples();
    let columns = area_weights(pixels.width, width);
    let rows = area_weights(pixels.height, height);
    // Across, then down.
    let mut across = vec![0f32; width * samples * pixels.height];
    for y in 0..pixels.height {
        let line = &pixels.data[y * pixels.width * samples..(y + 1) * pixels.width * samples];
        for (x, weights) in columns.iter().enumerate() {
            for s in 0..samples {
                let sum: f32 = weights
                    .iter()
                    .map(|&(from, weight)| f32::from(line[from * samples + s]) * weight)
                    .sum();
                across[(y * width + x) * samples + s] = sum;
            }
        }
    }
    let stride = width * samples;
    let mut data = vec![0u8; stride * height];
    for (y, weights) in rows.iter().enumerate() {
        for i in 0..stride {
            let sum: f32 = weights
                .iter()
                .map(|&(from, weight)| across[from * stride + i] * weight)
                .sum();
            data[y * stride + i] = sum.round().clamp(0.0, 255.0) as u8;
        }
    }
    Pixels {
        width,
        height,
        gray: pixels.gray,
        data,
    }
}

// For each of `to` cells over `from` ones, the cells it covers and how much,
// adding up to 1.
fn area_weights(from: usize, to: usize) -> Vec<Vec<(usize, f32)>> {
    let scale = from as f64 / to as f64;
    (0..to)
        .map(|i| {
            let start = i as f64 * scale;
            let end = ((i + 1) as f64 * scale).min(from as f64);
            let mut weights = Vec::new();
            let mut j = start.floor() as usize;
            while (j as f64) < end && j < from {
                let covered = (end.min((j + 1) as f64) - start.max(j as f64)).max(0.0);
                if covered > 0.0 {
                    weights.push((j, (covered / (end - start)) as f32));
                }
                j += 1;
            }
            weights
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(width: usize, height: usize, data: Vec<u8>) -> Pixels {
        Pixels {
            width,
            height,
            gray: true,
            data,
        }
    }

    #[test]
    fn downsampling_averages_the_area_covered() {
        let pixels = gray(4, 2, vec![0, 100, 200, 255, 0, 100, 200, 255]);
        assert_eq!(downsample(&pixels, 2, 1).data, [50, 228]);
        // Three to two: the middle pixel is shared.
        let pixels = gray(3, 1, vec![0, 90, 180]);
        assert_eq!(downsample(&pixels, 2, 1).data, [30, 150]);
    }

    #[test]
    fn levels_are_packed_into_the_fewest_bits() {
        let pixels = gray(3, 2, vec![0, 255, 0, 255, 255, 0]);
        let candidates = flate_candidates(&pixels);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].0, 1);
        assert_eq!(pack(&pixels.data, 3, 2, 1, 255), [0b0100_0000, 0b1100_0000]);
        let levels = gray(2, 1, vec![85, 170]);
        assert_eq!(flate_candidates(&levels)[0].0, 2);
        assert_eq!(pack(&levels.data, 2, 1, 2, 85), [0b0110_0000]);
    }

    #[test]
    fn png_prediction_is_undone_by_the_engine() {
        // Small, on one core, and large, in bands.
        for (columns, rows) in [(2usize, 10usize), (1500, 1000)] {
            let data: Vec<u8> = (0..columns * rows * 3)
                .map(|i| (i as u8).wrapping_mul(37) ^ (i / 6) as u8)
                .collect();
            let predicted = png_predicted(&data, columns * 3, 3);
            let mut parameters = Dictionary::new();
            parameters.insert(Name::from("Predictor"), Object::Integer(15));
            parameters.insert(Name::from("Colors"), Object::Integer(3));
            parameters.insert(Name::from("Columns"), Object::Integer(columns as i64));
            let decoded = crate::filters::decode_flate(
                &deflate_zlib(&predicted, 6),
                Some(&parameters),
                0,
                crate::base::Limits::default(),
            )
            .unwrap();
            assert!(decoded.data == data);
        }
    }
}
