//! The engine's HMAC, PBKDF2, Triple DES and RC2 against the answers of Python
//! and OpenSSL, kept in tests/files/signatures/primitives.txt, and its RSA and
//! ECDSA signatures against those of Python's `cryptography`: both are the same
//! for the same key, as PKCS #1 v1.5 and RFC 6979 leave nothing to chance.

use ozaru_engine::crypto::{
    Curve, Hash, RsaPrivateKey, hmac, pbkdf2, rc2_cbc_decrypt, triple_des_cbc_decrypt,
};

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

#[test]
fn primitives_match_the_reference_programs() {
    let text = include_str!("files/signatures/primitives.txt");
    let mut checked = 0;
    for line in text.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        match f[0] {
            "hmac" => {
                let got = hmac(hash(f[1]), &bytes(f[2]), &[&bytes(f[3])]);
                assert_eq!(got, bytes(f[4]), "{line}");
            }
            "pbkdf2" => {
                let n: u32 = f[4].parse().unwrap();
                let len: usize = f[5].parse().unwrap();
                let got = pbkdf2(hash(f[1]), &bytes(f[2]), &bytes(f[3]), n, len);
                assert_eq!(got, bytes(f[6]), "{line}");
            }
            "3des" => {
                let key: [u8; 24] = bytes(f[1]).try_into().unwrap();
                let iv: [u8; 8] = bytes(f[2]).try_into().unwrap();
                let mut data = bytes(f[3]);
                triple_des_cbc_decrypt(&key, &iv, &mut data);
                assert_eq!(data, bytes(f[4]), "{line}");
            }
            "rc2" => {
                let iv: [u8; 8] = bytes(f[3]).try_into().unwrap();
                let mut data = bytes(f[4]);
                rc2_cbc_decrypt(&bytes(f[1]), f[2].parse().unwrap(), &iv, &mut data);
                assert_eq!(data, bytes(f[5]), "{line}");
            }
            "rsa-sign" => {
                let (n, e, d, p, q) = (
                    bytes(f[2]),
                    bytes(f[3]),
                    bytes(f[4]),
                    bytes(f[5]),
                    bytes(f[6]),
                );
                let key = RsaPrivateKey {
                    modulus: &n,
                    public_exponent: &e,
                    private_exponent: &d,
                    prime1: &p,
                    prime2: &q,
                };
                for random in [[0u8; 8], [0xA5; 8]] {
                    let got = key.sign_pkcs1(hash(f[1]), &bytes(f[7]), &random);
                    assert_eq!(got, Some(bytes(f[8])), "{line}");
                }
            }
            "ecdsa-sign" => {
                let curve = match f[1] {
                    "p256" => Curve::P256,
                    "p384" => Curve::P384,
                    _ => Curve::P521,
                };
                let private = bytes(f[3]);
                assert_eq!(curve.public_key(&private), Some(bytes(f[4])), "{line}");
                for random in [&[][..], &[7u8; 8]] {
                    let got = curve.sign(&private, hash(f[2]), &bytes(f[5]), random);
                    assert_eq!(got, Some((bytes(f[6]), bytes(f[7]))), "{line}");
                }
            }
            _ => continue,
        }
        checked += 1;
    }
    assert!(checked >= 29);
}

// The example of RFC 6979, A.2.5: P-256 and SHA-256 on the text "sample".
#[test]
fn ecdsa_nonce_follows_rfc_6979() {
    let private = bytes("C9AFA9D845BA75166B5C215767B1D6934E50C3DB36E89B127B8A622B120F6721");
    let digest = Hash::Sha256.digest(&[b"sample"]);
    let (r, s) = Curve::P256
        .sign(&private, Hash::Sha256, &digest, &[])
        .unwrap();
    assert_eq!(
        r,
        bytes("EFD48B2AACB6A8FD1140DD9CD45E81D69D2C877B56AAF991C34D0EA84EAF3716")
    );
    assert_eq!(
        s,
        bytes("F7CB1C942D657C41D436C7A1B6E29F65F3E900DBB9AFF4064DC4AB2F843ACDA8")
    );
}

#[test]
fn bad_private_keys_sign_nothing() {
    let zero = [0u8; 32];
    assert!(
        Curve::P256
            .sign(&zero, Hash::Sha256, &[1; 32], &[])
            .is_none()
    );
    assert!(Curve::P256.public_key(&[0xFF; 32]).is_none());
    // An RSA key whose primes don't make its modulus signs nothing wrong.
    let n = [0xC3u8; 128];
    let key = RsaPrivateKey {
        modulus: &n,
        public_exponent: &[1, 0, 1],
        private_exponent: &[5; 128],
        prime1: &[7; 64],
        prime2: &[9; 64],
    };
    assert!(key.sign_pkcs1(Hash::Sha256, &[0; 32], &[1; 8]).is_none());
}
