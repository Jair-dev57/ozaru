//! Reading the private key and certificates that sign: PKCS #12 files (`.p12`,
//! `.pfx`, RFC 7292), and PEM or DER files with a key in PKCS #8 (RFC 5958),
//! PKCS #1 (RFC 8017) or SEC 1 form, encrypted or not.
//!
//! The file is the signer's own, yet nothing in it is trusted: a value that
//! doesn't fit gives an error, never a panic, and the work a password asks for
//! is bounded.

use super::asn1::{self, INTEGER, SEQUENCE, Value, context};
use super::verify::{ec_key, rsa_key};
use crate::crypto::{
    Aes, Curve, Hash, Md5, cbc_decrypt, hmac, pbkdf2, pkcs12_key, rc2_cbc_decrypt,
    triple_des_cbc_decrypt,
};

// The most rounds a password may ask for. OpenSSL makes 2048, and the most
// careful programs some hundreds of thousands.
const MAX_ITERATIONS: u32 = 10_000_000;

/// A private key.
#[derive(Clone, PartialEq, Eq)]
pub enum PrivateKey {
    Rsa {
        modulus: Vec<u8>,
        public_exponent: Vec<u8>,
        private_exponent: Vec<u8>,
        prime1: Vec<u8>,
        prime2: Vec<u8>,
    },
    Ecdsa {
        curve: Curve,
        private: Vec<u8>,
    },
}

// Never shown, not even in a debugging print.
impl std::fmt::Debug for PrivateKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rsa { modulus, .. } => {
                write!(formatter, "RSA private key ({} bytes)", modulus.len())
            }
            Self::Ecdsa { curve, .. } => write!(formatter, "ECDSA private key ({curve:?})"),
        }
    }
}

impl PrivateKey {
    /// Whether the SubjectPublicKeyInfo `info` is the public half of this key.
    pub fn matches(&self, info: &[u8]) -> bool {
        match self {
            Self::Rsa {
                modulus,
                public_exponent,
                ..
            } => rsa_key(info).is_some_and(|(n, e)| {
                strip(&n) == strip(modulus) && strip(&e) == strip(public_exponent)
            }),
            Self::Ecdsa { curve, private } => ec_key(info).is_some_and(|(other, point)| {
                other == *curve && curve.public_key(private).is_some_and(|own| own == point)
            }),
        }
    }

    /// What the key is, as `RSA 2048` or `ECDSA P-256`.
    pub fn kind(&self) -> String {
        match self {
            Self::Rsa { modulus, .. } => {
                let modulus = strip(modulus);
                let top = modulus
                    .first()
                    .map_or(0, |b| 8 - b.leading_zeros() as usize);
                format!("RSA {}", (modulus.len().saturating_sub(1)) * 8 + top)
            }
            Self::Ecdsa { curve, .. } => match curve {
                Curve::P256 => "ECDSA P-256",
                Curve::P384 => "ECDSA P-384",
                Curve::P521 => "ECDSA P-521",
            }
            .to_string(),
        }
    }
}

fn strip(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
    &bytes[start..]
}

/// What a key file holds: the key, if it has one, and its certificates in DER,
/// in the order they are written.
#[derive(Debug, Clone, Default)]
pub struct KeyFile {
    pub key: Option<PrivateKey>,
    pub certificates: Vec<Vec<u8>>,
}

/// Why a key file couldn't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyError {
    /// It is encrypted, and no password was given.
    NeedsPassword,
    /// The password doesn't open it.
    WrongPassword,
    /// It uses something this engine can't read, named.
    Unsupported(String),
    /// It isn't a key file, or it is damaged.
    Damaged,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NeedsPassword => write!(
                formatter,
                "the key is protected by a password, and none was given"
            ),
            Self::WrongPassword => write!(formatter, "the password is wrong"),
            Self::Unsupported(what) => {
                write!(formatter, "the key file uses {what}, which can't be read")
            }
            Self::Damaged => write!(
                formatter,
                "it isn't a key or certificate file that can be read"
            ),
        }
    }
}

impl std::error::Error for KeyError {}

type Result<T> = std::result::Result<T, KeyError>;

/// Reads a key file: PKCS #12, PEM (with any number of keys and certificates;
/// the first key is taken) or a key or certificate in DER.
pub fn read_key_file(data: &[u8], password: Option<&str>) -> Result<KeyFile> {
    let text = data.trim_ascii_start();
    if text.starts_with(b"-----BEGIN ") {
        return read_pem(text, password);
    }
    let (value, _) = asn1::read(data).ok_or(KeyError::Damaged)?;
    let mut parts = value.children();
    let first = parts.next().ok_or(KeyError::Damaged)?;
    // PKCS #12 starts with its version, 3, then a ContentInfo.
    if first.tag == INTEGER
        && first.content == [3]
        && parts.next().is_some_and(|p| p.tag == SEQUENCE)
    {
        return read_pkcs12(&value, password);
    }
    if super::Certificate::read(data).is_some() {
        return Ok(KeyFile {
            key: None,
            certificates: vec![value.raw.to_vec()],
        });
    }
    let key = read_any_key(&value, password)?;
    Ok(KeyFile {
        key: Some(key),
        certificates: Vec::new(),
    })
}

// A key in DER of any of the forms, encrypted or not.
fn read_any_key(value: &Value<'_>, password: Option<&str>) -> Result<PrivateKey> {
    let mut parts = value.children();
    let first = parts.next().ok_or(KeyError::Damaged)?;
    if first.tag == SEQUENCE {
        // EncryptedPrivateKeyInfo: an algorithm, then the bytes.
        let password = password.ok_or(KeyError::NeedsPassword)?;
        let plain = decrypt_key_info(value, password)?;
        let (inner, _) = asn1::read(&plain).ok_or(KeyError::WrongPassword)?;
        return read_pkcs8(&inner).map_err(|_| KeyError::WrongPassword);
    }
    read_pkcs8(value)
        .or_else(|_| read_pkcs1(value))
        .or_else(|_| read_sec1(value, None))
}

// PrivateKeyInfo.
fn read_pkcs8(value: &Value<'_>) -> Result<PrivateKey> {
    let mut parts = value.children();
    let version = parts
        .next()
        .filter(|v| v.tag == INTEGER)
        .ok_or(KeyError::Damaged)?;
    if version.content.len() != 1 || version.content[0] > 1 {
        return Err(KeyError::Damaged);
    }
    let algorithm = parts
        .next()
        .filter(|v| v.tag == SEQUENCE)
        .ok_or(KeyError::Damaged)?;
    let key = parts
        .next()
        .filter(|v| v.tag == 0x04)
        .ok_or(KeyError::Damaged)?;
    let mut algorithm = algorithm.children();
    let oid = algorithm
        .next()
        .and_then(|v| v.oid())
        .ok_or(KeyError::Damaged)?;
    let (inner, _) = asn1::read(key.content).ok_or(KeyError::Damaged)?;
    match oid.as_str() {
        "1.2.840.113549.1.1.1" => read_pkcs1(&inner),
        "1.2.840.10045.2.1" => {
            let curve = algorithm.next().and_then(|v| v.oid());
            read_sec1(&inner, curve.as_deref())
        }
        "1.2.840.113549.1.1.10" => Err(KeyError::Unsupported("an RSA-PSS key".into())),
        "1.3.101.112" | "1.3.101.113" => Err(KeyError::Unsupported("an EdDSA key".into())),
        other => Err(KeyError::Unsupported(format!("a key of kind {other}"))),
    }
}

// RSAPrivateKey: a version and eight numbers.
fn read_pkcs1(value: &Value<'_>) -> Result<PrivateKey> {
    let numbers: Vec<Vec<u8>> = value
        .children()
        .map(|v| (v.tag == INTEGER).then(|| v.content.to_vec()))
        .collect::<Option<_>>()
        .ok_or(KeyError::Damaged)?;
    if numbers.len() < 9 || numbers[0] != [0] {
        return Err(KeyError::Damaged);
    }
    Ok(PrivateKey::Rsa {
        modulus: numbers[1].clone(),
        public_exponent: numbers[2].clone(),
        private_exponent: numbers[3].clone(),
        prime1: numbers[4].clone(),
        prime2: numbers[5].clone(),
    })
}

// ECPrivateKey, whose curve is named inside it or, from PKCS #8, outside.
fn read_sec1(value: &Value<'_>, outside: Option<&str>) -> Result<PrivateKey> {
    let mut parts = value.children();
    let version = parts
        .next()
        .filter(|v| v.tag == INTEGER)
        .ok_or(KeyError::Damaged)?;
    if version.content != [1] {
        return Err(KeyError::Damaged);
    }
    let private = parts
        .next()
        .filter(|v| v.tag == 0x04)
        .ok_or(KeyError::Damaged)?;
    let inside = parts
        .find(|v| v.tag == context(0))
        .and_then(|v| v.children().next())
        .and_then(|v| v.oid());
    let curve = match inside.as_deref().or(outside) {
        Some("1.2.840.10045.3.1.7") => Curve::P256,
        Some("1.3.132.0.34") => Curve::P384,
        Some("1.3.132.0.35") => Curve::P521,
        Some(other) => return Err(KeyError::Unsupported(format!("the curve {other}"))),
        None => return Err(KeyError::Damaged),
    };
    let private = private.content.to_vec();
    curve.public_key(&private).ok_or(KeyError::Damaged)?;
    Ok(PrivateKey::Ecdsa { curve, private })
}

fn number(value: &Value<'_>) -> Option<u32> {
    if value.tag != INTEGER || value.content.len() > 5 {
        return None;
    }
    value.content.iter().try_fold(0u32, |total, &b| {
        total.checked_mul(256)?.checked_add(u32::from(b))
    })
}

fn hmac_hash(oid: &str) -> Result<Hash> {
    Ok(match oid {
        "1.2.840.113549.2.7" => Hash::Sha1,
        "1.2.840.113549.2.9" => Hash::Sha256,
        "1.2.840.113549.2.10" => Hash::Sha384,
        "1.2.840.113549.2.11" => Hash::Sha512,
        other => return Err(KeyError::Unsupported(format!("the hash of {other}"))),
    })
}

// The parameters of PBKDF2: salt, rounds, length of the key if given, hash.
fn pbkdf2_parameters(value: &Value<'_>) -> Result<(Vec<u8>, u32, Option<usize>, Hash)> {
    let mut parts = value.children();
    let salt = parts
        .next()
        .filter(|v| v.tag == 0x04)
        .ok_or(KeyError::Damaged)?;
    let iterations = parts
        .next()
        .and_then(|v| number(&v))
        .ok_or(KeyError::Damaged)?;
    if iterations == 0 || iterations > MAX_ITERATIONS {
        return Err(KeyError::Unsupported(format!(
            "{iterations} rounds of PBKDF2"
        )));
    }
    let mut length = None;
    let mut hash = Hash::Sha1;
    for part in parts {
        if part.tag == INTEGER {
            length = Some(number(&part).ok_or(KeyError::Damaged)? as usize);
        } else if part.tag == SEQUENCE {
            let oid = part
                .children()
                .next()
                .and_then(|v| v.oid())
                .ok_or(KeyError::Damaged)?;
            hash = hmac_hash(&oid)?;
        }
    }
    Ok((salt.content.to_vec(), iterations, length, hash))
}

// The password as PKCS #12 takes it: UTF-16, big-endian, ending in a zero.
fn bmp(password: &str) -> Vec<u8> {
    let mut out: Vec<u8> = password.encode_utf16().flat_map(u16::to_be_bytes).collect();
    out.extend([0, 0]);
    out
}

// Removes the padding of PKCS #7, which a wrong key almost never leaves right.
fn unpad(mut data: Vec<u8>, block: usize) -> Result<Vec<u8>> {
    let pad = usize::from(*data.last().ok_or(KeyError::WrongPassword)?);
    if pad == 0
        || pad > block
        || pad > data.len()
        || data[data.len() - pad..]
            .iter()
            .any(|&b| usize::from(b) != pad)
    {
        return Err(KeyError::WrongPassword);
    }
    data.truncate(data.len() - pad);
    Ok(data)
}

/// Decrypts what `algorithm`, an AlgorithmIdentifier of PBES2 or of PKCS #12,
/// encrypted with `password`.
fn decrypt(algorithm: &Value<'_>, password: &str, data: &[u8]) -> Result<Vec<u8>> {
    let mut parts = algorithm.children();
    let oid = parts
        .next()
        .and_then(|v| v.oid())
        .ok_or(KeyError::Damaged)?;
    let parameters = parts.next().ok_or(KeyError::Damaged)?;
    let mut data = data.to_vec();
    match oid.as_str() {
        // PBES2: PBKDF2, then a cipher in CBC mode.
        "1.2.840.113549.1.5.13" => {
            let mut parts = parameters.children();
            let mut derivation = parts.next().ok_or(KeyError::Damaged)?.children();
            if derivation.next().and_then(|v| v.oid()).as_deref() != Some("1.2.840.113549.1.5.12") {
                return Err(KeyError::Unsupported(
                    "a key derivation other than PBKDF2".into(),
                ));
            }
            let (salt, iterations, length, hash) =
                pbkdf2_parameters(&derivation.next().ok_or(KeyError::Damaged)?)?;
            let mut scheme = parts.next().ok_or(KeyError::Damaged)?.children();
            let cipher = scheme
                .next()
                .and_then(|v| v.oid())
                .ok_or(KeyError::Damaged)?;
            let iv = scheme
                .next()
                .filter(|v| v.tag == 0x04)
                .ok_or(KeyError::Damaged)?
                .content;
            let key_length = match cipher.as_str() {
                "2.16.840.1.101.3.4.1.2" => 16,
                "2.16.840.1.101.3.4.1.22" => 24,
                "2.16.840.1.101.3.4.1.42" => 32,
                "1.2.840.113549.3.7" => 24,
                other => return Err(KeyError::Unsupported(format!("the cipher {other}"))),
            };
            if length.is_some_and(|l| l != key_length) {
                return Err(KeyError::Damaged);
            }
            let key = pbkdf2(hash, password.as_bytes(), &salt, iterations, key_length);
            if cipher == "1.2.840.113549.3.7" {
                let iv: [u8; 8] = iv.try_into().map_err(|_| KeyError::Damaged)?;
                if data.len() % 8 != 0 {
                    return Err(KeyError::Damaged);
                }
                triple_des_cbc_decrypt(
                    &key.try_into().map_err(|_| KeyError::Damaged)?,
                    &iv,
                    &mut data,
                );
                unpad(data, 8)
            } else {
                let iv: [u8; 16] = iv.try_into().map_err(|_| KeyError::Damaged)?;
                if data.len() % 16 != 0 || data.is_empty() {
                    return Err(KeyError::Damaged);
                }
                let aes = Aes::new(&key).ok_or(KeyError::Damaged)?;
                cbc_decrypt(&aes, &iv, &mut data);
                unpad(data, 16)
            }
        }
        // The ciphers of PKCS #12 itself, with its own derivation from SHA-1.
        "1.2.840.113549.1.12.1.3"
        | "1.2.840.113549.1.12.1.4"
        | "1.2.840.113549.1.12.1.5"
        | "1.2.840.113549.1.12.1.6" => {
            let mut parts = parameters.children();
            let salt = parts
                .next()
                .filter(|v| v.tag == 0x04)
                .ok_or(KeyError::Damaged)?
                .content;
            let iterations = parts
                .next()
                .and_then(|v| number(&v))
                .ok_or(KeyError::Damaged)?;
            if iterations == 0 || iterations > MAX_ITERATIONS {
                return Err(KeyError::Unsupported(format!("{iterations} rounds")));
            }
            if data.len() % 8 != 0 || data.is_empty() {
                return Err(KeyError::Damaged);
            }
            let password = bmp(password);
            let iv: [u8; 8] = pkcs12_key(Hash::Sha1, 2, &password, salt, iterations, 8)
                .try_into()
                .map_err(|_| KeyError::Damaged)?;
            match oid.as_str() {
                "1.2.840.113549.1.12.1.3" | "1.2.840.113549.1.12.1.4" => {
                    let length = if oid.ends_with(".3") { 24 } else { 16 };
                    let mut key = pkcs12_key(Hash::Sha1, 1, &password, salt, iterations, length);
                    if length == 16 {
                        key.extend_from_within(..8);
                    }
                    triple_des_cbc_decrypt(
                        &key.try_into().map_err(|_| KeyError::Damaged)?,
                        &iv,
                        &mut data,
                    );
                }
                _ => {
                    let length = if oid.ends_with(".5") { 16 } else { 5 };
                    let key = pkcs12_key(Hash::Sha1, 1, &password, salt, iterations, length);
                    rc2_cbc_decrypt(&key, length * 8, &iv, &mut data);
                }
            }
            unpad(data, 8)
        }
        "1.2.840.113549.1.12.1.1" | "1.2.840.113549.1.12.1.2" => {
            Err(KeyError::Unsupported("RC4".into()))
        }
        other => Err(KeyError::Unsupported(format!("the encryption {other}"))),
    }
}

// EncryptedPrivateKeyInfo, opened.
fn decrypt_key_info(value: &Value<'_>, password: &str) -> Result<Vec<u8>> {
    let mut parts = value.children();
    let algorithm = parts.next().ok_or(KeyError::Damaged)?;
    let data = parts
        .next()
        .filter(|v| v.tag == 0x04)
        .ok_or(KeyError::Damaged)?;
    decrypt(&algorithm, password, &data.octets())
}

// The bytes of a ContentInfo of type data.
fn data_content(value: &Value<'_>) -> Result<Vec<u8>> {
    let mut parts = value.children();
    if parts.next().and_then(|v| v.oid()).as_deref() != Some("1.2.840.113549.1.7.1") {
        return Err(KeyError::Damaged);
    }
    let wrapper = parts
        .next()
        .filter(|v| v.tag == context(0))
        .ok_or(KeyError::Damaged)?;
    let octets = wrapper
        .children()
        .next()
        .filter(|v| v.tag & 0x1F == 0x04)
        .ok_or(KeyError::Damaged)?;
    Ok(octets.octets())
}

fn read_pkcs12(pfx: &Value<'_>, password: Option<&str>) -> Result<KeyFile> {
    let mut parts = pfx.children().skip(1);
    let auth_safe = parts.next().ok_or(KeyError::Damaged)?;
    let content = data_content(&auth_safe)?;
    // The password: with none given, the empty one, which some programs write
    // as two zero bytes and others as nothing.
    let given = password.unwrap_or("");
    if let Some(mac) = parts.next() {
        check_mac(&mac, given, password.is_none(), &content)?;
    }
    let (safe, _) = asn1::read(&content).ok_or(KeyError::Damaged)?;
    let mut file = KeyFile::default();
    for info in safe.children() {
        let mut fields = info.children();
        let oid = fields
            .next()
            .and_then(|v| v.oid())
            .ok_or(KeyError::Damaged)?;
        let bags = match oid.as_str() {
            "1.2.840.113549.1.7.1" => data_content(&info)?,
            "1.2.840.113549.1.7.6" => {
                let wrapper = fields
                    .next()
                    .filter(|v| v.tag == context(0))
                    .ok_or(KeyError::Damaged)?;
                let encrypted = wrapper.children().next().ok_or(KeyError::Damaged)?;
                let mut inner = encrypted.children().skip(1);
                let content_info = inner.next().ok_or(KeyError::Damaged)?;
                let mut content_parts = content_info.children().skip(1);
                let algorithm = content_parts.next().ok_or(KeyError::Damaged)?;
                let bytes = content_parts
                    .next()
                    .filter(|v| v.tag & 0x1F == 0)
                    .ok_or(KeyError::Damaged)?;
                let bytes = if bytes.tag & 0x20 != 0 {
                    bytes.octets()
                } else {
                    bytes.content.to_vec()
                };
                decrypt(&algorithm, given, &bytes).map_err(|error| match (error, password) {
                    (KeyError::WrongPassword, None) => KeyError::NeedsPassword,
                    (error, _) => error,
                })?
            }
            other => {
                return Err(KeyError::Unsupported(format!(
                    "PKCS #12 content of kind {other}"
                )));
            }
        };
        read_bags(&bags, password, &mut file)?;
    }
    // The key's own certificate first.
    if let Some(key) = &file.key
        && let Some(at) = file.certificates.iter().position(|der| {
            super::Certificate::read(der).is_some_and(|c| key.matches(&c.public_key))
        })
    {
        let own = file.certificates.remove(at);
        file.certificates.insert(0, own);
    }
    Ok(file)
}

fn read_bags(data: &[u8], password: Option<&str>, file: &mut KeyFile) -> Result<()> {
    let (bags, _) = asn1::read(data).ok_or(KeyError::Damaged)?;
    for bag in bags.children() {
        let mut parts = bag.children();
        let oid = parts
            .next()
            .and_then(|v| v.oid())
            .ok_or(KeyError::Damaged)?;
        let value = parts
            .next()
            .filter(|v| v.tag == context(0))
            .and_then(|v| v.children().next())
            .ok_or(KeyError::Damaged)?;
        match oid.as_str() {
            "1.2.840.113549.1.12.10.1.1" if file.key.is_none() => {
                file.key = Some(read_pkcs8(&value)?)
            }
            "1.2.840.113549.1.12.10.1.2" if file.key.is_none() => {
                let plain =
                    decrypt_key_info(&value, password.unwrap_or("")).map_err(|error| {
                        match (error, password) {
                            (KeyError::WrongPassword, None) => KeyError::NeedsPassword,
                            (error, _) => error,
                        }
                    })?;
                let (inner, _) = asn1::read(&plain).ok_or(KeyError::WrongPassword)?;
                file.key = Some(read_pkcs8(&inner)?);
            }
            "1.2.840.113549.1.12.10.1.3" => {
                let mut parts = value.children();
                if parts.next().and_then(|v| v.oid()).as_deref() == Some("1.2.840.113549.1.9.22.1")
                    && let Some(der) = parts
                        .next()
                        .filter(|v| v.tag == context(0))
                        .and_then(|v| v.children().next())
                {
                    file.certificates.push(der.octets());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

// The MAC over the contents of a PKCS #12 file, which tells a wrong password
// before anything is decrypted.
fn check_mac(mac: &Value<'_>, password: &str, none_given: bool, content: &[u8]) -> Result<()> {
    let mut parts = mac.children();
    let digest_info = parts.next().ok_or(KeyError::Damaged)?;
    let mut info = digest_info.children();
    let algorithm = info.next().ok_or(KeyError::Damaged)?;
    let expected = info
        .next()
        .filter(|v| v.tag == 0x04)
        .ok_or(KeyError::Damaged)?
        .content;
    let salt = parts
        .next()
        .filter(|v| v.tag == 0x04)
        .ok_or(KeyError::Damaged)?
        .content;
    let iterations = match parts.next() {
        Some(v) => number(&v).ok_or(KeyError::Damaged)?,
        None => 1,
    };
    if iterations == 0 || iterations > MAX_ITERATIONS {
        return Err(KeyError::Unsupported(format!("{iterations} rounds")));
    }
    let mut algorithm_parts = algorithm.children();
    let oid = algorithm_parts
        .next()
        .and_then(|v| v.oid())
        .ok_or(KeyError::Damaged)?;
    let candidates: Vec<Vec<u8>> = if oid == "1.2.840.113549.1.5.14" {
        // PBMAC1 (RFC 9579): PBKDF2 makes the key of an HMAC.
        let parameters = algorithm_parts.next().ok_or(KeyError::Damaged)?;
        let mut parameters = parameters.children();
        let mut derivation = parameters.next().ok_or(KeyError::Damaged)?.children();
        if derivation.next().and_then(|v| v.oid()).as_deref() != Some("1.2.840.113549.1.5.12") {
            return Err(KeyError::Unsupported(
                "a MAC key derivation other than PBKDF2".into(),
            ));
        }
        let (salt, rounds, length, prf) =
            pbkdf2_parameters(&derivation.next().ok_or(KeyError::Damaged)?)?;
        let scheme = parameters
            .next()
            .and_then(|v| v.children().next())
            .and_then(|v| v.oid())
            .ok_or(KeyError::Damaged)?;
        let hash = hmac_hash(&scheme)?;
        let length = length.ok_or(KeyError::Damaged)?;
        if length > 64 {
            return Err(KeyError::Damaged);
        }
        let key = pbkdf2(prf, password.as_bytes(), &salt, rounds, length);
        vec![hmac(hash, &key, &[content])]
    } else {
        let hash = Hash::from_oid(&oid)
            .ok_or_else(|| KeyError::Unsupported(format!("the MAC hash {oid}")))?;
        let length = hash.digest(&[]).len();
        let mut passwords = vec![bmp(password)];
        if password.is_empty() {
            passwords.push(Vec::new());
        }
        passwords
            .iter()
            .map(|p| {
                hmac(
                    hash,
                    &pkcs12_key(hash, 3, p, salt, iterations, length),
                    &[content],
                )
            })
            .collect()
    };
    if candidates.iter().any(|mac| mac == expected) {
        Ok(())
    } else if none_given {
        Err(KeyError::NeedsPassword)
    } else {
        Err(KeyError::WrongPassword)
    }
}

// PEM: blocks of base 64 between BEGIN and END lines.
fn read_pem(text: &[u8], password: Option<&str>) -> Result<KeyFile> {
    let text = std::str::from_utf8(text).map_err(|_| KeyError::Damaged)?;
    let mut file = KeyFile::default();
    let mut lines = text.lines();
    let mut found = false;
    while let Some(line) = lines.next() {
        let Some(label) = line
            .trim()
            .strip_prefix("-----BEGIN ")
            .and_then(|l| l.strip_suffix("-----"))
        else {
            continue;
        };
        let mut headers = Vec::new();
        let mut body = String::new();
        let end = format!("-----END {label}-----");
        loop {
            let line = lines.next().ok_or(KeyError::Damaged)?.trim();
            if line == end {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                headers.push((name.trim().to_string(), value.trim().to_string()));
            } else {
                body.push_str(line);
            }
        }
        let der = base64(&body).ok_or(KeyError::Damaged)?;
        found = true;
        match label {
            "CERTIFICATE" | "X509 CERTIFICATE" | "TRUSTED CERTIFICATE" => {
                file.certificates.push(der)
            }
            _ if file.key.is_some() => {}
            "PRIVATE KEY" | "ENCRYPTED PRIVATE KEY" => {
                let (value, _) = asn1::read(&der).ok_or(KeyError::Damaged)?;
                file.key = Some(read_any_key(&value, password)?);
            }
            "RSA PRIVATE KEY" | "EC PRIVATE KEY" => {
                let der = match headers.iter().find(|(name, _)| name == "DEK-Info") {
                    Some((_, info)) => {
                        open_traditional(&der, info, password.ok_or(KeyError::NeedsPassword)?)?
                    }
                    None => der,
                };
                let (value, _) = asn1::read(&der).ok_or(KeyError::WrongPassword)?;
                file.key = Some(
                    if label.starts_with("RSA") {
                        read_pkcs1(&value)
                    } else {
                        read_sec1(&value, None)
                    }
                    .map_err(|error| {
                        if headers.is_empty() {
                            error
                        } else {
                            KeyError::WrongPassword
                        }
                    })?,
                );
            }
            _ => {}
        }
    }
    if !found {
        return Err(KeyError::Damaged);
    }
    Ok(file)
}

// The encryption of OpenSSL's traditional PEM: a key from MD5 of the password
// and the first eight bytes of the IV (EVP_BytesToKey with one round).
fn open_traditional(data: &[u8], info: &str, password: &str) -> Result<Vec<u8>> {
    let (cipher, iv) = info.split_once(',').ok_or(KeyError::Damaged)?;
    let iv: Vec<u8> = (0..iv.len() / 2)
        .map(|i| u8::from_str_radix(iv.get(2 * i..2 * i + 2).unwrap_or("zz"), 16))
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| KeyError::Damaged)?;
    let length = match cipher {
        "AES-128-CBC" => 16,
        "AES-192-CBC" => 24,
        "AES-256-CBC" => 32,
        "DES-EDE3-CBC" => 24,
        other => return Err(KeyError::Unsupported(format!("the cipher {other}"))),
    };
    let salt = iv.get(..8).ok_or(KeyError::Damaged)?;
    let mut key = Vec::new();
    let mut previous: Vec<u8> = Vec::new();
    while key.len() < length {
        let mut md5 = Md5::new();
        md5.update(&previous);
        md5.update(password.as_bytes());
        md5.update(salt);
        previous = md5.finalize().to_vec();
        key.extend_from_slice(&previous);
    }
    key.truncate(length);
    let mut data = data.to_vec();
    if cipher == "DES-EDE3-CBC" {
        let iv: [u8; 8] = iv.try_into().map_err(|_| KeyError::Damaged)?;
        if data.len() % 8 != 0 {
            return Err(KeyError::Damaged);
        }
        triple_des_cbc_decrypt(
            &key.try_into().map_err(|_| KeyError::Damaged)?,
            &iv,
            &mut data,
        );
        unpad(data, 8)
    } else {
        let iv: [u8; 16] = iv.try_into().map_err(|_| KeyError::Damaged)?;
        if data.len() % 16 != 0 || data.is_empty() {
            return Err(KeyError::Damaged);
        }
        let aes = Aes::new(&key).ok_or(KeyError::Damaged)?;
        cbc_decrypt(&aes, &iv, &mut data);
        unpad(data, 16)
    }
}

/// Decodes base 64, skipping white space. `None` if anything else is wrong.
pub(crate) fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0;
    let mut ended = false;
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => {
                ended = true;
                continue;
            }
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        if ended {
            return None;
        }
        buffer = buffer << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}
