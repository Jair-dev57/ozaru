//! The digital signatures of a document (ISO 32000-2, section 12.8): who signed,
//! when, and how much of the file each signature covers.
//!
//! Reading verifies nothing: what [`read_signatures`] gives is what the file
//! says. [`verify_signature`] checks whether a signature really matches the
//! file and leads to a certificate the caller trusts.

mod asn1;
mod build;
mod changes;
mod cms;
mod keys;
mod revocation;
mod timestamp;
mod verify;
mod x509;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::base::deadline;
use crate::document::{Date, Document, FieldKind, decode_text_string, parse_date};
use crate::syntax::{Dictionary, Object, ObjectId};

pub use build::{
    SignedDataRequest, signature_algorithm, signed_attributes, signed_data, signed_data_stamped,
};
pub use keys::{KeyError, KeyFile, PrivateKey, read_key_file};
pub use revocation::{Revocation, ocsp_request, revocation_status};
pub use timestamp::{read_timestamp_response, timestamp_request};
pub use verify::{Verification, revocation_pairs, verify_signature, verify_signature_with};
pub use x509::{Certificate, Name};

// The most signatures read, and the most steps up the tree of fields.
const MAX_SIGNATURES: usize = 1_000;
const MAX_DEPTH: usize = 64;

/// A signature of a document.
#[derive(Debug, Clone)]
pub struct Signature {
    /// The full name of its form field.
    pub field: String,
    /// The page that shows it, from 0.
    pub page: Option<usize>,
    /// The format of the signature (`/SubFilter`), such as
    /// `adbe.pkcs7.detached` or `ETSI.CAdES.detached`.
    pub subfilter: String,
    /// `/Name`, the signer as the program that signed wrote it. The
    /// certificate is the better source: this is just text.
    pub name: Option<String>,
    pub reason: Option<String>,
    pub location: Option<String>,
    pub contact: Option<String>,
    /// `/M`, when the program that signed says it did.
    pub date: Option<Date>,
    /// The time inside the signature, also from the signer's computer.
    pub signing_time: Option<Date>,
    /// Whether it carries the time stamp of an authority.
    pub timestamped: bool,
    /// When that authority says it saw the signature.
    pub timestamp: Option<Date>,
    /// Whether it is a time stamp of the whole document (`ETSI.RFC3161`)
    /// rather than someone's signature.
    pub is_document_timestamp: bool,
    /// For a certification, the changes its author allows (`DocMDP`): 1 none,
    /// 2 filling forms and signing, 3 also annotating.
    pub certification: Option<u8>,
    /// The certificates it carries.
    pub certificates: Vec<Certificate>,
    /// The one of the signer among them.
    pub signer: Option<usize>,
    /// The hash used, such as `SHA-256`.
    pub digest: Option<String>,
    /// How many bytes of the file it covers: the file as it was when signed.
    /// `None` if `/ByteRange` doesn't make sense.
    pub signed_length: Option<usize>,
    /// Whether it covers every byte of the file but its own signature. If not,
    /// something was added after signing, or the signature isn't where it
    /// should be.
    pub covers_whole_file: bool,
    /// Whether everything added after signing, if anything, only keeps
    /// signatures checkable: validation data and document time stamps that
    /// show nothing. Then what was signed still stands as it was.
    pub only_validation_after: bool,
    /// `/Contents`, the signature itself, with the zeros that fill its space.
    pub contents: Vec<u8>,
    // The two pieces `/ByteRange` says are signed, as start and end, if the
    // gap between them holds this signature and nothing else.
    ranges: Option<[(usize, usize); 2]>,
}

impl Signature {
    /// The certificate of who signed.
    pub fn signer_certificate(&self) -> Option<&Certificate> {
        self.certificates.get(self.signer?)
    }
}

/// The signatures of a document, in the order they were made. Fields waiting
/// to be signed aren't among them.
pub fn read_signatures(document: &mut Document<'_>) -> Vec<Signature> {
    let fields: Vec<_> = document
        .form_fields()
        .into_iter()
        .filter(|field| field.kind == FieldKind::Signature)
        .collect();
    let mut signatures: Vec<Signature> = Vec::new();
    // What was read of each signature dictionary, shared by its fields.
    let mut read: HashMap<ObjectId, Option<Signature>> = HashMap::new();
    for field in fields.into_iter().take(MAX_SIGNATURES) {
        deadline::check();
        let Some(value) = value_of(document, field.id) else {
            continue;
        };
        let id = value.as_reference();
        let mut signature = match id.and_then(|id| read.get(&id)) {
            Some(signature) => signature.clone(),
            None => {
                let signature = read_one(document, &value);
                if let Some(id) = id {
                    read.insert(id, signature.clone());
                }
                signature
            }
        };
        if let Some(signature) = &mut signature {
            signature.field = field.name;
            signature.page = field.widgets.iter().find_map(|widget| widget.page);
        }
        signatures.extend(signature);
    }
    signatures.sort_by_key(|signature| signature.signed_length.unwrap_or(usize::MAX));
    signatures
}

// `/V` of a field, its own or one it inherits.
fn value_of(document: &mut Document<'_>, field: ObjectId) -> Option<Object> {
    let mut next = Some(field);
    let mut seen = HashSet::new();
    while let Some(id) = next.take() {
        if seen.len() >= MAX_DEPTH || !seen.insert(id) {
            break;
        }
        let object = document.resolver().resolve(id).ok()?;
        let dictionary = object.as_dictionary()?;
        if let Some(value) = dictionary.get("V") {
            return Some(value.clone());
        }
        next = dictionary.get("Parent").and_then(Object::as_reference);
    }
    None
}

fn resolved(document: &mut Document<'_>, object: &Object) -> Arc<Object> {
    match object {
        Object::Reference(id) => document
            .resolver()
            .resolve(*id)
            .unwrap_or_else(|_| Arc::new(Object::Null)),
        other => Arc::new(other.clone()),
    }
}

// The value of `key`, following a reference.
fn entry(document: &mut Document<'_>, dictionary: &Dictionary, key: &str) -> Arc<Object> {
    match dictionary.get(key) {
        Some(value) => resolved(document, value),
        None => Arc::new(Object::Null),
    }
}

fn text(document: &mut Document<'_>, dictionary: &Dictionary, key: &str) -> Option<String> {
    let value = entry(document, dictionary, key);
    let text = decode_text_string(value.as_string()?.as_bytes());
    (!text.is_empty()).then_some(text)
}

fn name(document: &mut Document<'_>, dictionary: &Dictionary, key: &str) -> Option<String> {
    let value = entry(document, dictionary, key);
    Some(String::from_utf8_lossy(value.as_name()?.as_bytes()).into_owned())
}

// The signature in `value`, a signature dictionary, without its field. `None`
// if it holds no signature.
fn read_one(document: &mut Document<'_>, value: &Object) -> Option<Signature> {
    let object = resolved(document, value);
    let dictionary = object.as_dictionary()?;
    let contents = entry(document, dictionary, "Contents")
        .as_string()?
        .as_bytes()
        .to_vec();
    let subfilter = name(document, dictionary, "SubFilter").unwrap_or_default();

    let mut signed = cms::read(&contents).unwrap_or_default();
    // The oldest format keeps the certificates next to the signature.
    if subfilter == "adbe.x509.rsa_sha1" {
        let value = entry(document, dictionary, "Cert");
        let certificates = match value.as_array() {
            Some(items) => items.to_vec(),
            None => vec![value.as_ref().clone()],
        };
        signed.certificates = certificates
            .iter()
            .take(100)
            .filter_map(|item| Certificate::read(resolved(document, item).as_string()?.as_bytes()))
            .collect();
        signed.signer = (!signed.certificates.is_empty()).then_some(0);
        signed.digest = Some("SHA-1".to_string());
    }

    let date = text(document, dictionary, "M").and_then(|date| parse_date(&date));
    let byte_range = entry(document, dictionary, "ByteRange");
    let Coverage {
        signed_length,
        covers_whole_file,
        ranges,
    } = coverage(document, &byte_range, &contents);
    let only_validation_after = covers_whole_file
        || (ranges.is_some()
            && signed_length.is_some_and(|length| {
                let resolver = document.resolver();
                changes::only_validation_after(resolver.file(), length, resolver.limits())
            }));
    Some(Signature {
        field: String::new(),
        page: None,
        name: text(document, dictionary, "Name"),
        reason: text(document, dictionary, "Reason"),
        location: text(document, dictionary, "Location"),
        contact: text(document, dictionary, "ContactInfo"),
        date,
        signing_time: signed.signing_time,
        timestamped: signed.stamped,
        timestamp: signed.stamp_time,
        is_document_timestamp: subfilter == "ETSI.RFC3161",
        certification: certification(document, dictionary),
        certificates: signed.certificates,
        signer: signed.signer,
        digest: signed.digest,
        signed_length,
        covers_whole_file,
        only_validation_after,
        ranges,
        contents,
        subfilter,
    })
}

#[derive(Default)]
struct Coverage {
    signed_length: Option<usize>,
    covers_whole_file: bool,
    ranges: Option<[(usize, usize); 2]>,
}

// How far `/ByteRange`, `[0 a b c]`, reaches, and whether it is the whole file
// but the `/Contents` string between its two pieces. Anything else hidden in
// that gap would not be signed.
fn coverage(document: &mut Document<'_>, byte_range: &Object, contents: &[u8]) -> Coverage {
    let items = byte_range.as_array().unwrap_or_default();
    if items.len() != 4 {
        return Coverage::default();
    }
    let numbers: Vec<usize> = items
        .iter()
        .filter_map(|n| usize::try_from(resolved(document, n).as_integer()?).ok())
        .collect();
    let &[start, first, second, length] = numbers.as_slice() else {
        return Coverage::default();
    };
    let file = document.resolver().file();
    let end = second.checked_add(length).filter(|&end| end <= file.len());
    let Some(end) = end.filter(|_| start == 0 && first < second) else {
        return Coverage::default();
    };
    let rest_is_blank = file[end..].iter().all(u8::is_ascii_whitespace);
    let placed = is_hex_string_of(&file[first..second], contents);
    Coverage {
        signed_length: Some(end),
        covers_whole_file: rest_is_blank && placed,
        ranges: placed.then_some([(0, first), (second, end)]),
    }
}

// Whether `gap` is `contents` written as a hexadecimal string.
fn is_hex_string_of(gap: &[u8], contents: &[u8]) -> bool {
    let Some(digits) = gap.strip_prefix(b"<").and_then(|g| g.strip_suffix(b">")) else {
        return false;
    };
    let mut digits = digits
        .iter()
        .filter(|byte| !byte.is_ascii_whitespace())
        .map(|&byte| char::from(byte).to_digit(16));
    contents.iter().all(|&byte| {
        let high = digits.next().flatten();
        let low = digits.next().flatten();
        high.zip(low)
            .is_some_and(|(high, low)| high * 16 + low == u32::from(byte))
    }) && digits.next().is_none()
}

// The permissions of a certification signature (section 12.8.2.2).
fn certification(document: &mut Document<'_>, dictionary: &Dictionary) -> Option<u8> {
    let references = entry(document, dictionary, "Reference");
    for reference in references.as_array().unwrap_or_default().iter().take(10) {
        let reference = resolved(document, reference);
        let Some(reference) = reference.as_dictionary() else {
            continue;
        };
        if name(document, reference, "TransformMethod").as_deref() != Some("DocMDP") {
            continue;
        }
        let parameters = entry(document, reference, "TransformParams");
        let level = parameters
            .as_dictionary()
            .map(|parameters| entry(document, parameters, "P"))
            .and_then(|level| level.as_integer());
        return Some(match level {
            Some(level @ 1..=3) => level as u8,
            _ => 2,
        });
    }
    None
}

// The most items read from each list of the document security store.
const MAX_STORED: usize = 10_000;

/// What helps check signatures long after they were made: certificates, OCSP
/// responses and CRLs, each as encoded (DER).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValidationData {
    pub certificates: Vec<Vec<u8>>,
    pub ocsps: Vec<Vec<u8>>,
    pub crls: Vec<Vec<u8>>,
}

impl ValidationData {
    /// Whether it holds nothing.
    pub fn is_empty(&self) -> bool {
        self.certificates.is_empty() && self.ocsps.is_empty() && self.crls.is_empty()
    }

    /// Adds what `other` has that this doesn't.
    pub fn merge(&mut self, other: &ValidationData) {
        for (mine, theirs) in [
            (&mut self.certificates, &other.certificates),
            (&mut self.ocsps, &other.ocsps),
            (&mut self.crls, &other.crls),
        ] {
            for item in theirs {
                if !mine.contains(item) {
                    mine.push(item.clone());
                }
            }
        }
    }
}

/// The document security store (`/DSS`, ISO 32000-2, section 12.8.4.3): the
/// validation data a document keeps for its signatures. Empty if it has none.
pub fn read_validation_data(document: &mut Document<'_>) -> ValidationData {
    let mut data = ValidationData::default();
    let catalog = document.catalog().dictionary().clone();
    let store = entry(document, &catalog, "DSS");
    let Some(store) = store.as_dictionary().cloned() else {
        return data;
    };
    for (key, list) in [
        ("Certs", &mut data.certificates),
        ("OCSPs", &mut data.ocsps),
        ("CRLs", &mut data.crls),
    ] {
        let items = entry(document, &store, key);
        for item in items.as_array().into_iter().flatten().take(MAX_STORED) {
            deadline::check();
            if let Some(id) = item.as_reference()
                && let Ok(decoded) = document.resolver().stream_data(id)
                && !list.contains(&decoded.data)
            {
                list.push(decoded.data);
            }
        }
    }
    data
}
