//! Asking a time stamping authority for a stamp (RFC 3161): the request, and
//! the reading of its answer, which must stamp what was asked.

use super::asn1::{self, INTEGER};
use super::build::{integer, oid, sequence, tlv};
use super::cms;
use super::verify::{check_signer, imprint_matches, stamp_content};
use crate::crypto::Hash;

fn hash_oid(hash: Hash) -> &'static str {
    match hash {
        Hash::Sha1 => "1.3.14.3.2.26",
        Hash::Sha256 => "2.16.840.1.101.3.4.2.1",
        Hash::Sha384 => "2.16.840.1.101.3.4.2.2",
        Hash::Sha512 => "2.16.840.1.101.3.4.2.3",
    }
}

/// A request for a stamp of `digest`, made with `hash`, with a number used
/// once, to be sent by HTTP POST with the type `application/timestamp-query`.
/// It asks for the authority's certificate in the answer.
pub fn timestamp_request(hash: Hash, digest: &[u8], nonce: &[u8]) -> Vec<u8> {
    let imprint = sequence(&[
        &sequence(&[&oid(hash_oid(hash)), &[0x05, 0x00]]),
        &tlv(0x04, digest),
    ]);
    sequence(&[
        &integer(&[1]),
        &imprint,
        &integer(nonce),
        &[0x01, 0x01, 0xFF],
    ])
}

/// The time stamp token of an authority's answer, which must be granted, stamp
/// the bytes whose digest was asked for, with `nonce`, and be signed by the
/// certificate it carries. Whether that certificate is trusted is checked when
/// the signature is verified.
pub fn read_timestamp_response(
    response: &[u8],
    pieces: &[&[u8]],
    nonce: &[u8],
) -> Result<Vec<u8>, String> {
    let damaged = || "the answer of the time stamping authority can't be read".to_string();
    let (response, _) = asn1::read(response).ok_or_else(damaged)?;
    let mut parts = response.children();
    let status = parts.next().ok_or_else(damaged)?;
    let code = status
        .children()
        .next()
        .filter(|v| v.tag == INTEGER)
        .ok_or_else(damaged)?;
    if !matches!(code.content, [0] | [1]) {
        let text: Vec<String> = status
            .children()
            .nth(1)
            .iter()
            .flat_map(|v| v.children())
            .filter_map(|v| v.text())
            .collect();
        return Err(format!(
            "the time stamping authority refused: {}",
            if text.is_empty() {
                "no reason given".to_string()
            } else {
                text.join(" ")
            }
        ));
    }
    let token = parts.next().ok_or_else(damaged)?.raw.to_vec();
    let signed = cms::read(&token).ok_or_else(damaged)?;
    let content = stamp_content(&signed)?;
    if !imprint_matches(content, pieces)? {
        return Err("the time stamp is of other data".to_string());
    }
    let (info, _) = asn1::read(content).ok_or_else(damaged)?;
    let given = info
        .children()
        .skip(5)
        .find(|v| v.tag == INTEGER)
        .map(|v| v.content.to_vec());
    let strip = |b: &[u8]| -> Vec<u8> {
        let start = b.iter().position(|&x| x != 0).unwrap_or(b.len());
        b[start..].to_vec()
    };
    if given.as_deref().map(strip) != Some(strip(nonce)) {
        return Err("the time stamp doesn't answer this request".to_string());
    }
    let hash =
        Hash::from_oid(&signed.digest_oid).ok_or("its hash isn't one that can be checked")?;
    check_signer(&signed, hash, &hash.digest(&[content]))?;
    Ok(token)
}
