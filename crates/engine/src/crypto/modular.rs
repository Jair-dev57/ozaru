//! Arithmetic modulo a large odd number, for checking RSA and ECDSA signatures.
//!
//! Numbers are limbs of 64 bits, the least significant first, as many as the
//! modulus has, and products are in Montgomery's form. It is only used with
//! public values: it takes no care to run in constant time, so it must never
//! hold a private key without the blinding that its callers add.

/// An odd modulus and what multiplying modulo it takes.
#[derive(Debug, Clone)]
pub(crate) struct Modulus {
    limbs: Vec<u64>,
    // The inverse of the modulus modulo 2^64, negated.
    inverse: u64,
    // 2^(128 * limbs) modulo it, which takes a number into Montgomery's form.
    square: Vec<u64>,
}

/// `bytes`, most significant first, as `length` limbs, or `None` if the number
/// doesn't fit.
pub(crate) fn from_bytes(bytes: &[u8], length: usize) -> Option<Vec<u64>> {
    let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
    let bytes = &bytes[start..];
    if bytes.len() > length * 8 {
        return None;
    }
    let mut limbs = vec![0u64; length];
    for (index, &byte) in bytes.iter().rev().enumerate() {
        limbs[index / 8] |= u64::from(byte) << (index % 8 * 8);
    }
    Some(limbs)
}

/// The last `length` bytes of a number, most significant first.
pub(crate) fn to_bytes(limbs: &[u64], length: usize) -> Vec<u8> {
    (0..length)
        .rev()
        .map(|index| {
            limbs
                .get(index / 8)
                .map_or(0, |limb| (limb >> (index % 8 * 8)) as u8)
        })
        .collect()
}

/// `a * b`, as `a.len() + b.len()` limbs.
pub(crate) fn mul_plain(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut out = vec![0u64; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        let mut carry = 0u128;
        for (j, &y) in b.iter().enumerate() {
            let sum = u128::from(out[i + j]) + u128::from(x) * u128::from(y) + carry;
            out[i + j] = sum as u64;
            carry = sum >> 64;
        }
        out[i + b.len()] = carry as u64;
    }
    out
}

/// `a + b`, with one limb more than the longer.
pub(crate) fn add_plain(a: &[u64], b: &[u64]) -> Vec<u64> {
    let length = a.len().max(b.len());
    let mut out = Vec::with_capacity(length + 1);
    let mut carry = false;
    for index in 0..length {
        let (first, over) = a
            .get(index)
            .copied()
            .unwrap_or(0)
            .overflowing_add(b.get(index).copied().unwrap_or(0));
        let (second, again) = first.overflowing_add(u64::from(carry));
        out.push(second);
        carry = over || again;
    }
    out.push(u64::from(carry));
    out
}

pub(crate) fn is_zero(a: &[u64]) -> bool {
    a.iter().all(|&limb| limb == 0)
}

/// Whether `a` is less than `b`, of as many limbs.
pub(crate) fn less(a: &[u64], b: &[u64]) -> bool {
    a.iter()
        .rev()
        .zip(b.iter().rev())
        .find(|(a, b)| a != b)
        .is_some_and(|(a, b)| a < b)
}

// `a - b` in place, and whether it borrowed.
fn subtract(a: &mut [u64], b: &[u64]) -> bool {
    let mut borrow = false;
    for (a, &b) in a.iter_mut().zip(b) {
        let (first, under) = a.overflowing_sub(b);
        let (second, again) = first.overflowing_sub(u64::from(borrow));
        *a = second;
        borrow = under || again;
    }
    borrow
}

impl Modulus {
    /// `None` unless `bytes` is an odd number above 2.
    pub fn new(bytes: &[u8]) -> Option<Self> {
        let start = bytes.iter().position(|&b| b != 0)?;
        let length = (bytes.len() - start).div_ceil(8);
        let limbs = from_bytes(bytes, length)?;
        if limbs[0] & 1 == 0 || (length == 1 && limbs[0] < 3) {
            return None;
        }
        // Newton's iteration doubles the correct bits each time.
        let mut inverse = 1u64;
        for _ in 0..6 {
            inverse = inverse.wrapping_mul(2u64.wrapping_sub(limbs[0].wrapping_mul(inverse)));
        }
        let mut modulus = Self {
            inverse: inverse.wrapping_neg(),
            square: Vec::new(),
            limbs,
        };
        let mut square = vec![0u64; length];
        square[0] = 1;
        for _ in 0..length * 128 {
            square = modulus.add(&square, &square);
        }
        modulus.square = square;
        Some(modulus)
    }

    pub fn len(&self) -> usize {
        self.limbs.len()
    }

    pub fn limbs(&self) -> &[u64] {
        &self.limbs
    }

    /// The length of the modulus in bits.
    pub fn bits(&self) -> usize {
        let top = self.limbs.last().map_or(0, |limb| limb.leading_zeros());
        self.limbs.len() * 64 - top as usize
    }

    /// `a + b`, both less than the modulus.
    pub fn add(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut carry = false;
        let mut sum: Vec<u64> = a
            .iter()
            .zip(b)
            .map(|(&a, &b)| {
                let (first, over) = a.overflowing_add(b);
                let (second, again) = first.overflowing_add(u64::from(carry));
                carry = over || again;
                second
            })
            .collect();
        if carry || !less(&sum, &self.limbs) {
            subtract(&mut sum, &self.limbs);
        }
        sum
    }

    /// `a - b`, both less than the modulus.
    pub fn sub(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let mut difference = a.to_vec();
        if subtract(&mut difference, b) {
            let mut carry = false;
            for (d, &n) in difference.iter_mut().zip(&self.limbs) {
                let (first, over) = d.overflowing_add(n);
                let (second, again) = first.overflowing_add(u64::from(carry));
                *d = second;
                carry = over || again;
            }
        }
        difference
    }

    /// Montgomery's product, `a * b / 2^(64 * len)`.
    pub fn mul(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let length = self.limbs.len();
        let mut t = vec![0u64; length + 2];
        for &b in b {
            let mut carry = 0u128;
            for j in 0..length {
                let sum = u128::from(t[j]) + u128::from(a[j]) * u128::from(b) + carry;
                t[j] = sum as u64;
                carry = sum >> 64;
            }
            let sum = u128::from(t[length]) + carry;
            t[length] = sum as u64;
            t[length + 1] = (sum >> 64) as u64;

            let m = t[0].wrapping_mul(self.inverse);
            let mut carry = (u128::from(t[0]) + u128::from(m) * u128::from(self.limbs[0])) >> 64;
            for j in 1..length {
                let sum = u128::from(t[j]) + u128::from(m) * u128::from(self.limbs[j]) + carry;
                t[j - 1] = sum as u64;
                carry = sum >> 64;
            }
            let sum = u128::from(t[length]) + carry;
            t[length - 1] = sum as u64;
            t[length] = t[length + 1].wrapping_add((sum >> 64) as u64);
        }
        let over = t[length] != 0;
        t.truncate(length);
        if over || !less(&t, &self.limbs) {
            subtract(&mut t, &self.limbs);
        }
        t
    }

    /// `a`, less than the modulus, in Montgomery's form.
    pub fn enter(&self, a: &[u64]) -> Vec<u64> {
        self.mul(a, &self.square)
    }

    /// The number that `a` is the Montgomery form of.
    pub fn leave(&self, a: &[u64]) -> Vec<u64> {
        let mut one = vec![0u64; self.len()];
        one[0] = 1;
        self.mul(a, &one)
    }

    /// `base`, in Montgomery's form, to the power of `exponent`, bytes most
    /// significant first. The result is in Montgomery's form.
    pub fn pow(&self, base: &[u64], exponent: &[u8]) -> Vec<u64> {
        let mut one = vec![0u64; self.len()];
        one[0] = 1;
        let mut result = self.enter(&one);
        for &byte in exponent {
            for bit in (0..8).rev() {
                result = self.mul(&result, &result);
                if byte >> bit & 1 == 1 {
                    result = self.mul(&result, base);
                }
            }
        }
        result
    }
}
