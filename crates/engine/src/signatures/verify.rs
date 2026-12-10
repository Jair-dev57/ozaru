//! Checking a signature: that it matches the bytes it says it signs (ISO
//! 32000-2, section 12.8; RFC 5652), and that its certificate leads to one the
//! caller trusts (RFC 5280).
//!
//! Whether a certificate was revoked is checked when asked, with the OCSP
//! responses and CRLs given or kept in the file. **Not checked:** what changed in
//! a file after it was signed.

use super::asn1::{self, context};
use super::cms::{self, SignedData};
use super::revocation::{Revocation, revocation_status};
use super::x509::Certificate;
use super::{Signature, ValidationData};
use crate::base::deadline;
use crate::crypto::{Curve, Hash, RsaKey};
use crate::document::Date;

// The longest chain of certificates followed, and the most certificates tried
// as the issuer of one.
const MAX_CHAIN: usize = 8;
const MAX_ISSUERS: usize = 4;

const TIME_STAMPING: &str = "1.3.6.1.5.5.7.3.8";

/// What checking a signature found.
#[derive(Debug, Clone, Default)]
pub struct Verification {
    /// Whether the signature matches the bytes it signs: they weren't changed,
    /// and the holder of the signer's key signed them. It says nothing of who
    /// that is.
    pub intact: bool,
    /// Whether the signer's certificate leads to a trusted one, with every
    /// certificate on the way valid. `false` for a signature that isn't intact.
    pub trusted: bool,
    /// Whether its time stamp was checked and comes from a trusted authority,
    /// whose time is then the one certificates are checked at.
    pub timestamp_trusted: bool,
    /// Whether, when asked, every certificate from the signer's to the trusted
    /// one was found not revoked at the time it is checked at.
    pub revocation_checked: bool,
    /// Whether a certificate on the way was revoked by then. Such a signature
    /// isn't trusted.
    pub revoked: bool,
    /// What is wrong, in words.
    pub problems: Vec<String>,
}

/// Checks `signature`, read from `file`. `trusted` are the certificates the
/// caller trusts, usually the roots of authorities, and `now` is the current
/// time in UTC.
pub fn verify_signature(
    signature: &Signature,
    file: &[u8],
    trusted: &[Certificate],
    now: Date,
) -> Verification {
    verify_signature_with(
        signature,
        file,
        trusted,
        now,
        &ValidationData::default(),
        false,
    )
}

/// [`verify_signature`], with the certificates of `extra` to build the chain
/// and, if `revocation`, a check that none on the way was revoked, with the
/// OCSP responses and CRLs of `extra` and those the signature carries.
pub fn verify_signature_with(
    signature: &Signature,
    file: &[u8],
    trusted: &[Certificate],
    now: Date,
    extra: &ValidationData,
    revocation: bool,
) -> Verification {
    let mut result = Verification::default();
    let Some([first, second]) = signature.ranges else {
        result.problems.push(
            "the byte range doesn't leave exactly the signature out, so it isn't known what it \
             signs"
                .to_string(),
        );
        return result;
    };
    let pieces = [&file[first.0..first.1], &file[second.0..second.1]];
    let signed = match check_content(signature, &pieces) {
        Ok(signed) => signed,
        Err(problem) => {
            result.problems.push(problem);
            return result;
        }
    };
    result.intact = true;
    let Some(signer) = signed.signer else {
        result
            .problems
            .push("the certificate of the signer isn't in the signature".to_string());
        return result;
    };
    let signer = &signed.certificates[signer];

    // The time to check certificates at: the one of a trusted time stamp, or
    // else now, as the signer's own clock proves nothing.
    let mut time = now;
    if signature.is_document_timestamp {
        if let Some(stamped) = signature.timestamp {
            time = stamped;
        }
    } else if let Some(token) = &signed.stamp_token {
        match check_stamp(token, &signed.signature, trusted) {
            Ok(stamped) => {
                result.timestamp_trusted = true;
                time = stamped;
            }
            Err(problem) => result.problems.push(format!("time stamp: {problem}")),
        }
    }

    if signature.is_document_timestamp && !may_stamp(signer) {
        result
            .problems
            .push("the certificate isn't one for time stamping".to_string());
        return result;
    }
    // keyUsage, if there, must allow signing documents: digitalSignature or
    // nonRepudiation.
    if signer
        .extensions
        .key_usage
        .is_some_and(|bits| bits & 0b11 == 0)
    {
        result
            .problems
            .push("the certificate of the signer isn't for signing".to_string());
        return result;
    }
    let mut others = signed.certificates.clone();
    others.extend(
        extra
            .certificates
            .iter()
            .take(MAX_EXTRA)
            .filter_map(|der| Certificate::read(der)),
    );
    let path = match check_chain(signer, &others, trusted, time) {
        Ok(path) => path,
        Err(problem) => {
            result.problems.push(problem);
            return result;
        }
    };
    result.trusted = true;
    result.timestamp_trusted |= signature.is_document_timestamp;
    if revocation {
        let ocsps: Vec<Vec<u8>> = extra
            .ocsps
            .iter()
            .chain(&signed.archived_ocsps)
            .take(MAX_EXTRA)
            .cloned()
            .collect();
        let crls: Vec<Vec<u8>> = extra
            .crls
            .iter()
            .chain(&signed.archived_crls)
            .take(MAX_EXTRA)
            .cloned()
            .collect();
        let mut all_good = true;
        for (certificate, issuer) in &path {
            deadline::check();
            match revocation_status(certificate, issuer, &ocsps, &crls, time) {
                Revocation::Good => {}
                Revocation::Revoked(when) => {
                    result.revoked = true;
                    result.trusted = false;
                    all_good = false;
                    result.problems.push(format!(
                        "the certificate of {} was revoked on {:04}-{:02}-{:02}",
                        name_of(certificate),
                        when.year,
                        when.month,
                        when.day
                    ));
                }
                Revocation::Unknown(why) => {
                    all_good = false;
                    result
                        .problems
                        .push(format!("revocation isn't known {why}"));
                }
            }
        }
        result.revocation_checked = all_good;
    }
    result
}

// The most certificates, OCSP responses and CRLs used from outside the
// signature.
const MAX_EXTRA: usize = 1_000;

// Checks that the signature signs `pieces`, and gives its signed data.
fn check_content(signature: &Signature, pieces: &[&[u8]; 2]) -> Result<SignedData, String> {
    let changed = || "the signed bytes were changed".to_string();
    // The oldest format: a bare RSA signature of a SHA-1 hash.
    if signature.subfilter == "adbe.x509.rsa_sha1" {
        let signer = signature
            .signer_certificate()
            .ok_or("it has no certificate")?;
        let (value, _) = asn1::read(&signature.contents).ok_or("it can't be read")?;
        let digest = Hash::Sha1.digest(pieces);
        let (modulus, exponent) = rsa_key(&signer.public_key).ok_or("its key isn't RSA")?;
        let key = RsaKey {
            modulus: &modulus,
            exponent: &exponent,
        };
        if !key.verify_pkcs1(Hash::Sha1, &digest, &value.octets()) {
            return Err(changed());
        }
        return Ok(SignedData {
            certificates: signature.certificates.clone(),
            signer: signature.signer,
            ..SignedData::default()
        });
    }

    let signed = cms::read(&signature.contents).ok_or("the signature can't be read")?;
    if signed.signers != 1 {
        return Err("it must have exactly one signer".to_string());
    }
    let hash = Hash::from_oid(&signed.digest_oid).ok_or_else(|| {
        let name = signed.digest.as_deref().unwrap_or("unknown");
        format!("the hash {name} isn't one that can be checked")
    })?;
    // What the signer's hash is of, which each format sets its own way.
    let content_digest = match signature.subfilter.as_str() {
        "adbe.pkcs7.detached" | "ETSI.CAdES.detached" => {
            // The hash is compared with the one of the file, so a copy of the
            // content that some programs leave inside makes no difference.
            if signed.content_type != cms::DATA {
                return Err("it signs something other than the file".to_string());
            }
            hash.digest(pieces)
        }
        "adbe.pkcs7.sha1" => {
            let content = signed.content.as_deref().ok_or("it has no content")?;
            if content != Hash::Sha1.digest(pieces) {
                return Err(changed());
            }
            hash.digest(&[content])
        }
        "ETSI.RFC3161" => {
            let content = stamp_content(&signed)?;
            if !imprint_matches(content, pieces)? {
                return Err(changed());
            }
            hash.digest(&[content])
        }
        other => {
            return Err(format!(
                "the format {other:?} isn't one that can be checked"
            ));
        }
    };
    check_signer(&signed, hash, &content_digest)?;
    Ok(signed)
}

// Checks the signature of the signer over content whose hash is `digest`.
pub(super) fn check_signer(signed: &SignedData, hash: Hash, digest: &[u8]) -> Result<(), String> {
    let signer = signed
        .signer
        .map(|index| &signed.certificates[index])
        .ok_or("the certificate of the signer isn't in the signature")?;
    let signed_digest = match &signed.signed_attributes {
        Some(attributes) => {
            if signed.message_digest.as_deref() != Some(digest) {
                return Err("the signed bytes were changed".to_string());
            }
            if signed.attribute_type.as_deref() != Some(signed.content_type.as_str()) {
                return Err("its signed attributes are of other content".to_string());
            }
            hash.digest(&[attributes])
        }
        // Without attributes the signature is of the content itself.
        None => digest.to_vec(),
    };
    check_math(
        &signed.algorithm,
        &signer.public_key,
        Some(hash),
        &signed_digest,
        &signed.signature,
    )
}

// The TSTInfo of a time stamp.
pub(super) fn stamp_content(signed: &SignedData) -> Result<&[u8], String> {
    signed
        .content
        .as_deref()
        .filter(|_| signed.content_type == cms::TIME_STAMP_INFO)
        .ok_or_else(|| "it isn't a time stamp".to_string())
}

// Whether the time stamp saw `pieces`.
pub(super) fn imprint_matches(content: &[u8], pieces: &[&[u8]]) -> Result<bool, String> {
    let (algorithm, imprint) = cms::imprint(content).ok_or("the time stamp can't be read")?;
    let hash = Hash::from_oid(&algorithm).ok_or("its hash isn't one that can be checked")?;
    Ok(hash.digest(pieces) == imprint)
}

// Checks the time stamp that comes with a signature, whose value is
// `signature`, and gives its time if a trusted authority made it.
fn check_stamp(token: &[u8], signature: &[u8], trusted: &[Certificate]) -> Result<Date, String> {
    let stamp = cms::read(token).ok_or("it can't be read")?;
    let content = stamp_content(&stamp)?;
    if !imprint_matches(content, &[signature])? {
        return Err("it is of another signature".to_string());
    }
    let hash = Hash::from_oid(&stamp.digest_oid).ok_or("its hash isn't one that can be checked")?;
    check_signer(&stamp, hash, &hash.digest(&[content]))?;
    let time = stamp.stamp_time.ok_or("it has no time")?;
    let signer = &stamp.certificates[stamp.signer.ok_or("it has no certificate")?];
    if !may_stamp(signer) {
        return Err("its certificate isn't one for time stamping".to_string());
    }
    check_chain(signer, &stamp.certificates, trusted, time)?;
    Ok(time)
}

fn may_stamp(certificate: &Certificate) -> bool {
    certificate
        .extensions
        .purposes
        .as_ref()
        .is_some_and(|purposes| purposes.iter().any(|p| p == TIME_STAMPING))
}

pub(super) fn name_of(certificate: &Certificate) -> &str {
    certificate.subject.common_name().unwrap_or("unnamed")
}

pub(super) fn moment(date: &Date) -> (u16, u8, u8, u8, u8, u8) {
    (
        date.year,
        date.month,
        date.day,
        date.hour,
        date.minute,
        date.second,
    )
}

pub(super) fn check_dates(certificate: &Certificate, time: Date) -> Result<(), String> {
    let (Some(from), Some(to)) = (&certificate.not_before, &certificate.not_after) else {
        return Err(format!(
            "the dates of the certificate of {} can't be read",
            name_of(certificate)
        ));
    };
    if moment(&time) < moment(from) {
        return Err(format!(
            "the certificate of {} wasn't valid yet",
            name_of(certificate)
        ));
    }
    if moment(&time) > moment(to) {
        return Err(format!(
            "the certificate of {} has expired",
            name_of(certificate)
        ));
    }
    Ok(())
}

// Whether the key of `issuer` signed `certificate`.
pub(super) fn issued(issuer: &Certificate, certificate: &Certificate) -> bool {
    issuer.subject_der == certificate.issuer_der
        && check_math(
            &certificate.signature_algorithm,
            &issuer.public_key,
            None,
            &certificate.signed,
            &certificate.signature,
        )
        .is_ok()
}

// Whether `issuer` is an authority that may issue a certificate with `below`
// others hanging from it.
fn may_issue(issuer: &Certificate, below: usize) -> bool {
    let extensions = &issuer.extensions;
    extensions.authority
        // keyCertSign is bit 5.
        && extensions.key_usage.is_none_or(|bits| bits & (1 << 5) != 0)
        && extensions.path_length.is_none_or(|length| below <= length)
}

// Follows the issuers of `signer`, among `others`, up to a trusted
// certificate. Every certificate on the way must be valid at `time`, and each
// issuer an authority.
fn check_chain(
    signer: &Certificate,
    others: &[Certificate],
    trusted: &[Certificate],
    time: Date,
) -> Result<Vec<(Certificate, Certificate)>, String> {
    // Each certificate on the way and its issuer.
    let mut path = Vec::new();
    let mut current = signer;
    for below in 0..MAX_CHAIN {
        deadline::check();
        check_dates(current, time)?;
        // A certificate trusted by name and key needs nothing above it.
        if trusted.iter().any(|anchor| anchor.der == current.der) {
            return Ok(path);
        }
        if current.extensions.unknown_critical {
            return Err(format!(
                "the certificate of {} has a restriction that can't be checked",
                name_of(current)
            ));
        }
        // A trusted certificate that isn't an authority, such as a person's,
        // is trusted for what it signs, not for the certificates it makes.
        let anchor = trusted
            .iter()
            .filter(|anchor| anchor.subject_der == current.issuer_der && may_issue(anchor, below))
            .take(MAX_ISSUERS)
            .find(|anchor| issued(anchor, current));
        if let Some(anchor) = anchor {
            check_dates(anchor, time)?;
            path.push((current.clone(), anchor.clone()));
            return Ok(path);
        }
        let issuer = others
            .iter()
            .filter(|other| other.subject_der == current.issuer_der && other.der != current.der)
            .take(MAX_ISSUERS)
            .find(|other| issued(other, current))
            .ok_or_else(|| {
                format!(
                    "no trusted certificate issued the one of {}",
                    name_of(current)
                )
            })?;
        if !may_issue(issuer, below) {
            return Err(format!(
                "{} may not issue the certificate of {}",
                name_of(issuer),
                name_of(current)
            ));
        }
        path.push((current.clone(), issuer.clone()));
        current = issuer;
    }
    Err("the chain of certificates is too long".to_string())
}

// The modulus and exponent of an RSA SubjectPublicKeyInfo.
pub(super) fn rsa_key(info: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let (info, _) = asn1::read(info)?;
    let bits = info.children().nth(1)?;
    let (key, _) = asn1::read(bits.content.get(1..)?)?;
    let mut parts = key.children();
    Some((
        parts.next()?.content.to_vec(),
        parts.next()?.content.to_vec(),
    ))
}

// What a signature's AlgorithmIdentifier asks for.
enum Scheme {
    Pkcs1(Option<Hash>),
    Pss { hash: Hash, mask: Hash, salt: usize },
    Ecdsa(Hash),
}

fn scheme(algorithm: &[u8]) -> Option<Scheme> {
    let (algorithm, _) = asn1::read(algorithm)?;
    let mut parts = algorithm.children();
    let oid = parts.next()?.oid()?;
    Some(match oid.as_str() {
        "1.2.840.113549.1.1.1" => Scheme::Pkcs1(None),
        "1.2.840.113549.1.1.5" => Scheme::Pkcs1(Some(Hash::Sha1)),
        "1.2.840.113549.1.1.11" => Scheme::Pkcs1(Some(Hash::Sha256)),
        "1.2.840.113549.1.1.12" => Scheme::Pkcs1(Some(Hash::Sha384)),
        "1.2.840.113549.1.1.13" => Scheme::Pkcs1(Some(Hash::Sha512)),
        "1.2.840.113549.1.1.10" => {
            // The parameters of PSS, SHA-1 and 20 bytes of salt by default.
            let (mut hash, mut mask, mut salt) = (Hash::Sha1, Hash::Sha1, 20);
            for part in parts.next().iter().flat_map(|p| p.children()) {
                let value = part.children().next()?;
                if part.tag == context(0) {
                    hash = Hash::from_oid(&value.children().next()?.oid()?)?;
                } else if part.tag == context(1) {
                    let generator = value.children().nth(1)?;
                    mask = Hash::from_oid(&generator.children().next()?.oid()?)?;
                } else if part.tag == context(2) {
                    salt = value
                        .content
                        .iter()
                        .try_fold(0usize, |total, &byte| {
                            total.checked_mul(256)?.checked_add(usize::from(byte))
                        })
                        .filter(|&salt| salt <= 1024)?;
                }
            }
            Scheme::Pss { hash, mask, salt }
        }
        "1.2.840.10045.4.1" => Scheme::Ecdsa(Hash::Sha1),
        "1.2.840.10045.4.3.2" => Scheme::Ecdsa(Hash::Sha256),
        "1.2.840.10045.4.3.3" => Scheme::Ecdsa(Hash::Sha384),
        "1.2.840.10045.4.3.4" => Scheme::Ecdsa(Hash::Sha512),
        _ => return None,
    })
}

// Checks a signature made as `algorithm` says with the key of `info`. With
// `hash`, `data` is already its digest; without it, as in a certificate, the
// algorithm names the hash of `data`.
pub(super) fn check_math(
    algorithm: &[u8],
    info: &[u8],
    hash: Option<Hash>,
    data: &[u8],
    signature: &[u8],
) -> Result<(), String> {
    let unsupported = || "its algorithm isn't one that can be checked".to_string();
    let wrong = || "the signature doesn't match".to_string();
    let scheme = scheme(algorithm).ok_or_else(unsupported)?;
    let named = match &scheme {
        Scheme::Pkcs1(named) => *named,
        Scheme::Pss { hash, .. } => Some(*hash),
        Scheme::Ecdsa(hash) => Some(*hash),
    };
    let (hash, digest) = match (hash, named) {
        (Some(hash), named) if named.is_none_or(|named| named == hash) => (hash, data.to_vec()),
        (None, Some(named)) => (named, named.digest(&[data])),
        _ => return Err(unsupported()),
    };
    let valid = match scheme {
        Scheme::Pkcs1(_) | Scheme::Pss { .. } => {
            let (modulus, exponent) = rsa_key(info).ok_or_else(unsupported)?;
            let key = RsaKey {
                modulus: &modulus,
                exponent: &exponent,
            };
            match scheme {
                Scheme::Pss { mask, salt, .. } => {
                    key.verify_pss(hash, mask, salt, &digest, signature)
                }
                _ => key.verify_pkcs1(hash, &digest, signature),
            }
        }
        Scheme::Ecdsa(_) => {
            let (curve, point) = ec_key(info).ok_or_else(unsupported)?;
            let (value, _) = asn1::read(signature).ok_or_else(wrong)?;
            let mut parts = value.children();
            let (r, s) = parts.next().zip(parts.next()).ok_or_else(wrong)?;
            curve.verify(&point, &digest, r.content, s.content)
        }
    };
    if valid { Ok(()) } else { Err(wrong()) }
}

// The curve and the point of an ECDSA SubjectPublicKeyInfo.
pub(super) fn ec_key(info: &[u8]) -> Option<(Curve, Vec<u8>)> {
    let (info, _) = asn1::read(info)?;
    let mut parts = info.children();
    let mut algorithm = parts.next()?.children();
    if algorithm.next()?.oid()? != "1.2.840.10045.2.1" {
        return None;
    }
    let curve = match algorithm.next()?.oid()?.as_str() {
        "1.2.840.10045.3.1.7" => Curve::P256,
        "1.3.132.0.34" => Curve::P384,
        "1.3.132.0.35" => Curve::P521,
        _ => return None,
    };
    Some((curve, parts.next()?.content.get(1..)?.to_vec()))
}

/// The certificates whose revocation matters for `signature`, each with its
/// issuer: up the chain of its signer and, if it has a time stamp, of the
/// authority's, among their certificates and those of `extra`. A certificate
/// that is its own issuer, as a root, isn't among them, nor one whose issuer
/// isn't found. Nothing is trusted or checked but that each issuer signed.
pub fn revocation_pairs(
    signature: &Signature,
    extra: &ValidationData,
) -> Vec<(Certificate, Certificate)> {
    let mut pairs: Vec<(Certificate, Certificate)> = Vec::new();
    let Some(signed) = cms::read(&signature.contents) else {
        return pairs;
    };
    let mut pool = signed.certificates.clone();
    pool.extend(
        extra
            .certificates
            .iter()
            .take(MAX_EXTRA)
            .filter_map(|der| Certificate::read(der)),
    );
    let mut starts: Vec<Certificate> = signed
        .signer
        .map(|i| signed.certificates[i].clone())
        .into_iter()
        .collect();
    if let Some(stamp) = signed.stamp_token.as_deref().and_then(cms::read) {
        pool.extend(stamp.certificates.iter().cloned());
        starts.extend(stamp.signer.map(|i| stamp.certificates[i].clone()));
    }
    for start in starts {
        let mut current = start;
        for _ in 0..MAX_CHAIN {
            deadline::check();
            if current.is_self_issued() {
                break;
            }
            let Some(issuer) = pool
                .iter()
                .filter(|other| other.subject_der == current.issuer_der && other.der != current.der)
                .take(MAX_ISSUERS)
                .find(|other| issued(other, &current))
                .cloned()
            else {
                break;
            };
            if !pairs.iter().any(|(c, _)| c.der == current.der) {
                pairs.push((current.clone(), issuer.clone()));
            }
            current = issuer;
        }
    }
    pairs
}
