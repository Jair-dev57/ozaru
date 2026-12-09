#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::crypto::{Curve, Hash, RsaKey};

// Checks RSA and ECDSA signatures made of the input. It never panics, and a
// signature made up never checks.
fuzz_target!(|data: &[u8]| {
    let Some((&first, rest)) = data.split_first() else {
        return;
    };
    let hash = [Hash::Sha1, Hash::Sha256, Hash::Sha384, Hash::Sha512][usize::from(first & 3)];
    let digest = hash.digest(&[rest]);
    let (key, rest) = rest.split_at(rest.len() / 2);
    let (signature, exponent) = rest.split_at(rest.len() - rest.len().min(4));
    if key.len() <= 512 {
        let key = RsaKey {
            modulus: key,
            exponent,
        };
        key.verify_pkcs1(hash, &digest, signature);
        key.verify_pss(hash, hash, usize::from(first >> 2), &digest, signature);
    }
    let curve = [Curve::P256, Curve::P384, Curve::P521][usize::from(first >> 2) % 3];
    let (r, s) = signature.split_at(signature.len() / 2);
    assert!(!curve.verify(key, &digest, r, s));
});
