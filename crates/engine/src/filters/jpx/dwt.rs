//! The inverse discrete wavelet transform (ITU-T T.800, Annex F): the 5/3
//! filter, reversible, on integers, and the 9/7 filter on real numbers, by
//! lifting, with the symmetric extension of the signal at its ends.

// The 9/7 lifting steps (Table F.4).
const ALPHA: f32 = -1.586_134_3;
const BETA: f32 = -0.052_980_118;
const GAMMA: f32 = 0.882_911_1;
const DELTA: f32 = 0.443_506_87;
const K: f32 = 1.230_174_1;

// The index of the signal that position `i` stands for, mirrored at the ends
// of `[start, end)` (the periodic symmetric extension).
fn mirror(i: isize, start: isize, end: isize) -> isize {
    let length = end - start;
    if length == 1 {
        return start;
    }
    let period = 2 * (length - 1);
    let mut offset = (i - start).rem_euclid(period);
    if offset >= length {
        offset = period - offset;
    }
    start + offset
}

/// One-dimensional synthesis of `signal`, the samples from absolute position
/// `start`: even positions are low-pass, odd ones high-pass, interleaved.
pub fn synthesize_53(signal: &mut [i32], start: usize) {
    let n = signal.len();
    if n == 1 {
        if start % 2 == 1 {
            signal[0] /= 2;
        }
        return;
    }
    let (s, e) = (start as isize, (start + n) as isize);
    let get = |signal: &[i32], i: isize| signal[(mirror(i, s, e) - s) as usize];
    // Even samples first, then odd.
    for i in s..e {
        if i % 2 == 0 {
            let value =
                signal[(i - s) as usize] - ((get(signal, i - 1) + get(signal, i + 1) + 2) >> 2);
            signal[(i - s) as usize] = value;
        }
    }
    for i in s..e {
        if i % 2 != 0 {
            let value = signal[(i - s) as usize] + ((get(signal, i - 1) + get(signal, i + 1)) >> 1);
            signal[(i - s) as usize] = value;
        }
    }
}

/// Like [`synthesize_53`], with the 9/7 filter.
pub fn synthesize_97(signal: &mut [f32], start: usize) {
    let n = signal.len();
    if n == 1 {
        if start % 2 == 1 {
            signal[0] /= 2.0;
        }
        return;
    }
    let (s, e) = (start as isize, (start + n) as isize);
    let index = |i: isize| (mirror(i, s, e) - s) as usize;
    for i in s..e {
        let at = (i - s) as usize;
        if i % 2 == 0 {
            signal[at] *= K;
        } else {
            signal[at] /= K;
        }
    }
    for (even, factor) in [(true, DELTA), (false, GAMMA), (true, BETA), (false, ALPHA)] {
        for i in s..e {
            if (i % 2 == 0) == even {
                let neighbors = signal[index(i - 1)] + signal[index(i + 1)];
                signal[(i - s) as usize] -= factor * neighbors;
            }
        }
    }
}

/// A band of coefficients, row by row.
#[derive(Debug, Clone, Default)]
pub struct Band<T> {
    pub width: usize,
    pub height: usize,
    pub data: Vec<T>,
}

/// Puts the four bands of a level together, the low one of the level below
/// and the high-pass ones, into the image of `(x0, y0)` to `(x1, y1)`, and
/// synthesizes its rows then its columns with `filter`.
#[allow(clippy::too_many_arguments)]
pub fn synthesize_level<T: Copy + Default>(
    low: &Band<T>,
    hl: &Band<T>,
    lh: &Band<T>,
    hh: &Band<T>,
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    filter: fn(&mut [T], usize),
) -> Band<T> {
    let (width, height) = (x1 - x0, y1 - y0);
    let mut data = vec![T::default(); width * height];
    let (low_x0, high_x0) = (x0.div_ceil(2), x0 / 2);
    let (low_y0, high_y0) = (y0.div_ceil(2), y0 / 2);
    let pick = |band: &Band<T>, x: usize, y: usize| -> T {
        if x < band.width && y < band.height {
            band.data[y * band.width + x]
        } else {
            T::default()
        }
    };
    for y in 0..height {
        let ay = y0 + y;
        for x in 0..width {
            let ax = x0 + x;
            let (bx, x_high) = if ax.is_multiple_of(2) {
                (ax / 2 - low_x0, false)
            } else {
                (ax / 2 - high_x0, true)
            };
            let (by, y_high) = if ay.is_multiple_of(2) {
                (ay / 2 - low_y0, false)
            } else {
                (ay / 2 - high_y0, true)
            };
            data[y * width + x] = match (x_high, y_high) {
                (false, false) => pick(low, bx, by),
                (true, false) => pick(hl, bx, by),
                (false, true) => pick(lh, bx, by),
                (true, true) => pick(hh, bx, by),
            };
        }
    }
    if width > 0 {
        for row in data.chunks_mut(width) {
            filter(row, x0);
        }
    }
    let mut column = vec![T::default(); height];
    for x in 0..width {
        for y in 0..height {
            column[y] = data[y * width + x];
        }
        if height > 0 {
            filter(&mut column, y0);
        }
        for y in 0..height {
            data[y * width + x] = column[y];
        }
    }
    Band {
        width,
        height,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The 5/3 analysis of a signal (Annex F.4), to undo.
    fn analyze_53(signal: &[i32], start: usize) -> Vec<i32> {
        let n = signal.len() as isize;
        let (s, e) = (start as isize, start as isize + n);
        let mut y = signal.to_vec();
        let get = |y: &[i32], i: isize| y[(mirror(i, s, e) - s) as usize];
        for i in s..e {
            if i % 2 != 0 {
                y[(i - s) as usize] -= (get(&y, i - 1) + get(&y, i + 1)) >> 1;
            }
        }
        for i in s..e {
            if i % 2 == 0 {
                y[(i - s) as usize] += (get(&y, i - 1) + get(&y, i + 1) + 2) >> 2;
            }
        }
        y
    }

    #[test]
    fn the_53_synthesis_undoes_the_analysis_at_any_start() {
        let signal: Vec<i32> = (0..13).map(|i| (i * 37 % 101) - 50).collect();
        for start in 0..4 {
            for length in 2..13 {
                let mut y = analyze_53(&signal[..length], start);
                synthesize_53(&mut y, start);
                assert_eq!(y, &signal[..length], "start {start} length {length}");
            }
        }
    }

    // The 9/7 analysis (Annex F.4.8.2), to undo.
    fn analyze_97(signal: &[f32], start: usize) -> Vec<f32> {
        let n = signal.len() as isize;
        let (s, e) = (start as isize, start as isize + n);
        let mut y = signal.to_vec();
        let index = |i: isize| (mirror(i, s, e) - s) as usize;
        for (even, factor) in [(false, ALPHA), (true, BETA), (false, GAMMA), (true, DELTA)] {
            for i in s..e {
                if (i % 2 == 0) == even {
                    let neighbors = y[index(i - 1)] + y[index(i + 1)];
                    y[(i - s) as usize] += factor * neighbors;
                }
            }
        }
        for i in s..e {
            if i % 2 == 0 {
                y[(i - s) as usize] /= K;
            } else {
                y[(i - s) as usize] *= K;
            }
        }
        y
    }

    #[test]
    fn the_97_synthesis_undoes_the_analysis_at_any_start() {
        let signal: Vec<f32> = (0..13).map(|i| ((i * 37 % 101) - 50) as f32).collect();
        for start in 0..4 {
            for length in 2..13 {
                let mut y = analyze_97(&signal[..length], start);
                synthesize_97(&mut y, start);
                for (a, b) in y.iter().zip(&signal[..length]) {
                    assert!(
                        (a - b).abs() < 0.01,
                        "start {start} length {length}: {a} {b}"
                    );
                }
            }
        }
    }
}
