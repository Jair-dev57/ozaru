//! Signing a document (ISO 32000-2, section 12.8): an incremental update adds
//! a signature field and a signature dictionary, and the CMS signature of all
//! the bytes of the file but its own place is written into it.
//!
//! The key may be held here or anywhere else: the signature comes from a
//! function given the bytes to sign, which can ask a hardware token or a
//! service. With a key read by [`crate::signatures::read_key_file`],
//! [`PrivateKey::sign`] is that function.
//!
//! [`PrivateKey::sign`]: crate::signatures::PrivateKey::sign

use super::Editor;
use super::editor::{BYTE_RANGE_PLACEHOLDER, Placeholder};
use super::forms::{text_string, win_ansi};
use crate::base::Error;
use crate::crypto::Hash;
use crate::document::{Date, Document, FieldKind};
use crate::signatures::{
    Certificate, SignedDataRequest, ValidationData, read_signatures, read_timestamp_response,
    read_validation_data, signature_algorithm, signed_attributes, signed_data_stamped,
    timestamp_request,
};
use crate::syntax::{Dictionary, Name, Object, PdfString, StringFormat};

/// The function that signs: given the bytes, it returns their signature or
/// why it couldn't.
pub type Signer<'a> = dyn FnMut(&[u8]) -> Result<Vec<u8>, String> + 'a;

/// The function that asks a time stamping authority: given the request, it
/// returns the answer, or why there is none.
pub type Stamper<'a> = dyn FnMut(&[u8]) -> Result<Vec<u8>, String> + 'a;

/// How to sign.
#[derive(Debug, Clone)]
pub struct SignatureOptions {
    /// The name of the field: an unsigned signature field of the document, or
    /// a new one. A new name is made if `None`.
    pub field: Option<String>,
    /// The page of a new field, from 0.
    pub page: usize,
    /// The box of a new field that shows, in points: `[x0, y0, x1, y1]`.
    /// `None` makes an invisible signature.
    pub rect: Option<[f64; 4]>,
    /// The signer's name, as text in the dictionary; the certificate's is what
    /// counts.
    pub name: Option<String>,
    pub reason: Option<String>,
    pub location: Option<String>,
    pub contact: Option<String>,
    /// The lines that show in the box. `None` writes who signed, when, why
    /// and where.
    pub text: Option<Vec<String>>,
    /// A certification signature, with what may change afterwards: 1 nothing,
    /// 2 filling in forms and signing, 3 that and annotations.
    pub certify: Option<u8>,
    /// A PAdES signature (`ETSI.CAdES.detached`) rather than
    /// `adbe.pkcs7.detached`.
    pub pades: bool,
    pub hash: Hash,
    /// When it is signed, in UTC.
    pub time: Date,
    /// A number used once in the request of a time stamp: 8 random bytes.
    pub nonce: [u8; 8],
}

impl SignatureOptions {
    /// An invisible signature made now, as `time` says, with SHA-256.
    pub fn new(time: Date) -> Self {
        Self {
            field: None,
            page: 0,
            rect: None,
            name: None,
            reason: None,
            location: None,
            contact: None,
            text: None,
            certify: None,
            pades: false,
            hash: Hash::Sha256,
            time,
            nonce: [0; 8],
        }
    }
}

/// Why a document couldn't be signed.
#[derive(Debug)]
pub enum SignError {
    /// The document couldn't be read or updated, as for an encrypted or
    /// damaged file.
    Pdf(Error),
    /// No certificate was given, or the first can't be read, or its key is
    /// of a kind that can't sign.
    Certificate,
    /// The private key isn't the one of the certificate.
    KeyMismatch,
    /// A field of that name exists and isn't a signature field.
    NotASignatureField(String),
    /// The field is already signed.
    AlreadySigned(String),
    /// A certification must be the first signature.
    CertifyFirst,
    /// A certification of the document allows no more changes.
    Locked,
    /// An option that can't be: the reason is in the text.
    Invalid(String),
    /// The function that signs failed, with its message.
    Signer(String),
    /// The time stamp couldn't be had, or isn't right, with why.
    Timestamp(String),
}

impl std::fmt::Display for SignError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pdf(error) => write!(formatter, "{error}"),
            Self::Certificate => write!(
                formatter,
                "the signer's certificate is missing, can't be read, or has a key that can't sign"
            ),
            Self::KeyMismatch => write!(
                formatter,
                "the private key isn't the one of the certificate"
            ),
            Self::NotASignatureField(name) => {
                write!(
                    formatter,
                    "the field {name:?} exists and isn't a signature field"
                )
            }
            Self::AlreadySigned(name) => write!(formatter, "the field {name:?} is already signed"),
            Self::CertifyFirst => write!(
                formatter,
                "a certification must be the first signature, and the document is already signed"
            ),
            Self::Locked => write!(
                formatter,
                "the document is certified with no changes allowed, so it can't be signed again"
            ),
            Self::Invalid(why) => write!(formatter, "{why}"),
            Self::Signer(why) => write!(formatter, "the signing failed: {why}"),
            Self::Timestamp(why) => write!(formatter, "the time stamp failed: {why}"),
        }
    }
}

impl std::error::Error for SignError {}

impl From<Error> for SignError {
    fn from(error: Error) -> Self {
        Self::Pdf(error)
    }
}

// The text with what the standard fonts can't draw made `?`.
fn drawable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c != '?' && win_ansi(c) == b'?' {
                '?'
            } else {
                c
            }
        })
        .collect()
}

/// Signs `document`, giving the whole signed file: the original bytes and an
/// incremental update. `certificates` has the signer's certificate first, in
/// DER, then those that lead to a trusted authority. `sign` is given the bytes
/// to sign and returns their signature, made with `options.hash`: for RSA with
/// PKCS #1 v1.5, for ECDSA as the DER of `(r, s)`.
pub fn sign_document(
    document: &mut Document<'_>,
    certificates: &[Vec<u8>],
    options: &SignatureOptions,
    sign: &mut Signer<'_>,
) -> Result<Vec<u8>, SignError> {
    sign_document_stamped(document, certificates, options, sign, None)
}

/// [`sign_document`], with a time stamp of the signature if `stamp` is given:
/// it sends a request to a time stamping authority and gives its answer (RFC
/// 3161). The stamp makes a PAdES signature of level B-T.
pub fn sign_document_stamped(
    document: &mut Document<'_>,
    certificates: &[Vec<u8>],
    options: &SignatureOptions,
    sign: &mut Signer<'_>,
    mut stamp: Option<&mut Stamper<'_>>,
) -> Result<Vec<u8>, SignError> {
    let signer = certificates.first().ok_or(SignError::Certificate)?;
    let certificate = Certificate::read(signer).ok_or(SignError::Certificate)?;
    signature_algorithm(signer, options.hash).ok_or(SignError::Certificate)?;
    if options
        .certify
        .is_some_and(|level| !(1..=3).contains(&level))
    {
        return Err(SignError::Invalid("certify must be 1, 2 or 3".into()));
    }
    if let Some(rect) = options.rect
        && (!rect.iter().all(|v| v.is_finite()) || rect[0] == rect[2] || rect[1] == rect[3])
    {
        return Err(SignError::Invalid(
            "the box of the signature is empty".into(),
        ));
    }

    let existing = read_signatures(document);
    if existing.iter().any(|s| s.certification == Some(1)) {
        return Err(SignError::Locked);
    }
    if options.certify.is_some() && !existing.is_empty() {
        return Err(SignError::CertifyFirst);
    }
    let fields = document.form_fields();
    let field_name = match &options.field {
        Some(name) if name.is_empty() => {
            return Err(SignError::Invalid("the name of the field is empty".into()));
        }
        Some(name) => name.clone(),
        None => (1..)
            .map(|n| format!("Signature{n}"))
            .find(|name| {
                !fields
                    .iter()
                    .any(|f| &f.name == name || f.name.starts_with(&format!("{name}.")))
            })
            .unwrap_or_default(),
    };
    let found = fields.iter().find(|f| f.name == field_name);
    let existing_field = match found {
        Some(field) if field.kind != FieldKind::Signature => {
            return Err(SignError::NotASignatureField(field_name));
        }
        Some(_) if existing.iter().any(|s| s.field == field_name) => {
            return Err(SignError::AlreadySigned(field_name));
        }
        Some(field) => Some((field.id, field.widgets.first().map(|w| w.id))),
        None if field_name.contains('.') => {
            return Err(SignError::Invalid(
                "a new field's name can't have a dot".into(),
            ));
        }
        None => None,
    };
    // After a certification, a new field that shows is a change of the page,
    // which readers take for a change it doesn't allow.
    if existing_field.is_none()
        && options.rect.is_some()
        && existing.iter().any(|s| s.certification.is_some())
    {
        return Err(SignError::Invalid(
            "the document is certified, and a new signature that shows would be a change it \
             doesn't allow: sign one of its empty signature fields, or leave out the box"
                .into(),
        ));
    }
    if existing_field.is_none() && options.page >= document.page_count() {
        return Err(SignError::Pdf(Error::new(
            crate::base::ErrorKind::PageNotFound,
            0,
        )));
    }

    let mut entries = Dictionary::new();
    entries.insert(
        Name::from("Filter"),
        Object::Name(Name::from("Adobe.PPKLite")),
    );
    let subfilter = if options.pades {
        "ETSI.CAdES.detached"
    } else {
        "adbe.pkcs7.detached"
    };
    entries.insert(Name::from("SubFilter"), Object::Name(Name::from(subfilter)));
    entries.insert(
        Name::from("M"),
        Object::String(PdfString::new(
            options.time.to_pdf_string().into_bytes(),
            StringFormat::Literal,
        )),
    );
    for (key, value) in [
        ("Name", &options.name),
        ("Reason", &options.reason),
        ("Location", &options.location),
        ("ContactInfo", &options.contact),
    ] {
        if let Some(value) = value {
            entries.insert(Name::from(key), text_string(value));
        }
    }

    let text = match &options.text {
        Some(lines) => lines.iter().map(|l| drawable(l)).collect(),
        None => {
            let who = options
                .name
                .clone()
                .or_else(|| certificate.subject.common_name().map(str::to_string))
                .unwrap_or_default();
            let t = &options.time;
            let mut lines = vec![
                format!("Digitally signed by {who}"),
                format!(
                    "Date: {:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
                    t.year, t.month, t.day, t.hour, t.minute, t.second
                ),
            ];
            if let Some(reason) = &options.reason {
                lines.push(format!("Reason: {reason}"));
            }
            if let Some(location) = &options.location {
                lines.push(format!("Location: {location}"));
            }
            lines.iter().map(|l| drawable(l)).collect()
        }
    };

    // Room for the certificates, the attributes and the largest signature.
    let room = certificates.iter().map(Vec::len).sum::<usize>()
        + 8192
        + if stamp.is_some() { 24_576 } else { 0 };
    let original_length = document.resolver().file().len();
    let updated = {
        let mut editor = Editor::new(document)?;
        editor.add_signature(&Placeholder {
            existing: existing_field,
            name: &field_name,
            page: options.page,
            rect: options.rect,
            entries,
            room,
            certify: options.certify,
            text,
        })?;
        editor.save_incremental()?
    };
    fill_placeholders(updated, original_length, room, &mut |pieces| {
        let digest = options.hash.digest(pieces);
        let request = SignedDataRequest {
            certificates,
            hash: options.hash,
            digest: &digest,
            time: Some(options.time),
            pades: options.pades,
        };
        let attributes = signed_attributes(&request).ok_or(SignError::Certificate)?;
        let signature = sign(&attributes).map_err(SignError::Signer)?;
        let token = match stamp.as_deref_mut() {
            Some(stamp) => {
                let digest = options.hash.digest(&[&signature]);
                let ask = timestamp_request(options.hash, &digest, &options.nonce);
                let answer = stamp(&ask).map_err(SignError::Timestamp)?;
                Some(
                    read_timestamp_response(&answer, &[&signature], &options.nonce)
                        .map_err(SignError::Timestamp)?,
                )
            }
            None => None,
        };
        signed_data_stamped(&request, &attributes, &signature, token.as_deref())
            .ok_or(SignError::Certificate)
    })
}

/// How to stamp a document.
#[derive(Debug, Clone)]
pub struct TimestampOptions {
    /// The name of the new field, made if `None`.
    pub field: Option<String>,
    pub hash: Hash,
    /// A number used once in the request, which the answer must repeat: 8
    /// random bytes.
    pub nonce: [u8; 8],
}

/// Adds a document time stamp (`ETSI.RFC3161`, ISO 32000-2, section 12.8.5):
/// an authority's stamp of the whole file as it is, which proves that it
/// existed then, and keeps the signatures before it verifiable once their
/// own certificates or algorithms age. `stamp` sends a request to the
/// authority and gives its answer.
pub fn timestamp_document(
    document: &mut Document<'_>,
    options: &TimestampOptions,
    stamp: &mut Stamper<'_>,
) -> Result<Vec<u8>, SignError> {
    let fields = document.form_fields();
    let field_name = match &options.field {
        Some(name) if name.is_empty() || name.contains('.') => {
            return Err(SignError::Invalid(
                "a new field's name can't be empty or have a dot".into(),
            ));
        }
        Some(name) if fields.iter().any(|f| &f.name == name) => {
            return Err(SignError::Invalid(format!("the field {name:?} exists")));
        }
        Some(name) => name.clone(),
        None => (1..)
            .map(|n| format!("Timestamp{n}"))
            .find(|name| {
                !fields
                    .iter()
                    .any(|f| &f.name == name || f.name.starts_with(&format!("{name}.")))
            })
            .unwrap_or_default(),
    };
    let mut entries = Dictionary::new();
    entries.insert(Name::from("Type"), Object::Name(Name::from("DocTimeStamp")));
    entries.insert(
        Name::from("Filter"),
        Object::Name(Name::from("Adobe.PPKLite")),
    );
    entries.insert(
        Name::from("SubFilter"),
        Object::Name(Name::from("ETSI.RFC3161")),
    );
    let room = 24_576;
    let original_length = document.resolver().file().len();
    let updated = {
        let mut editor = Editor::new(document)?;
        editor.add_signature(&Placeholder {
            existing: None,
            name: &field_name,
            page: 0,
            rect: None,
            entries,
            room,
            certify: None,
            text: Vec::new(),
        })?;
        editor.save_incremental()?
    };
    fill_placeholders(updated, original_length, room, &mut |pieces| {
        let digest = options.hash.digest(pieces);
        let ask = timestamp_request(options.hash, &digest, &options.nonce);
        let answer = stamp(&ask).map_err(SignError::Timestamp)?;
        read_timestamp_response(&answer, pieces, &options.nonce).map_err(SignError::Timestamp)
    })
}

// What makes the value of `/Contents` from the bytes that the ranges cover.
type Contents<'a> = dyn FnMut(&[&[u8]]) -> Result<Vec<u8>, SignError> + 'a;

/// Adds `data` to the document security store (`/DSS`) in an incremental
/// update, so the signatures can be checked once the authorities' servers are
/// gone (PAdES B-LT). What the store already has isn't added again.
pub fn add_validation_data(
    document: &mut Document<'_>,
    data: &ValidationData,
) -> Result<Vec<u8>, SignError> {
    let known = read_validation_data(document);
    if read_signatures(document)
        .iter()
        .any(|s| s.certification == Some(1))
    {
        return Err(SignError::Locked);
    }
    let mut editor = Editor::new(document)?;
    editor.add_validation_data(data, &known)?;
    Ok(editor.save_incremental()?)
}

// Writes the byte ranges into the place left for them, then what `contents`
// makes of the bytes they cover into the place of `/Contents`.
fn fill_placeholders(
    mut file: Vec<u8>,
    original_length: usize,
    room: usize,
    contents: &mut Contents<'_>,
) -> Result<Vec<u8>, SignError> {
    let missing = || SignError::Invalid("the places for the signature weren't written".into());
    let mut zeros = vec![b'<'];
    zeros.extend(std::iter::repeat_n(b'0', 2 * room));
    zeros.push(b'>');
    let start = find(&file[original_length..], &zeros).ok_or_else(missing)? + original_length;
    let end = start + zeros.len();
    let placeholder = format!("[0 {0} {0} {0}]", BYTE_RANGE_PLACEHOLDER);
    let at = find(&file[original_length..], placeholder.as_bytes()).ok_or_else(missing)?
        + original_length;
    let ranges = format!("[0 {start} {end} {}", file.len() - end);
    let ranges = format!("{ranges:<width$}]", width = placeholder.len() - 1);
    file[at..at + placeholder.len()].copy_from_slice(ranges.as_bytes());

    let value = contents(&[&file[..start], &file[end..]])?;
    if value.len() > room {
        return Err(SignError::Signer(format!(
            "the signature takes {} bytes, more than the {room} left for it",
            value.len()
        )));
    }
    let hex: Vec<u8> = value
        .iter()
        .flat_map(|b| format!("{b:02X}").into_bytes())
        .collect();
    file[start + 1..start + 1 + hex.len()].copy_from_slice(&hex);
    Ok(file)
}

// The last place of `needle`. The signature dictionary is the newest object
// that the file's own data goes into: what follows it is the engine's, so the
// last match is the placeholder even if the file wrote the same bytes earlier.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .rposition(|window| window == needle)
}
