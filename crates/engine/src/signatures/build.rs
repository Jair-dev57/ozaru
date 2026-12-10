//! Writing the CMS SignedData of a PDF signature (RFC 5652), detached: the
//! signed bytes of the file are not in it, only their digest, in the signed
//! attributes.
//!
//! With `pades`, it is a CAdES signature as PAdES asks (ETSI EN 319 142-1): the
//! signed attributes name the signer's certificate by its digest, and the time
//! of signing is left to the PDF's `/M`.

use super::Certificate;
use super::keys::PrivateKey;
use crate::crypto::{Curve, Hash, RsaPrivateKey};
use crate::document::Date;

/// What a signature says and is made of.
pub struct SignedDataRequest<'a> {
    /// The signer's certificate first, then the others to send, in DER.
    pub certificates: &'a [Vec<u8>],
    pub hash: Hash,
    /// The digest of the signed bytes, made with `hash`.
    pub digest: &'a [u8],
    /// When it is signed, in UTC: written as the signing time, unless `pades`.
    pub time: Option<Date>,
    pub pades: bool,
}

// One value in DER.
pub(crate) fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let length = content.len();
    if length < 0x80 {
        out.push(length as u8);
    } else {
        let digits: Vec<u8> = length
            .to_be_bytes()
            .into_iter()
            .skip_while(|&b| b == 0)
            .collect();
        out.push(0x80 | digits.len() as u8);
        out.extend(digits);
    }
    out.extend_from_slice(content);
    out
}

pub(crate) fn sequence(parts: &[&[u8]]) -> Vec<u8> {
    tlv(0x30, &parts.concat())
}

// A SET OF, its members sorted as DER wants.
pub(crate) fn set(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut parts = parts.to_vec();
    parts.sort();
    tlv(0x31, &parts.concat())
}

// An object identifier from its numbers.
pub(crate) fn oid(dotted: &str) -> Vec<u8> {
    let numbers: Vec<u64> = dotted.split('.').filter_map(|n| n.parse().ok()).collect();
    let mut content = Vec::new();
    let mut push = |mut value: u64| {
        let mut bytes = vec![(value & 0x7F) as u8];
        value >>= 7;
        while value > 0 {
            bytes.push(0x80 | (value & 0x7F) as u8);
            value >>= 7;
        }
        bytes.reverse();
        content.extend(bytes);
    };
    if numbers.len() >= 2 {
        push(numbers[0] * 40 + numbers[1]);
    }
    numbers.iter().skip(2).for_each(|&n| push(n));
    tlv(0x06, &content)
}

// A positive integer from its bytes, most significant first.
pub(crate) fn integer(bytes: &[u8]) -> Vec<u8> {
    let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
    let mut content = bytes[start..].to_vec();
    if content.first().is_none_or(|&b| b & 0x80 != 0) {
        content.insert(0, 0);
    }
    tlv(0x02, &content)
}

fn hash_oid(hash: Hash) -> &'static str {
    match hash {
        Hash::Sha1 => "1.3.14.3.2.26",
        Hash::Sha256 => "2.16.840.1.101.3.4.2.1",
        Hash::Sha384 => "2.16.840.1.101.3.4.2.2",
        Hash::Sha512 => "2.16.840.1.101.3.4.2.3",
    }
}

fn digest_algorithm(hash: Hash) -> Vec<u8> {
    sequence(&[&oid(hash_oid(hash))])
}

// UTCTime up to 2049, GeneralizedTime after, as RFC 5280 says.
fn time(date: &Date) -> Vec<u8> {
    let rest = format!(
        "{:02}{:02}{:02}{:02}{:02}Z",
        date.month, date.day, date.hour, date.minute, date.second
    );
    if (1950..2050).contains(&date.year) {
        tlv(0x17, format!("{:02}{rest}", date.year % 100).as_bytes())
    } else {
        tlv(0x18, format!("{:04}{rest}", date.year).as_bytes())
    }
}

fn attribute(kind: &str, value: &[u8]) -> Vec<u8> {
    sequence(&[&oid(kind), &set(&[value.to_vec()])])
}

/// The signed attributes, as the SET that is signed. `None` without a
/// certificate that can be read.
pub fn signed_attributes(request: &SignedDataRequest<'_>) -> Option<Vec<u8>> {
    let signer = request.certificates.first()?;
    Certificate::read(signer)?;
    let mut attributes = vec![
        // contentType: data, and messageDigest.
        attribute("1.2.840.113549.1.9.3", &oid("1.2.840.113549.1.7.1")),
        attribute("1.2.840.113549.1.9.4", &tlv(0x04, request.digest)),
    ];
    if request.pades {
        // signing-certificate-v2 (RFC 5035), with SHA-256, which it needn't name.
        let certificate = Certificate::read(signer)?;
        let hash = Hash::Sha256.digest(&[signer]);
        let issuer_serial = sequence(&[
            &sequence(&[&tlv(0xA4, &certificate.issuer_der)]),
            &certificate.serial_der,
        ]);
        let id = sequence(&[&tlv(0x04, &hash), &issuer_serial]);
        let value = sequence(&[&sequence(&[&id])]);
        attributes.push(attribute("1.2.840.113549.1.9.16.2.47", &value));
    } else if let Some(date) = &request.time {
        attributes.push(attribute("1.2.840.113549.1.9.5", &time(date)));
    }
    Some(set(&attributes))
}

/// The AlgorithmIdentifier of a signature made with `hash` by the key of the
/// certificate in DER: RSA with PKCS #1 v1.5, or ECDSA.
pub fn signature_algorithm(certificate: &[u8], hash: Hash) -> Option<Vec<u8>> {
    let certificate = Certificate::read(certificate)?;
    if certificate.key.starts_with("RSA") {
        Some(sequence(&[&oid("1.2.840.113549.1.1.1"), &[0x05, 0x00]]))
    } else if certificate.key.starts_with("ECDSA") {
        let kind = match hash {
            Hash::Sha1 => "1.2.840.10045.4.1",
            Hash::Sha256 => "1.2.840.10045.4.3.2",
            Hash::Sha384 => "1.2.840.10045.4.3.3",
            Hash::Sha512 => "1.2.840.10045.4.3.4",
        };
        Some(sequence(&[&oid(kind)]))
    } else {
        None
    }
}

/// The ContentInfo of the SignedData, with `attributes` from
/// [`signed_attributes`] and the signature of them.
pub fn signed_data(
    request: &SignedDataRequest<'_>,
    attributes: &[u8],
    signature: &[u8],
) -> Option<Vec<u8>> {
    signed_data_stamped(request, attributes, signature, None)
}

/// [`signed_data`] with the time stamp token of the signature, from
/// [`super::read_timestamp_response`], as an unsigned attribute.
pub fn signed_data_stamped(
    request: &SignedDataRequest<'_>,
    attributes: &[u8],
    signature: &[u8],
    token: Option<&[u8]>,
) -> Option<Vec<u8>> {
    let signer = request.certificates.first()?;
    let certificate = Certificate::read(signer)?;
    let issuer_serial = sequence(&[&certificate.issuer_der, &certificate.serial_der]);
    // The attributes are signed as a SET and written as [0].
    let (_, content) = attributes.split_first()?;
    let signer_info = sequence(&[
        &integer(&[1]),
        &issuer_serial,
        &digest_algorithm(request.hash),
        &[&[0xA0][..], content].concat(),
        &signature_algorithm(signer, request.hash)?,
        &tlv(0x04, signature),
        &token
            .map(|token| tlv(0xA1, &attribute("1.2.840.113549.1.9.16.2.14", token)))
            .unwrap_or_default(),
    ]);
    let body = sequence(&[
        &integer(&[1]),
        &set(&[digest_algorithm(request.hash)]),
        &sequence(&[&oid("1.2.840.113549.1.7.1")]),
        &tlv(0xA0, &request.certificates.concat()),
        &set(&[signer_info]),
    ]);
    Some(sequence(&[&oid("1.2.840.113549.1.7.2"), &tlv(0xA0, &body)]))
}

impl PrivateKey {
    /// The signature of `data`, hashed with `hash`, as CMS writes it: for RSA
    /// with PKCS #1 v1.5, and for ECDSA the DER of `(r, s)`. `random` hides the
    /// work from measurements: 8 bytes or more. `None` if the key is bad.
    pub fn sign(&self, hash: Hash, data: &[u8], random: &[u8]) -> Option<Vec<u8>> {
        let digest = hash.digest(&[data]);
        match self {
            Self::Rsa {
                modulus,
                public_exponent,
                private_exponent,
                prime1,
                prime2,
            } => RsaPrivateKey {
                modulus,
                public_exponent,
                private_exponent,
                prime1,
                prime2,
            }
            .sign_pkcs1(hash, &digest, random),
            Self::Ecdsa { curve, private } => {
                let (r, s) = Curve::sign(*curve, private, hash, &digest, random)?;
                Some(sequence(&[&integer(&r), &integer(&s)]))
            }
        }
    }
}
