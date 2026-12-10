//! The signed data of a signature (CMS, RFC 5652): its certificates, who
//! signed and when, and the time stamp (RFC 3161). Nothing is verified here.

use super::asn1::{self, Value, context};
use super::x509::Certificate;
use crate::document::Date;

const SIGNED_DATA: &str = "1.2.840.113549.1.7.2";
pub(super) const DATA: &str = "1.2.840.113549.1.7.1";
pub(super) const TIME_STAMP_INFO: &str = "1.2.840.113549.1.9.16.1.4";
const SIGNING_TIME: &str = "1.2.840.113549.1.9.5";
const MESSAGE_DIGEST: &str = "1.2.840.113549.1.9.4";
const CONTENT_TYPE: &str = "1.2.840.113549.1.9.3";
const TIME_STAMP_TOKEN: &str = "1.2.840.113549.1.9.16.2.14";
const REVOCATION_ARCHIVAL: &str = "1.2.840.113583.1.1.8";

// The most certificates and attributes read.
const MAX_ITEMS: usize = 100;

/// What a signature's signed data says.
#[derive(Debug, Clone, Default)]
pub(super) struct SignedData {
    pub certificates: Vec<Certificate>,
    /// The certificate of the signer, if it is among them.
    pub signer: Option<usize>,
    /// The hash the signer used, such as `SHA-256`.
    pub digest: Option<String>,
    /// When the signer's computer says it signed.
    pub signing_time: Option<Date>,
    /// Whether a time stamp of an authority comes with the signature.
    pub stamped: bool,
    /// When that authority says it saw it.
    pub stamp_time: Option<Date>,
    /// How many signers it has; only the first is read.
    pub signers: usize,
    /// The object identifier of what is signed.
    pub content_type: String,
    /// What is signed, if it is inside.
    pub content: Option<Vec<u8>>,
    /// The object identifier of the signer's hash.
    pub digest_oid: String,
    /// The signed attributes, encoded as the set that was signed.
    pub signed_attributes: Option<Vec<u8>>,
    /// The hash of the content that the signed attributes give.
    pub message_digest: Option<Vec<u8>>,
    /// The type of content that the signed attributes give.
    pub attribute_type: Option<String>,
    /// The signature's AlgorithmIdentifier, and the signature.
    pub algorithm: Vec<u8>,
    pub signature: Vec<u8>,
    /// The time stamp token that comes with the signature, as encoded.
    pub stamp_token: Option<Vec<u8>>,
    /// The CRLs and OCSP responses that Adobe's programs put among the signed
    /// attributes (adbe-revocationInfoArchival).
    pub archived_crls: Vec<Vec<u8>>,
    pub archived_ocsps: Vec<Vec<u8>>,
}

/// Reads the signed data in `bytes`, which may have padding after it. `None`
/// if it isn't signed data.
pub(super) fn read(bytes: &[u8]) -> Option<SignedData> {
    let (content, _) = asn1::read(bytes)?;
    let parts = signed_data(content)?;
    let mut data = SignedData::default();
    let mut signer_info = None;
    if let Some(encapsulated) = parts.children().nth(2) {
        let mut encapsulated = encapsulated.children();
        data.content_type = encapsulated
            .next()
            .and_then(|oid| oid.oid())
            .unwrap_or_default();
        data.content = encapsulated
            .next()
            .and_then(|content| content.children().next())
            .map(|content| content.octets());
    }
    for part in parts.children().skip(3) {
        if part.tag == context(0) {
            data.certificates = part
                .children()
                .take(MAX_ITEMS)
                .filter_map(Certificate::from_value)
                .collect();
        } else if part.tag == asn1::SET {
            data.signers = part.children().take(MAX_ITEMS).count();
            signer_info = part.children().next();
        }
    }
    // In a document time stamp, the signed data is the stamp itself.
    data.stamp_time = stamp_time(parts);
    data.stamped = data.stamp_time.is_some();
    if let Some(info) = signer_info {
        read_signer(info, &mut data);
    }
    Some(data)
}

/// The hash and the digest that a TSTInfo says it saw.
pub(super) fn imprint(info: &[u8]) -> Option<(String, Vec<u8>)> {
    let (info, _) = asn1::read(info)?;
    let mut imprint = info.children().nth(2)?.children();
    let algorithm = imprint.next()?.children().next()?.oid()?;
    Some((algorithm, imprint.next()?.octets()))
}

// The SignedData inside a ContentInfo.
fn signed_data(content: Value<'_>) -> Option<Value<'_>> {
    let mut parts = content.children();
    if parts.next()?.oid()? != SIGNED_DATA {
        return None;
    }
    let data = parts.next()?.children().next()?;
    (data.tag == asn1::SEQUENCE).then_some(data)
}

// The time of a SignedData whose content is a TSTInfo.
fn stamp_time(data: Value<'_>) -> Option<Date> {
    let mut encapsulated = data.children().nth(2)?.children();
    if encapsulated.next()?.oid()? != TIME_STAMP_INFO {
        return None;
    }
    let content = encapsulated.next()?.children().next()?.octets();
    let (info, _) = asn1::read(&content)?;
    // After the version, the policy, the hash and the serial number.
    info.children().nth(4)?.time()
}

fn read_signer(info: Value<'_>, data: &mut SignedData) {
    let mut parts = info.children().skip(1);
    // Who signed: an issuer and a serial number, or a key identifier.
    if let Some(identifier) = parts.next() {
        data.signer = if identifier.tag == asn1::SEQUENCE {
            let mut parts = identifier.children();
            let issuer = parts.next().map(|issuer| issuer.raw);
            let serial = parts.next().map(|serial| match serial.content {
                [0, rest @ ..] if !rest.is_empty() => rest,
                all => all,
            });
            data.certificates.iter().position(|certificate| {
                Some(certificate.issuer_der.as_slice()) == issuer
                    && Some(certificate.serial.as_slice()) == serial
            })
        } else {
            let key = identifier.octets();
            data.certificates
                .iter()
                .position(|certificate| certificate.key_identifier.as_deref() == Some(&key[..]))
        };
    }
    data.digest_oid = parts
        .next()
        .and_then(|algorithm| algorithm.children().next())
        .and_then(|oid| oid.oid())
        .unwrap_or_default();
    data.digest = Some(data.digest_oid.clone())
        .filter(|oid| !oid.is_empty())
        .map(digest_name);
    for part in parts {
        // The signature's algorithm and value, between the attributes.
        if part.tag == asn1::SEQUENCE {
            data.algorithm = part.raw.to_vec();
            continue;
        }
        if part.tag & !0x20 == 0x04 {
            data.signature = part.octets();
            continue;
        }
        // The signed attributes, and the ones added afterwards.
        if part.tag != context(0) && part.tag != context(1) {
            continue;
        }
        if part.tag == context(0) {
            // What is signed is the attributes with the tag of a set.
            let mut set = part.raw.to_vec();
            set[0] = asn1::SET;
            data.signed_attributes = Some(set);
        }
        for attribute in part.children().take(MAX_ITEMS) {
            let mut pair = attribute.children();
            let kind = pair.next().and_then(|oid| oid.oid());
            let Some(value) = pair.next().and_then(|set| set.children().next()) else {
                continue;
            };
            match kind.as_deref() {
                Some(SIGNING_TIME) if part.tag == context(0) => data.signing_time = value.time(),
                Some(MESSAGE_DIGEST) if part.tag == context(0) => {
                    data.message_digest = Some(value.octets());
                }
                Some(CONTENT_TYPE) if part.tag == context(0) => data.attribute_type = value.oid(),
                Some(REVOCATION_ARCHIVAL) if part.tag == context(0) => {
                    for kind in value.children() {
                        let items = kind
                            .children()
                            .next()
                            .into_iter()
                            .flat_map(|list| list.children())
                            .take(MAX_ITEMS)
                            .map(|item| item.raw.to_vec());
                        if kind.tag == context(0) {
                            data.archived_crls.extend(items);
                        } else if kind.tag == context(1) {
                            data.archived_ocsps.extend(items);
                        }
                    }
                }
                Some(TIME_STAMP_TOKEN) if part.tag == context(1) => {
                    data.stamped = true;
                    data.stamp_time = signed_data(value).and_then(stamp_time);
                    data.stamp_token = Some(value.raw.to_vec());
                }
                _ => {}
            }
        }
    }
}

fn digest_name(oid: String) -> String {
    match oid.as_str() {
        "1.2.840.113549.2.5" => "MD5",
        "1.3.14.3.2.26" => "SHA-1",
        "2.16.840.1.101.3.4.2.1" => "SHA-256",
        "2.16.840.1.101.3.4.2.2" => "SHA-384",
        "2.16.840.1.101.3.4.2.3" => "SHA-512",
        "2.16.840.1.101.3.4.2.4" => "SHA-224",
        "1.3.36.3.2.1" => "RIPEMD-160",
        _ => return oid,
    }
    .to_string()
}
