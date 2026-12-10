//! X.509 certificates (RFC 5280): who they name, who issued them and when they
//! are valid. Nothing is verified here.

use super::asn1::{self, Value, context};
use crate::document::Date;

// The most attributes read of a name.
const MAX_ATTRIBUTES: usize = 100;

/// The name of a person or organization in a certificate: its attributes in the
/// order written, each as a short name, such as `CN` or `O`, or the object
/// identifier of one without it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Name {
    pub attributes: Vec<(String, String)>,
}

impl Name {
    /// The value of the last attribute called `key`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.attributes
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    /// What the name is best called by: its common name, or else its
    /// organization or email address.
    pub fn common_name(&self) -> Option<&str> {
        ["CN", "O", "emailAddress"]
            .iter()
            .find_map(|key| self.get(key))
    }

    fn read(value: Value<'_>) -> Self {
        let attributes = value
            .children()
            .flat_map(|set| set.children())
            .take(MAX_ATTRIBUTES)
            .filter_map(|pair| {
                let mut parts = pair.children();
                let kind = parts.next()?.oid()?;
                let text = parts.next()?.text()?;
                let kind = match kind.as_str() {
                    "2.5.4.3" => "CN",
                    "2.5.4.4" => "SN",
                    "2.5.4.5" => "serialNumber",
                    "2.5.4.6" => "C",
                    "2.5.4.7" => "L",
                    "2.5.4.8" => "ST",
                    "2.5.4.9" => "street",
                    "2.5.4.10" => "O",
                    "2.5.4.11" => "OU",
                    "2.5.4.12" => "title",
                    "2.5.4.42" => "GN",
                    "2.5.4.97" => "organizationIdentifier",
                    "1.2.840.113549.1.9.1" => "emailAddress",
                    "0.9.2342.19200300.100.1.1" => "UID",
                    "0.9.2342.19200300.100.1.25" => "DC",
                    _ => return Some((kind, text)),
                };
                Some((kind.to_string(), text))
            })
            .collect();
        Self { attributes }
    }
}

/// A certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    pub subject: Name,
    pub issuer: Name,
    /// The serial number the issuer gave it, as bytes, most significant first.
    pub serial: Vec<u8>,
    pub not_before: Option<Date>,
    pub not_after: Option<Date>,
    /// The kind of its public key, such as `RSA 2048` or `ECDSA P-256`.
    pub key: String,
    /// The certificate as it is encoded.
    pub der: Vec<u8>,
    // What a signature may name it by, besides the issuer and the serial.
    pub(super) issuer_der: Vec<u8>,
    // The serial number as it is written, sign and all.
    pub(super) serial_der: Vec<u8>,
    pub(super) key_identifier: Option<Vec<u8>>,
    // What checking it takes.
    pub(super) subject_der: Vec<u8>,
    // The part the issuer signed, how, and the signature.
    pub(super) signed: Vec<u8>,
    pub(super) signature_algorithm: Vec<u8>,
    pub(super) signature: Vec<u8>,
    pub(super) public_key: Vec<u8>,
    pub(super) extensions: Extensions,
}

// What the extensions say about the use of a certificate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Extensions {
    // Whether it may issue certificates, and how many may hang below it.
    pub authority: bool,
    pub path_length: Option<usize>,
    // The bits of keyUsage, bit 0 first, if it has the extension.
    pub key_usage: Option<u16>,
    // The purposes of extendedKeyUsage, if it has the extension.
    pub purposes: Option<Vec<String>>,
    // Where to ask whether it was revoked: the URLs of OCSP responders, from
    // the authority information access, and of CRLs.
    pub ocsp: Vec<String>,
    pub crl: Vec<String>,
    // Whether it has a critical extension this engine doesn't understand, which
    // means it can't be trusted (RFC 5280, section 4.2).
    pub unknown_critical: bool,
}

impl Certificate {
    /// The URLs of the OCSP responders that answer whether it was revoked.
    pub fn ocsp_urls(&self) -> &[String] {
        &self.extensions.ocsp
    }

    /// The URLs of the lists of revoked certificates (CRLs) it may be on.
    pub fn crl_urls(&self) -> &[String] {
        &self.extensions.crl
    }

    /// Whether the certificate is its own issuer, as the root of an authority.
    pub fn is_self_issued(&self) -> bool {
        self.issuer_der == self.subject_der
    }

    /// Reads a certificate in DER, `None` if it isn't one.
    pub fn read(der: &[u8]) -> Option<Self> {
        let (certificate, _) = asn1::read(der)?;
        Self::from_value(certificate)
    }

    pub(super) fn from_value(certificate: Value<'_>) -> Option<Self> {
        if certificate.tag != asn1::SEQUENCE {
            return None;
        }
        let mut outer = certificate.children();
        let body = outer.next()?;
        let signature_algorithm = outer.next()?.raw.to_vec();
        // A bit string: first the number of unused bits, none here.
        let signature = outer.next()?.content.get(1..)?.to_vec();
        let mut parts = body.children().peekable();
        // The version, left out by version 1.
        parts.next_if(|part| part.tag == context(0));
        let serial_value = parts.next().filter(|part| part.tag == asn1::INTEGER)?;
        let serial = serial_value;
        let _signature_algorithm = parts.next()?;
        let issuer = parts.next()?;
        let mut validity = parts.next()?.children();
        let not_before = validity.next().and_then(|time| time.time());
        let not_after = validity.next().and_then(|time| time.time());
        let subject = parts.next()?;
        let public_key = parts.next()?;
        let key = key_kind(public_key);
        let (extensions, key_identifier) = parts
            .find(|part| part.tag == context(3))
            .map(read_extensions)
            .unwrap_or_default();
        // The leading zero that keeps a positive integer positive isn't part
        // of the number.
        let serial = match serial.content {
            [0, rest @ ..] if !rest.is_empty() => rest,
            all => all,
        };
        Some(Self {
            subject: Name::read(subject),
            issuer: Name::read(issuer),
            serial: serial.to_vec(),
            not_before,
            not_after,
            key,
            der: certificate.raw.to_vec(),
            issuer_der: issuer.raw.to_vec(),
            serial_der: serial_value.raw.to_vec(),
            key_identifier,
            subject_der: subject.raw.to_vec(),
            signed: body.raw.to_vec(),
            signature_algorithm,
            signature,
            public_key: public_key.raw.to_vec(),
            extensions,
        })
    }
}

// What a SubjectPublicKeyInfo holds.
fn key_kind(info: Value<'_>) -> String {
    let mut parts = info.children();
    let mut algorithm = parts.next().map(|a| a.children()).into_iter().flatten();
    let kind = algorithm.next().and_then(|oid| oid.oid());
    let parameter = algorithm.next().and_then(|oid| oid.oid());
    match kind.as_deref() {
        Some("1.2.840.113549.1.1.1" | "1.2.840.113549.1.1.10") => {
            match parts.next().and_then(modulus_bits) {
                Some(bits) => format!("RSA {bits}"),
                None => "RSA".to_string(),
            }
        }
        Some("1.2.840.10045.2.1") => match parameter.as_deref() {
            Some("1.2.840.10045.3.1.7") => "ECDSA P-256".to_string(),
            Some("1.3.132.0.34") => "ECDSA P-384".to_string(),
            Some("1.3.132.0.35") => "ECDSA P-521".to_string(),
            _ => "ECDSA".to_string(),
        },
        Some("1.3.101.112") => "Ed25519".to_string(),
        Some("1.3.101.113") => "Ed448".to_string(),
        Some("1.2.840.10040.4.1") => "DSA".to_string(),
        Some(other) => other.to_string(),
        None => "unknown".to_string(),
    }
}

// The bits of the modulus of an RSA key, in the bit string of its info.
fn modulus_bits(bits: Value<'_>) -> Option<usize> {
    let (key, _) = asn1::read(bits.content.get(1..)?)?;
    let modulus = key.children().next()?.content;
    let start = modulus.iter().position(|&byte| byte != 0)?;
    let leading = modulus[start].leading_zeros() as usize;
    Some((modulus.len() - start) * 8 - leading)
}

// A URI of a GeneralName, `[6] IA5String`.
fn uri(name: Value<'_>) -> Option<String> {
    (name.tag == 0x86)
        .then(|| String::from_utf8(name.content.to_vec()).ok())
        .flatten()
}

// What the extensions say, and the subject key identifier.
fn read_extensions(extensions: Value<'_>) -> (Extensions, Option<Vec<u8>>) {
    let mut found = Extensions::default();
    let mut identifier = None;
    let Some(list) = extensions.children().next() else {
        return (found, identifier);
    };
    for (index, extension) in list.children().enumerate() {
        if index >= MAX_ATTRIBUTES {
            // Too many to read them all, so some critical one may be missed.
            found.unknown_critical = true;
            break;
        }
        let mut parts = extension.children();
        let Some(kind) = parts.next().and_then(|oid| oid.oid()) else {
            continue;
        };
        let mut next = parts.next();
        let critical = next.is_some_and(|v| v.tag == asn1::BOOLEAN && v.content != [0]);
        if next.is_some_and(|v| v.tag == asn1::BOOLEAN) {
            next = parts.next();
        }
        let value = next.map(|v| v.octets()).unwrap_or_default();
        let value = asn1::read(&value).map(|(value, _)| value);
        match kind.as_str() {
            "2.5.29.14" => identifier = value.map(|v| v.content.to_vec()),
            "2.5.29.15" => {
                found.key_usage = value.map(|bits| {
                    let byte = |i: usize| bits.content.get(i + 1).copied().unwrap_or(0);
                    u16::from(byte(0).reverse_bits()) | u16::from(byte(1).reverse_bits()) << 8
                });
            }
            "2.5.29.19" => {
                for part in value.iter().flat_map(|v| v.children()) {
                    if part.tag == asn1::BOOLEAN {
                        found.authority = part.content != [0];
                    } else if part.tag == asn1::INTEGER {
                        found.path_length = match part.content {
                            [length] => Some(usize::from(*length)),
                            _ => None,
                        };
                    }
                }
            }
            "2.5.29.37" => {
                found.purposes = value.map(|v| {
                    v.children()
                        .take(MAX_ATTRIBUTES)
                        .filter_map(|oid| oid.oid())
                        .collect()
                });
            }
            "1.3.6.1.5.5.7.1.1" => {
                for access in value.iter().flat_map(|v| v.children()).take(MAX_ATTRIBUTES) {
                    let mut parts = access.children();
                    if parts.next().and_then(|oid| oid.oid()).as_deref()
                        == Some("1.3.6.1.5.5.7.48.1")
                        && let Some(url) = parts.next().and_then(uri)
                    {
                        found.ocsp.push(url);
                    }
                }
                found.unknown_critical |= critical;
            }
            "2.5.29.31" => {
                for point in value.iter().flat_map(|v| v.children()).take(MAX_ATTRIBUTES) {
                    let names = point
                        .children()
                        .find(|p| p.tag == context(0))
                        .and_then(|p| p.children().find(|n| n.tag == context(0)));
                    for name in names.iter().flat_map(|n| n.children()).take(MAX_ATTRIBUTES) {
                        if let Some(url) = uri(name) {
                            found.crl.push(url);
                        }
                    }
                }
                found.unknown_critical |= critical;
            }
            // The alternative name, the authority's key and the policies don't
            // limit what is checked here.
            "2.5.29.17" | "2.5.29.35" | "2.5.29.32" => {}
            _ => found.unknown_critical |= critical,
        }
    }
    (found, identifier)
}
