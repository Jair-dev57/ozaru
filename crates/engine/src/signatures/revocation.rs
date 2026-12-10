//! Whether a certificate was revoked: the answers of OCSP responders (RFC
//! 6960) and the lists of revoked certificates (CRLs, RFC 5280), each checked
//! as signed by the certificate's issuer or by a responder it named.

use super::asn1::{self, INTEGER, Value, context};
use super::build::{oid, sequence, tlv};
use super::verify::{check_dates, check_math, issued, moment, name_of};
use super::x509::Certificate;
use crate::crypto::Hash;
use crate::document::Date;

const OCSP_BASIC: &str = "1.3.6.1.5.5.7.48.1.1";
const OCSP_SIGNING: &str = "1.3.6.1.5.5.7.3.9";

// The most responses or revoked certificates read from one answer.
const MAX_ENTRIES: usize = 1_000_000;

/// What is known of a certificate at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Revocation {
    /// An answer valid at that time says it wasn't revoked.
    Good,
    /// It was revoked then, since the date given.
    Revoked(Date),
    /// No answer says, for the reason given.
    Unknown(String),
}

/// An OCSP request (RFC 6960) asking about `certificate`, issued by `issuer`,
/// to be sent by HTTP POST with the type `application/ocsp-request`.
pub fn ocsp_request(certificate: &Certificate, issuer: &Certificate) -> Vec<u8> {
    let id = cert_id(certificate, issuer, Hash::Sha1);
    let request = sequence(&[&id]);
    let tbs = sequence(&[&sequence(&[&request])]);
    sequence(&[&tbs])
}

// The CertID of a certificate, with the hashes made with `hash`.
fn cert_id(certificate: &Certificate, issuer: &Certificate, hash: Hash) -> Vec<u8> {
    let name_hash = hash.digest(&[&issuer.subject_der]);
    let key_hash = hash.digest(&[&public_key_bits(issuer).unwrap_or_default()]);
    let algorithm = match hash {
        Hash::Sha1 => "1.3.14.3.2.26",
        Hash::Sha256 => "2.16.840.1.101.3.4.2.1",
        Hash::Sha384 => "2.16.840.1.101.3.4.2.2",
        Hash::Sha512 => "2.16.840.1.101.3.4.2.3",
    };
    sequence(&[
        &sequence(&[&oid(algorithm), &[0x05, 0x00]]),
        &tlv(0x04, &name_hash),
        &tlv(0x04, &key_hash),
        &certificate.serial_der,
    ])
}

// The bits of the key of a certificate, without the count of unused bits.
fn public_key_bits(certificate: &Certificate) -> Option<Vec<u8>> {
    let (info, _) = asn1::read(&certificate.public_key)?;
    Some(info.children().nth(1)?.content.get(1..)?.to_vec())
}

fn time_of(value: Option<Value<'_>>) -> Option<Date> {
    value.and_then(|v| v.time())
}

fn before(a: &Date, b: &Date) -> bool {
    moment(a) < moment(b)
}

/// What one answer says of a certificate, and when it holds.
#[derive(Debug, Clone)]
struct Answer {
    revoked: Option<Date>,
    this_update: Date,
    next_update: Option<Date>,
}

impl Answer {
    // What it says at `time`: a revocation since before, or that it was fine
    // if the answer is still current then or was given after it.
    fn at(&self, time: &Date) -> Option<Revocation> {
        if let Some(when) = self.revoked {
            return Some(if before(time, &when) {
                Revocation::Good
            } else {
                Revocation::Revoked(when)
            });
        }
        let current = match &self.next_update {
            Some(next) => !before(next, time),
            None => !before(&self.this_update, time),
        };
        current.then_some(Revocation::Good)
    }
}

// Reads an OCSP response about `certificate` and checks who signed it.
fn read_ocsp(
    response: &[u8],
    certificate: &Certificate,
    issuer: &Certificate,
) -> Result<Answer, String> {
    let damaged = || "an OCSP response can't be read".to_string();
    let (response, _) = asn1::read(response).ok_or_else(damaged)?;
    let mut parts = response.children();
    let status = parts.next().ok_or_else(damaged)?;
    if status.tag != 0x0A || status.content != [0] {
        return Err("the OCSP responder gave no answer".to_string());
    }
    let bytes = parts
        .next()
        .filter(|v| v.tag == context(0))
        .and_then(|v| v.children().next())
        .ok_or_else(damaged)?;
    let mut bytes = bytes.children();
    if bytes.next().and_then(|v| v.oid()).as_deref() != Some(OCSP_BASIC) {
        return Err("the OCSP response is of a kind that can't be read".to_string());
    }
    let basic = bytes.next().ok_or_else(damaged)?.octets();
    let (basic, _) = asn1::read(&basic).ok_or_else(damaged)?;
    let mut basic_parts = basic.children();
    let tbs = basic_parts.next().ok_or_else(damaged)?;
    let algorithm = basic_parts.next().ok_or_else(damaged)?;
    let signature = basic_parts
        .next()
        .and_then(|v| v.content.get(1..))
        .ok_or_else(damaged)?;
    let included: Vec<Certificate> = basic_parts
        .find(|v| v.tag == context(0))
        .and_then(|v| v.children().next())
        .map(|list| {
            list.children()
                .take(16)
                .filter_map(Certificate::from_value)
                .collect()
        })
        .unwrap_or_default();

    let mut fields = tbs.children().skip_while(|v| v.tag == context(0));
    let _responder = fields.next().ok_or_else(damaged)?;
    let produced = time_of(fields.next()).ok_or_else(damaged)?;
    let responses = fields.next().ok_or_else(damaged)?;

    // Signed by the issuer, or by a responder the issuer made for this.
    if check_math(algorithm.raw, &issuer.public_key, None, tbs.raw, signature).is_err() {
        let responder = included
            .iter()
            .find(|c| {
                issued(issuer, c)
                    && c.extensions
                        .purposes
                        .as_ref()
                        .is_some_and(|p| p.iter().any(|p| p == OCSP_SIGNING))
                    && check_math(algorithm.raw, &c.public_key, None, tbs.raw, signature).is_ok()
            })
            .ok_or("the OCSP response isn't signed by the issuer or its responder")?;
        check_dates(responder, produced).map_err(|e| format!("OCSP responder: {e}"))?;
    }

    for single in responses.children().take(MAX_ENTRIES) {
        let mut single = single.children();
        let Some(id) = single.next() else { continue };
        let Some(hash) = id
            .children()
            .next()
            .and_then(|a| a.children().next())
            .and_then(|o| o.oid())
            .and_then(|o| Hash::from_oid(&o))
        else {
            continue;
        };
        // The parameters of the hash may be null or left out: the parts are
        // compared, not the whole.
        let mut id_parts = id.children().skip(1);
        let key_bits = public_key_bits(issuer).unwrap_or_default();
        let same = id_parts
            .next()
            .is_some_and(|n| n.content == hash.digest(&[&issuer.subject_der]).as_slice())
            && id_parts
                .next()
                .is_some_and(|k| k.content == hash.digest(&[&key_bits]).as_slice())
            && id_parts
                .next()
                .is_some_and(|s| s.raw == certificate.serial_der.as_slice());
        if !same {
            continue;
        }
        let status = single.next().ok_or_else(damaged)?;
        let revoked = match status.tag {
            0x80 => None,
            0xA1 => Some(time_of(status.children().next()).ok_or_else(damaged)?),
            _ => return Err("the OCSP responder doesn't know the certificate".to_string()),
        };
        let this_update = time_of(single.next()).ok_or_else(damaged)?;
        let next_update = single
            .next()
            .filter(|v| v.tag == context(0))
            .and_then(|v| v.children().next())
            .and_then(|v| v.time());
        return Ok(Answer {
            revoked,
            this_update,
            next_update,
        });
    }
    Err("the OCSP response is about other certificates".to_string())
}

// Reads a CRL of `issuer` and what it says of `certificate`.
fn read_crl(crl: &[u8], certificate: &Certificate, issuer: &Certificate) -> Result<Answer, String> {
    let damaged = || "a CRL can't be read".to_string();
    let (list, _) = asn1::read(crl).ok_or_else(damaged)?;
    let mut parts = list.children();
    let tbs = parts.next().ok_or_else(damaged)?;
    let algorithm = parts.next().ok_or_else(damaged)?;
    let signature = parts
        .next()
        .and_then(|v| v.content.get(1..))
        .ok_or_else(damaged)?;
    let mut fields = tbs.children().skip_while(|v| v.tag == INTEGER);
    let _algorithm = fields.next().ok_or_else(damaged)?;
    let name = fields.next().ok_or_else(damaged)?;
    if name.raw != issuer.subject_der {
        return Err("the CRL is of another authority".to_string());
    }
    check_math(algorithm.raw, &issuer.public_key, None, tbs.raw, signature)
        .map_err(|_| "the CRL isn't signed by the issuer".to_string())?;
    let this_update = time_of(fields.next()).ok_or_else(damaged)?;
    let mut next_update = None;
    let mut revoked = None;
    for field in fields {
        match field.tag {
            0x17 | 0x18 => next_update = field.time(),
            asn1::SEQUENCE => {
                for entry in field.children().take(MAX_ENTRIES) {
                    let mut entry = entry.children();
                    if entry
                        .next()
                        .is_some_and(|serial| serial.raw == certificate.serial_der)
                    {
                        revoked = Some(time_of(entry.next()).ok_or_else(damaged)?);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(Answer {
        revoked,
        this_update,
        next_update,
    })
}

/// What `ocsps` and `crls` say of `certificate`, issued by `issuer`, at
/// `time`. An answer that can't be read, isn't signed by the issuer or its
/// responder, or isn't current is left aside.
pub fn revocation_status(
    certificate: &Certificate,
    issuer: &Certificate,
    ocsps: &[Vec<u8>],
    crls: &[Vec<u8>],
    time: Date,
) -> Revocation {
    let mut reasons: Vec<String> = Vec::new();
    let mut good = false;
    let answers = ocsps
        .iter()
        .map(|r| read_ocsp(r, certificate, issuer))
        .chain(crls.iter().map(|c| read_crl(c, certificate, issuer)));
    for answer in answers {
        match answer {
            Ok(answer) => match answer.at(&time) {
                Some(Revocation::Revoked(when)) => return Revocation::Revoked(when),
                Some(_) => good = true,
                None => reasons.push("the answers about it are too old".to_string()),
            },
            Err(reason) => {
                if !reason.contains("other") {
                    reasons.push(reason);
                }
            }
        }
    }
    if good {
        Revocation::Good
    } else if let Some(reason) = reasons.pop() {
        Revocation::Unknown(format!("for {}: {reason}", name_of(certificate)))
    } else {
        Revocation::Unknown(format!(
            "there is no answer about the certificate of {}",
            name_of(certificate)
        ))
    }
}
