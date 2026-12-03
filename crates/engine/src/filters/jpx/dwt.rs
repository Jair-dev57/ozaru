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
// of `[start, end)` (the periodic symmetric extension), for the tests.
#[cfg(test)]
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

/// A band of coefficients, row by row.
#[derive(Debug, Clone, Default)]
pub struct Band<T> {
    pub width: usize,
    pub height: usize,
    pub data: Vec<T>,
}

// The index of a neighbor of the signal `[start, end)`, reflected once at its
// ends: lifting only reaches one sample past them, and the signal has two or
// more samples.
#[inline]
fn reflect(i: isize, start: isize, end: isize) -> usize {
    let r = if i < start {
        2 * start - i
    } else if i >= end {
        2 * (end - 1) - i
    } else {
        i
    };
    (r - start) as usize
}

// One lifting step over the samples of one parity of `[start, end)`: each gets
// `step` of its two neighbors, read through `get` and written by `set`.
#[inline]
fn lift(start: isize, end: isize, odd: bool, mut apply: impl FnMut(usize, usize, usize)) {
    let first = if (start.rem_euclid(2) == 1) == odd {
        start
    } else {
        start + 1
    };
    let mut i = first;
    while i < end {
        apply(
            (i - start) as usize,
            reflect(i - 1, start, end),
            reflect(i + 1, start, end),
        );
        i += 2;
    }
}

// The steps of the filter: the scaling of the 9/7 filter, then the liftings,
// each as (odd samples, how the neighbors change it).
fn steps(reversible: bool) -> Vec<(bool, Step)> {
    if reversible {
        vec![(false, Step::Low53), (true, Step::High53)]
    } else {
        vec![
            (false, Step::Scale(K)),
            (true, Step::Scale(1.0 / K)),
            (false, Step::Lift(DELTA)),
            (true, Step::Lift(GAMMA)),
            (false, Step::Lift(BETA)),
            (true, Step::Lift(ALPHA)),
        ]
    }
}

#[derive(Clone, Copy)]
enum Step {
    Scale(f32),
    Lift(f32),
    Low53,
    High53,
}

/// One-dimensional synthesis of `signal`, the samples from absolute position
/// `start`: even positions are low-pass, odd ones high-pass, interleaved. The
/// 5/3 filter on whole numbers held in reals, exactly, or the 9/7 filter.
pub fn synthesize(signal: &mut [f32], start: usize, reversible: bool) {
    let n = signal.len();
    if n == 1 {
        if start % 2 == 1 {
            signal[0] = if reversible {
                (signal[0] / 2.0).floor()
            } else {
                signal[0] / 2.0
            };
        }
        return;
    }
    let (s, e) = (start as isize, (start + n) as isize);
    for (odd, step) in steps(reversible) {
        // The samples of the parity: their neighbors inside are one either
        // side, and the ends are reflected.
        let first = usize::from((s.rem_euclid(2) == 1) != odd);
        let at = |signal: &[f32], i: usize| -> (f32, f32) {
            if i == 0 || i + 1 == n {
                let a = s + i as isize;
                (signal[reflect(a - 1, s, e)], signal[reflect(a + 1, s, e)])
            } else {
                (signal[i - 1], signal[i + 1])
            }
        };
        let mut i = first;
        match step {
            Step::Scale(k) => {
                while i < n {
                    signal[i] *= k;
                    i += 2;
                }
            }
            Step::Lift(f) => {
                while i < n {
                    let (l, r) = at(signal, i);
                    signal[i] -= f * (l + r);
                    i += 2;
                }
            }
            Step::Low53 => {
                while i < n {
                    let (l, r) = at(signal, i);
                    signal[i] -= ((l + r + 2.0) / 4.0).floor();
                    i += 2;
                }
            }
            Step::High53 => {
                while i < n {
                    let (l, r) = at(signal, i);
                    signal[i] += ((l + r) / 2.0).floor();
                    i += 2;
                }
            }
        }
    }
}

// Row `i` of `data`, to change, and rows `l` and `r`, its neighbors, which
// are of the other parity (and may be the same row).
fn rows(
    data: &mut [f32],
    width: usize,
    i: usize,
    l: usize,
    r: usize,
) -> (&mut [f32], &[f32], &[f32]) {
    // Split around row `i`: its neighbors are wholly before or after it.
    let (before, rest) = data.split_at_mut(i * width);
    let (row, after) = rest.split_at_mut(width);
    let pick = |n: usize| -> &[f32] {
        if n < i {
            &before[n * width..(n + 1) * width]
        } else {
            &after[(n - i - 1) * width..(n - i) * width]
        }
    };
    let (left, right) = (pick(l), pick(r));
    (row, left, right)
}

// Row `y` of `band`, or nothing past its last.
fn row_of(band: &Band<f32>, y: usize) -> &[f32] {
    if y < band.height {
        &band.data[y * band.width..(y + 1) * band.width]
    } else {
        &[]
    }
}

/// Puts the four bands of a level together, the low one of the level below
/// and the high-pass ones, into the image of `(x0, y0)` to `(x1, y1)`, and
/// synthesizes its rows, then its columns, a whole row at a time.
#[allow(clippy::too_many_arguments)]
pub fn synthesize_level(
    low: &Band<f32>,
    hl: &Band<f32>,
    lh: &Band<f32>,
    hh: &Band<f32>,
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
    reversible: bool,
) -> Band<f32> {
    let (width, height) = (x1 - x0, y1 - y0);
    let mut data = vec![0.0f32; width * height];
    if width == 0 || height == 0 {
        return Band {
            width,
            height,
            data,
        };
    }
    // The first column (and row) of the image is low-pass if its absolute
    // position is even.
    let x_low_first = x0.is_multiple_of(2);
    let y_low_first = y0.is_multiple_of(2);
    for (y, out) in data.chunks_mut(width).enumerate() {
        let low_row = (y % 2 == 0) == y_low_first;
        // In either parity, the row of the band is half the row's index.
        let by = y / 2;
        let (left, right) = if low_row {
            (row_of(low, by), row_of(hl, by))
        } else {
            (row_of(lh, by), row_of(hh, by))
        };
        let (first, second) = if x_low_first {
            (left, right)
        } else {
            (right, left)
        };
        for (x, value) in out.iter_mut().enumerate() {
            let source = if x % 2 == 0 { first } else { second };
            *value = source.get(x / 2).copied().unwrap_or(0.0);
        }
        synthesize(out, x0, reversible);
    }
    // The columns, as operations on whole rows.
    if height == 1 {
        if y0 % 2 == 1 {
            for v in &mut data {
                *v = if reversible {
                    (*v / 2.0).floor()
                } else {
                    *v / 2.0
                };
            }
        }
    } else {
        let (s, e) = (y0 as isize, (y0 + height) as isize);
        for (odd, step) in steps(reversible) {
            lift(s, e, odd, |i, l, r| {
                // Row `i`, changed by rows `l` and `r` (rows of the other
                // parity, so not `i`).
                let (row, left, right) = rows(&mut data, width, i, l, r);
                match step {
                    Step::Scale(k) => row.iter_mut().for_each(|v| *v *= k),
                    Step::Lift(f) => {
                        for ((v, a), b) in row.iter_mut().zip(left).zip(right) {
                            *v -= f * (a + b);
                        }
                    }
                    Step::Low53 => {
                        for ((v, a), b) in row.iter_mut().zip(left).zip(right) {
                            *v -= ((a + b + 2.0) / 4.0).floor();
                        }
                    }
                    Step::High53 => {
                        for ((v, a), b) in row.iter_mut().zip(left).zip(right) {
                            *v += ((a + b) / 2.0).floor();
                        }
                    }
                }
            });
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
                let mut y: Vec<f32> = analyze_53(&signal[..length], start)
                    .iter()
                    .map(|&v| v as f32)
                    .collect();
                synthesize(&mut y, start, true);
                let back: Vec<i32> = y.iter().map(|&v| v as i32).collect();
                assert_eq!(back, &signal[..length], "start {start} length {length}");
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
                synthesize(&mut y, start, false);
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
