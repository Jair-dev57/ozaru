//! Checking ECDSA signatures (FIPS 186-5) on the NIST curves P-256, P-384 and
//! P-521.

use super::modular::{Modulus, add_plain, from_bytes, is_zero, less, mul_plain, to_bytes};
use super::{Hash, hmac};

/// A curve `y^2 = x^3 - 3x + b` over the integers modulo a prime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    P256,
    P384,
    P521,
}

struct Parameters {
    p: &'static str,
    b: &'static str,
    // The order of the base point.
    n: &'static str,
    x: &'static str,
    y: &'static str,
}

const P256: Parameters = Parameters {
    p: "ffffffff00000001000000000000000000000000ffffffffffffffffffffffff",
    b: "5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b",
    n: "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551",
    x: "6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296",
    y: "4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5",
};

const P384: Parameters = Parameters {
    p: "fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff",
    b: "b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aef",
    n: "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973",
    x: "aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e3872760ab7",
    y: "3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d7c90ea0e5f",
};

const P521: Parameters = Parameters {
    p: "01ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
    b: "0051953eb9618e1c9a1f929a21a0b68540eea2da725b99b315f3b8b489918ef109e156193951ec7e937b1652c0bd3bb1bf073573df883d2c34f1ef451fd46b503f00",
    n: "01fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffa51868783bf2f966b7fcc0148f709a5d03bb5c9b8899c47aebb6fb71e91386409",
    x: "00c6858e06b70404e9cd9e3ecb662395b4429c648139053fb521f828af606b4d3dbaa14b5e77efe75928fe1dc127a2ffa8de3348b3c1856a429bf97e7e31c2e5bd66",
    y: "011839296a789a3bc0045c8a5fb42c7d1bd998f54449579b446817afbd17273e662c97ee72995ef42640c550b9013fad0761353c7086a272c24088be94769fd16650",
};

fn hex(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks(2)
        .map(|pair| {
            pair.iter().fold(0, |value, &digit| {
                value * 16 + char::from(digit).to_digit(16).unwrap_or(0) as u8
            })
        })
        .collect()
}

// A point in Jacobian coordinates, in Montgomery's form: (x / z^2, y / z^3).
// The point at infinity has z zero.
#[derive(Clone)]
struct Point {
    x: Vec<u64>,
    y: Vec<u64>,
    z: Vec<u64>,
}

struct Field {
    p: Modulus,
}

impl Field {
    fn infinity(&self) -> Point {
        let zero = vec![0u64; self.p.len()];
        Point {
            x: zero.clone(),
            y: zero.clone(),
            z: zero,
        }
    }

    fn twice(&self, a: &[u64]) -> Vec<u64> {
        self.p.add(a, a)
    }

    fn double(&self, point: &Point) -> Point {
        if is_zero(&point.z) || is_zero(&point.y) {
            return self.infinity();
        }
        let p = &self.p;
        // The formulas for a = -3.
        let delta = p.mul(&point.z, &point.z);
        let gamma = p.mul(&point.y, &point.y);
        let beta = p.mul(&point.x, &gamma);
        let product = p.mul(&p.sub(&point.x, &delta), &p.add(&point.x, &delta));
        let alpha = p.add(&self.twice(&product), &product);
        let four_beta = self.twice(&self.twice(&beta));
        let x = p.sub(&p.mul(&alpha, &alpha), &self.twice(&four_beta));
        let sum = p.add(&point.y, &point.z);
        let z = p.sub(&p.sub(&p.mul(&sum, &sum), &gamma), &delta);
        let eight_gamma_squared = self.twice(&self.twice(&self.twice(&p.mul(&gamma, &gamma))));
        let y = p.sub(&p.mul(&alpha, &p.sub(&four_beta, &x)), &eight_gamma_squared);
        Point { x, y, z }
    }

    fn add(&self, a: &Point, b: &Point) -> Point {
        if is_zero(&a.z) {
            return b.clone();
        }
        if is_zero(&b.z) {
            return a.clone();
        }
        let p = &self.p;
        let z1z1 = p.mul(&a.z, &a.z);
        let z2z2 = p.mul(&b.z, &b.z);
        let u1 = p.mul(&a.x, &z2z2);
        let u2 = p.mul(&b.x, &z1z1);
        let s1 = p.mul(&a.y, &p.mul(&b.z, &z2z2));
        let s2 = p.mul(&b.y, &p.mul(&a.z, &z1z1));
        let h = p.sub(&u2, &u1);
        let r = p.sub(&s2, &s1);
        if is_zero(&h) {
            // The same point, or its opposite.
            return if is_zero(&r) {
                self.double(a)
            } else {
                self.infinity()
            };
        }
        let hh = p.mul(&h, &h);
        let hhh = p.mul(&h, &hh);
        let v = p.mul(&u1, &hh);
        let x = p.sub(&p.sub(&p.mul(&r, &r), &hhh), &self.twice(&v));
        let y = p.sub(&p.mul(&r, &p.sub(&v, &x)), &p.mul(&s1, &hhh));
        let z = p.mul(&h, &p.mul(&a.z, &b.z));
        Point { x, y, z }
    }
}

// The leftmost bits of `digest`, as many as the order has, as a number.
fn bits_to_integer(digest: &[u8], order: &Modulus) -> Option<Vec<u64>> {
    let words = order.len();
    let digest = &digest[..digest.len().min(order.bits().div_ceil(8))];
    let mut e = from_bytes(digest, words)?;
    let spare = (digest.len() * 8).saturating_sub(order.bits());
    if spare > 0 {
        for index in 0..words {
            let above = e.get(index + 1).copied().unwrap_or(0);
            e[index] = e[index] >> spare | above << (64 - spare);
        }
    }
    Some(e)
}

impl Curve {
    fn parameters(self) -> &'static Parameters {
        match self {
            Self::P256 => &P256,
            Self::P384 => &P384,
            Self::P521 => &P521,
        }
    }

    /// Whether `(r, s)` is a signature of `digest` with the key `point`, written
    /// uncompressed: a byte 4 and the two coordinates.
    pub fn verify(self, point: &[u8], digest: &[u8], r: &[u8], s: &[u8]) -> bool {
        self.check(point, digest, r, s).unwrap_or(false)
    }

    fn check(self, point: &[u8], digest: &[u8], r: &[u8], s: &[u8]) -> Option<bool> {
        let parameters = self.parameters();
        let field = Field {
            p: Modulus::new(&hex(parameters.p))?,
        };
        let order = Modulus::new(&hex(parameters.n))?;
        let (p, length) = (&field.p, field.p.len());
        let bytes = p.bits().div_ceil(8);

        // The key must be a point of the curve other than infinity.
        let (&4, coordinates) = point.split_first()? else {
            return Some(false);
        };
        if coordinates.len() != 2 * bytes {
            return Some(false);
        }
        let x = from_bytes(&coordinates[..bytes], length)?;
        let y = from_bytes(&coordinates[bytes..], length)?;
        if !less(&x, p.limbs()) || !less(&y, p.limbs()) {
            return Some(false);
        }
        let (x, y) = (p.enter(&x), p.enter(&y));
        let b = p.enter(&from_bytes(&hex(parameters.b), length)?);
        let three_x = p.add(&p.add(&x, &x), &x);
        let right = p.add(&p.sub(&p.mul(&p.mul(&x, &x), &x), &three_x), &b);
        if p.mul(&y, &y) != right {
            return Some(false);
        }

        // r and s from 1 to the order less one.
        let words = order.len();
        let r = from_bytes(r, words)?;
        let s = from_bytes(s, words)?;
        for value in [&r, &s] {
            if is_zero(value) || !less(value, order.limbs()) {
                return Some(false);
            }
        }
        let mut e = bits_to_integer(digest, &order)?;
        if !less(&e, order.limbs()) {
            e = order.sub(&e, order.limbs());
        }

        // w = 1 / s, by Fermat, as the order is prime.
        let two = from_bytes(&[2], words)?;
        let exponent = super::modular::to_bytes(&order.sub(order.limbs(), &two), words * 8);
        let w = order.pow(&order.enter(&s), &exponent);
        // A product with one factor in Montgomery's form is a plain number.
        let u1 = order.mul(&e, &w);
        let u2 = order.mul(&r, &w);

        let mut one = vec![0u64; length];
        one[0] = 1;
        let one = p.enter(&one);
        let base = Point {
            x: p.enter(&from_bytes(&hex(parameters.x), length)?),
            y: p.enter(&from_bytes(&hex(parameters.y), length)?),
            z: one.clone(),
        };
        let key = Point { x, y, z: one };
        let both = field.add(&base, &key);
        // u1 G + u2 Q, one bit of each at a time.
        let mut result = field.infinity();
        for bit in (0..words * 64).rev() {
            result = field.double(&result);
            let first = u1[bit / 64] >> (bit % 64) & 1 == 1;
            let second = u2[bit / 64] >> (bit % 64) & 1 == 1;
            match (first, second) {
                (true, true) => result = field.add(&result, &both),
                (true, false) => result = field.add(&result, &base),
                (false, true) => result = field.add(&result, &key),
                (false, false) => {}
            }
        }
        if is_zero(&result.z) {
            return Some(false);
        }
        // x = X / Z^2, then modulo the order.
        let exponent =
            super::modular::to_bytes(&p.sub(p.limbs(), &from_bytes(&[2], length)?), length * 8);
        let inverse = p.pow(&result.z, &exponent);
        let x = p.leave(&p.mul(&result.x, &p.mul(&inverse, &inverse)));
        let x = super::modular::to_bytes(&x, bytes);
        let mut x = from_bytes(&x, words)?;
        if !less(&x, order.limbs()) {
            x = order.sub(&x, order.limbs());
        }
        Some(x == r)
    }
}

impl Curve {
    // The base point, in Montgomery's form.
    fn base(self, field: &Field) -> Option<Point> {
        let parameters = self.parameters();
        let length = field.p.len();
        let mut one = vec![0u64; length];
        one[0] = 1;
        Some(Point {
            x: field.p.enter(&from_bytes(&hex(parameters.x), length)?),
            y: field.p.enter(&from_bytes(&hex(parameters.y), length)?),
            z: field.p.enter(&one),
        })
    }

    // `scalar` times `point`, with the scalar's bits taken from the top.
    fn multiply(field: &Field, point: &Point, scalar: &[u64]) -> Point {
        let mut result = field.infinity();
        for bit in (0..scalar.len() * 64).rev() {
            result = field.double(&result);
            if scalar[bit / 64] >> (bit % 64) & 1 == 1 {
                result = field.add(&result, point);
            }
        }
        result
    }

    // The coordinates of a point, as plain numbers, or `None` at infinity.
    fn affine(field: &Field, point: &Point) -> Option<(Vec<u64>, Vec<u64>)> {
        let p = &field.p;
        if is_zero(&point.z) {
            return None;
        }
        let length = p.len();
        let exponent = to_bytes(&p.sub(p.limbs(), &from_bytes(&[2], length)?), length * 8);
        let inverse = p.pow(&point.z, &exponent);
        let square = p.mul(&inverse, &inverse);
        let x = p.leave(&p.mul(&point.x, &square));
        let y = p.leave(&p.mul(&point.y, &p.mul(&square, &inverse)));
        Some((x, y))
    }

    /// The public key of a private key, written uncompressed. `None` unless the
    /// private key is from 1 to the order less one.
    pub fn public_key(self, private: &[u8]) -> Option<Vec<u8>> {
        let parameters = self.parameters();
        let field = Field {
            p: Modulus::new(&hex(parameters.p))?,
        };
        let order = Modulus::new(&hex(parameters.n))?;
        let d = from_bytes(private, order.len())?;
        if is_zero(&d) || !less(&d, order.limbs()) {
            return None;
        }
        let point = Self::multiply(&field, &self.base(&field)?, &d);
        let (x, y) = Self::affine(&field, &point)?;
        let bytes = field.p.bits().div_ceil(8);
        let mut out = vec![4];
        out.extend(to_bytes(&x, bytes));
        out.extend(to_bytes(&y, bytes));
        Some(out)
    }

    /// The signature `(r, s)` of `digest` by a private key, each as many bytes
    /// as the order has. The nonce is made from the key and the digest, as RFC
    /// 6979 says, so a poor source of random numbers can't leak the key;
    /// `random` only hides the work from timing and power measurements. The
    /// signature is checked before it is returned.
    pub fn sign(
        self,
        private: &[u8],
        hash: Hash,
        digest: &[u8],
        random: &[u8],
    ) -> Option<(Vec<u8>, Vec<u8>)> {
        let parameters = self.parameters();
        let field = Field {
            p: Modulus::new(&hex(parameters.p))?,
        };
        let order = Modulus::new(&hex(parameters.n))?;
        let words = order.len();
        let size = order.bits().div_ceil(8);
        let d = from_bytes(private, words)?;
        if is_zero(&d) || !less(&d, order.limbs()) {
            return None;
        }
        let mut e = bits_to_integer(digest, &order)?;
        if !less(&e, order.limbs()) {
            e = order.sub(&e, order.limbs());
        }

        // The nonce of RFC 6979, section 3.2.
        let secret = to_bytes(&d, size);
        let hashed = to_bytes(&e, size);
        let hlen = hash.digest(&[&[]]).len();
        let mut v = vec![1u8; hlen];
        let mut key = vec![0u8; hlen];
        for marker in [0u8, 1] {
            key = hmac(hash, &key, &[&v, &[marker], &secret, &hashed]);
            v = hmac(hash, &key, &[&v]);
        }
        let (k, r) = loop {
            let mut stream = Vec::new();
            while stream.len() < size {
                v = hmac(hash, &key, &[&v]);
                stream.extend_from_slice(&v);
            }
            let k = bits_to_integer(&stream, &order)?;
            if !is_zero(&k) && less(&k, order.limbs()) {
                // k + r n is the same point, with other bits to work through.
                let mut blinded = k.clone();
                if random.len() >= 8 {
                    let extra = u64::from_be_bytes(random[..8].try_into().ok()?);
                    blinded = add_plain(&k, &mul_plain(order.limbs(), &[extra]));
                }
                let point = Self::multiply(&field, &self.base(&field)?, &blinded);
                let (x, _) = Self::affine(&field, &point)?;
                // x is below p, which is less than twice the order.
                let mut reduced = from_bytes(&to_bytes(&x, field.p.len() * 8), words)?;
                while !less(&reduced, order.limbs()) {
                    reduced = order.sub(&reduced, order.limbs());
                }
                if !is_zero(&reduced) {
                    break (k, reduced);
                }
            }
            key = hmac(hash, &key, &[&v, &[0]]);
            v = hmac(hash, &key, &[&v]);
        };
        // s = (e + r d) / k.
        let two = from_bytes(&[2], words)?;
        let exponent = to_bytes(&order.sub(order.limbs(), &two), words * 8);
        let inverse = order.pow(&order.enter(&k), &exponent);
        let rd = order.mul(&order.enter(&r), &d);
        let sum = order.add(&e, &rd);
        let s = order.mul(&inverse, &sum);
        if is_zero(&s) {
            return None;
        }
        let (r, s) = (to_bytes(&r, size), to_bytes(&s, size));
        let public = self.public_key(private)?;
        self.verify(&public, digest, &r, &s).then_some((r, s))
    }
}
