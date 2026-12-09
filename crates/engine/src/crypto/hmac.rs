//! HMAC (RFC 2104) and PBKDF2 (RFC 8018), which protect private keys in files.

use super::Hash;

fn block_size(hash: Hash) -> usize {
    match hash {
        Hash::Sha1 | Hash::Sha256 => 64,
        Hash::Sha384 | Hash::Sha512 => 128,
    }
}

/// The HMAC of the pieces of `parts`, one after another, with `key`.
pub fn hmac(hash: Hash, key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let size = block_size(hash);
    let mut padded = vec![0u8; size];
    if key.len() > size {
        let digest = hash.digest(&[key]);
        padded[..digest.len()].copy_from_slice(&digest);
    } else {
        padded[..key.len()].copy_from_slice(key);
    }
    let inner: Vec<u8> = padded.iter().map(|b| b ^ 0x36).collect();
    let outer: Vec<u8> = padded.iter().map(|b| b ^ 0x5C).collect();
    let mut all: Vec<&[u8]> = vec![&inner];
    all.extend_from_slice(parts);
    let first = hash.digest(&all);
    hash.digest(&[&outer, &first])
}

/// `length` bytes of the key that PBKDF2 makes from `password` and `salt` with
/// `iterations` rounds of HMAC.
pub fn pbkdf2(hash: Hash, password: &[u8], salt: &[u8], iterations: u32, length: usize) -> Vec<u8> {
    let mut key = Vec::with_capacity(length);
    let mut block = 1u32;
    while key.len() < length {
        let mut u = hmac(hash, password, &[salt, &block.to_be_bytes()]);
        let mut total = u.clone();
        for _ in 1..iterations {
            u = hmac(hash, password, &[&u]);
            total.iter_mut().zip(&u).for_each(|(t, u)| *t ^= u);
        }
        key.extend_from_slice(&total);
        block += 1;
    }
    key.truncate(length);
    key
}

/// The key of PKCS #12 (RFC 7292, appendix B): `id` is 1 for an encryption key,
/// 2 for an initialisation vector and 3 for the key of a MAC. `password` is
/// already in BMPString form, with its two zero bytes.
pub fn pkcs12_key(
    hash: Hash,
    id: u8,
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    length: usize,
) -> Vec<u8> {
    let v = block_size(hash);
    let repeat = |data: &[u8]| -> Vec<u8> {
        if data.is_empty() {
            return Vec::new();
        }
        let size = v * data.len().div_ceil(v);
        (0..size).map(|i| data[i % data.len()]).collect()
    };
    let mut input = repeat(salt);
    input.extend(repeat(password));
    let diversifier = vec![id; v];
    let mut key = Vec::with_capacity(length);
    while key.len() < length {
        let mut a = hash.digest(&[&diversifier, &input]);
        for _ in 1..iterations {
            a = hash.digest(&[&a]);
        }
        key.extend_from_slice(&a);
        if key.len() >= length {
            break;
        }
        // B is A repeated to v bytes; each v-byte block of the input gets B + 1.
        let b: Vec<u8> = (0..v).map(|i| a[i % a.len()]).collect();
        for chunk in input.chunks_mut(v) {
            let mut carry = 1u16;
            for (byte, &add) in chunk.iter_mut().zip(&b).rev() {
                let sum = u16::from(*byte) + u16::from(add) + carry;
                *byte = sum as u8;
                carry = sum >> 8;
            }
        }
    }
    key.truncate(length);
    key
}
