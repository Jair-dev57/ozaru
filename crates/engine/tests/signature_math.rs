//! The engine's checking of RSA and ECDSA signatures against signatures made by
//! OpenSSL: see tests/corpus/vectors.py. `OZARU_VECTORS` names another file of
//! cases, to check many more.

use ozaru_engine::crypto::{Curve, Hash, RsaKey, sha1};

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn hash(name: &str) -> Hash {
    match name {
        "sha1" => Hash::Sha1,
        "sha256" => Hash::Sha256,
        "sha384" => Hash::Sha384,
        _ => Hash::Sha512,
    }
}

// Whether the case of `line` checks, with one bit of `part` changed: 0 nothing,
// 1 the message, 2 the signature, 3 the key.
fn checks(line: &str, part: usize) -> bool {
    let mut fields: Vec<&str> = line.split(' ').collect();
    let kind = fields.remove(0);
    let hash = hash(fields.remove(0));
    let flip = |mut data: Vec<u8>, wanted: usize| {
        if part == wanted {
            let at = data.len() / 2;
            data[at] ^= 4;
        }
        data
    };
    if kind == "ecdsa" {
        let curve = match fields[0] {
            "p256" => Curve::P256,
            "p384" => Curve::P384,
            _ => Curve::P521,
        };
        let point = flip(bytes(fields[1]), 3);
        let digest = hash.digest(&[&flip(bytes(fields[2]), 1)]);
        let (r, s) = (bytes(fields[3]), flip(bytes(fields[4]), 2));
        return curve.verify(&point, &digest, &r, &s);
    }
    let modulus = flip(bytes(fields[0]), 3);
    let key = RsaKey {
        modulus: &modulus,
        exponent: &bytes(fields[1]),
    };
    let digest = hash.digest(&[&flip(bytes(fields[2]), 1)]);
    let signature = flip(bytes(fields[3]), 2);
    match kind {
        "rsa" => key.verify_pkcs1(hash, &digest, &signature),
        _ => key.verify_pss(hash, hash, fields[4].parse().unwrap(), &digest, &signature),
    }
}

#[test]
fn signatures_made_by_openssl_check_and_changed_ones_dont() {
    let path = std::env::var("OZARU_VECTORS").unwrap_or_else(|_| {
        format!(
            "{}/tests/files/signatures/vectors.txt",
            env!("CARGO_MANIFEST_DIR")
        )
    });
    let text = std::fs::read_to_string(path).unwrap();
    for (number, line) in text.lines().enumerate() {
        assert!(checks(line, 0), "line {}", number + 1);
        for part in 1..=3 {
            assert!(!checks(line, part), "line {}, part {part}", number + 1);
        }
    }
}

#[test]
fn sha1_gives_the_digests_of_the_standard() {
    assert_eq!(
        sha1(&[b"abc"]).to_vec(),
        bytes("a9993e364706816aba3e25717850c26c9cd0d89d")
    );
    assert_eq!(
        sha1(&[
            b"abcdbcdecdefdefgefghfghighijhijk",
            b"ijkljklmklmnlmnomnopnopq"
        ])
        .to_vec(),
        bytes("84983e441c3bd26ebaae4aa1f95129e5e54670f1")
    );
    let million = vec![b'a'; 1_000_000];
    assert_eq!(
        sha1(&[&million]).to_vec(),
        bytes("34aa973cd4c4daa4f61eeb2bdbad27316534016f")
    );
}

#[test]
fn keys_and_numbers_out_of_range_are_refused() {
    let key = RsaKey {
        modulus: &[0xFF; 64],
        exponent: &[1, 0, 1],
    };
    // 512 bits can be broken.
    assert!(!key.verify_pkcs1(Hash::Sha256, &[0; 32], &[1; 64]));
    // An exponent of 1 would make any block its own signature.
    let key = RsaKey {
        modulus: &[0xFF; 256],
        exponent: &[1],
    };
    assert!(!key.verify_pkcs1(Hash::Sha256, &[0; 32], &[1; 256]));
    for curve in [Curve::P256, Curve::P384, Curve::P521] {
        for point in [&[][..], &[4], &[4; 65], &[4; 97], &[4; 133]] {
            assert!(!curve.verify(point, &[1; 32], &[1], &[1]));
        }
    }
}
