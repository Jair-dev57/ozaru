//! Checking RSA signatures (RFC 8017), with the paddings PKCS #1 v1.5 and PSS.

use super::Hash;
use super::modular::{Modulus, add_plain, from_bytes, less, mul_plain, to_bytes};

// The smallest keys accepted, as shorter ones can be broken, and the largest,
// which bounds the work a file can ask for.
const MIN_BITS: usize = 1024;
const MAX_BITS: usize = 8192;

/// A public key.
#[derive(Debug, Clone)]
pub struct RsaKey<'a> {
    pub modulus: &'a [u8],
    pub exponent: &'a [u8],
}

impl RsaKey<'_> {
    /// The signature to the power of the public exponent, as many bytes as the
    /// modulus, and the bits of the modulus. `None` if the key or the signature
    /// can't be right.
    fn open(&self, signature: &[u8]) -> Option<(Vec<u8>, usize)> {
        let start = self.exponent.iter().position(|&b| b != 0)?;
        let exponent = &self.exponent[start..];
        // An odd exponent of 3 or more, and of 64 bits at most.
        if exponent.len() > 8 || exponent.last()? & 1 == 0 || exponent == [1] {
            return None;
        }
        if self.modulus.len() > MAX_BITS / 8 + 1 {
            return None;
        }
        let modulus = Modulus::new(self.modulus)?;
        let bits = modulus.bits();
        if !(MIN_BITS..=MAX_BITS).contains(&bits) || signature.len() != bits.div_ceil(8) {
            return None;
        }
        let signature = from_bytes(signature, modulus.len())?;
        if !less(&signature, modulus.limbs()) {
            return None;
        }
        let result = modulus.leave(&modulus.pow(&modulus.enter(&signature), exponent));
        Some((to_bytes(&result, bits.div_ceil(8)), bits))
    }

    /// Whether `signature` signs `digest`, made with `hash`, with the padding of
    /// PKCS #1 v1.5.
    pub fn verify_pkcs1(&self, hash: Hash, digest: &[u8], signature: &[u8]) -> bool {
        let Some((opened, _)) = self.open(signature) else {
            return false;
        };
        // The whole block is built and compared, so that nothing can hide in
        // the parts a parser would skip. The parameters of the hash may be
        // written as null or left out.
        [true, false].iter().any(|&with_null| {
            let oid = hash.oid();
            let null: &[u8] = if with_null { &[0x05, 0x00] } else { &[] };
            let algorithm = 2 + oid.len() + null.len();
            let total = 2 + algorithm + 2 + digest.len();
            let mut expected = vec![0x30, total as u8, 0x30, algorithm as u8, 0x06];
            expected.push(oid.len() as u8);
            expected.extend_from_slice(oid);
            expected.extend_from_slice(null);
            expected.extend([0x04, digest.len() as u8]);
            expected.extend_from_slice(digest);
            let Some(filler) = opened.len().checked_sub(expected.len() + 3) else {
                return false;
            };
            filler >= 8
                && opened[..2] == [0, 1]
                && opened[2..2 + filler].iter().all(|&b| b == 0xFF)
                && opened[2 + filler] == 0
                && opened[3 + filler..] == expected[..]
        })
    }

    /// Whether `signature` signs `digest` with PSS, whose mask is made with
    /// `mask` and whose salt has `salt` bytes.
    pub fn verify_pss(
        &self,
        hash: Hash,
        mask: Hash,
        salt: usize,
        digest: &[u8],
        signature: &[u8],
    ) -> bool {
        let Some((opened, bits)) = self.open(signature) else {
            return false;
        };
        // The encoded message has one bit less than the modulus.
        let em_bits = bits - 1;
        let em_length = em_bits.div_ceil(8);
        let (spare, em) = opened.split_at(opened.len() - em_length);
        let hash_length = digest.len();
        let Some(db_length) = em_length.checked_sub(hash_length + 1) else {
            return false;
        };
        if spare.iter().any(|&b| b != 0) || db_length <= salt || em.last() != Some(&0xBC) {
            return false;
        }
        let (masked, rest) = em.split_at(db_length);
        let seed = &rest[..hash_length];
        let unused = 8 * em_length - em_bits;
        if unused > 0 && masked[0] >> (8 - unused) != 0 {
            return false;
        }
        // MGF1.
        let mut stream = Vec::with_capacity(db_length + 64);
        for counter in 0u32.. {
            if stream.len() >= db_length {
                break;
            }
            stream.extend(mask.digest(&[seed, &counter.to_be_bytes()]));
        }
        let mut db: Vec<u8> = masked.iter().zip(&stream).map(|(a, b)| a ^ b).collect();
        db[0] &= 0xFF >> unused;
        let zeros = db_length - salt - 1;
        if db[..zeros].iter().any(|&b| b != 0) || db[zeros] != 1 {
            return false;
        }
        let expected = hash.digest(&[&[0; 8], digest, &db[zeros + 1..]]);
        expected == seed
    }
}

/// A private key, with the parts that PKCS #1 keeps.
pub struct RsaPrivateKey<'a> {
    pub modulus: &'a [u8],
    pub public_exponent: &'a [u8],
    pub private_exponent: &'a [u8],
    pub prime1: &'a [u8],
    pub prime2: &'a [u8],
}

impl RsaPrivateKey<'_> {
    /// The signature of `digest`, made with `hash`, with the padding of PKCS #1
    /// v1.5. `random` hides the exponent from timing and power measurements: at
    /// least 8 bytes. The signature is checked with the public key before it is
    /// returned, so a fault never gives out a wrong one that would show the
    /// primes. `None` if the key isn't a good RSA key.
    pub fn sign_pkcs1(&self, hash: Hash, digest: &[u8], random: &[u8]) -> Option<Vec<u8>> {
        let modulus = Modulus::new(self.modulus)?;
        let bits = modulus.bits();
        if !(MIN_BITS..=MAX_BITS).contains(&bits) || random.len() < 8 {
            return None;
        }
        let size = bits.div_ceil(8);
        let oid = hash.oid();
        let algorithm = 2 + oid.len() + 2;
        let mut info = vec![
            0x30,
            (2 + algorithm + 2 + digest.len()) as u8,
            0x30,
            algorithm as u8,
        ];
        info.extend([0x06, oid.len() as u8]);
        info.extend_from_slice(oid);
        info.extend([0x05, 0x00, 0x04, digest.len() as u8]);
        info.extend_from_slice(digest);
        let filler = size.checked_sub(info.len() + 3)?;
        if filler < 8 {
            return None;
        }
        let mut block = vec![0x00, 0x01];
        block.extend(std::iter::repeat_n(0xFF, filler));
        block.push(0);
        block.extend(info);

        // d + k (p - 1)(q - 1) acts as d does, and changes with every signature.
        let words = modulus.len();
        let p = from_bytes(self.prime1, words)?;
        let q = from_bytes(self.prime2, words)?;
        let sub_one = |value: &[u64]| -> Vec<u64> {
            let mut value = value.to_vec();
            // The primes are odd, so one is taken from the lowest limb.
            value[0] &= !1;
            value
        };
        if p[0] & 1 == 0 || q[0] & 1 == 0 {
            return None;
        }
        let phi = mul_plain(&sub_one(&p), &sub_one(&q));
        let k = u64::from_be_bytes(random[..8].try_into().ok()?) | 1 << 63;
        let d = from_bytes(self.private_exponent, words)?;
        let blinded = add_plain(&d, &mul_plain(&phi, &[k]));
        let exponent = to_bytes(&blinded, blinded.len() * 8);

        let message = from_bytes(&block, words)?;
        let signature = modulus.leave(&modulus.pow(&modulus.enter(&message), &exponent));
        let signature = to_bytes(&signature, size);

        let public = RsaKey {
            modulus: self.modulus,
            exponent: self.public_exponent,
        };
        public
            .verify_pkcs1(hash, digest, &signature)
            .then_some(signature)
    }
}
