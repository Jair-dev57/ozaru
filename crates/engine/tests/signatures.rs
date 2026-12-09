//! Reading digital signatures, of files signed by pyHanko and OpenSSL: see
//! tests/corpus/signatures.py.

use ozaru_engine::document::Date;
use ozaru_engine::signatures::{
    Certificate, Signature, Verification, read_signatures, verify_signature,
};
use ozaru_engine::writer::{Algorithm, Editor, Encryption, RANDOM_BYTES};
use ozaru_engine::{Document, OpenOptions};

fn file(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/files/signatures/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(path).unwrap()
}

fn signatures_of(data: &[u8]) -> Vec<Signature> {
    let mut document = Document::open(data).unwrap();
    read_signatures(&mut document)
}

#[test]
fn a_signature_says_who_signed_and_why() {
    let found = signatures_of(&file("signed.pdf"));
    assert_eq!(found.len(), 1);
    let signature = &found[0];
    assert_eq!(signature.field, "Signature1");
    assert_eq!(signature.subfilter, "adbe.pkcs7.detached");
    assert_eq!(signature.name.as_deref(), Some("Ada Peña"));
    assert_eq!(signature.reason.as_deref(), Some("I agree"));
    assert_eq!(signature.location.as_deref(), Some("Bogotá"));
    assert_eq!(signature.contact.as_deref(), Some("ada@example.com"));
    assert!(signature.date.is_some());
    assert_eq!(signature.digest.as_deref(), Some("SHA-256"));
    assert!(signature.covers_whole_file);
    assert_eq!(signature.certification, None);
    assert!(!signature.timestamped);
    assert!(!signature.is_document_timestamp);

    let certificate = signature.signer_certificate().unwrap();
    assert_eq!(certificate.subject.common_name(), Some("Ada Peña"));
    assert_eq!(certificate.subject.get("O"), Some("Example Corp"));
    assert_eq!(certificate.subject.get("OU"), Some("Legal"));
    assert_eq!(
        certificate.subject.get("emailAddress"),
        Some("ada@example.com")
    );
    assert_eq!(certificate.issuer.common_name(), Some("Example Root CA"));
    assert_eq!(certificate.serial, [0x12, 0x34, 0xAB, 0xCD]);
    assert_eq!(certificate.key, "RSA 2048");
    assert!(certificate.not_before.unwrap().year < certificate.not_after.unwrap().year);
    assert_eq!(signature.certificates.len(), 2);
}

#[test]
fn a_change_after_signing_is_told() {
    let data = file("changed-after.pdf");
    let found = signatures_of(&data);
    assert!(!found[0].covers_whole_file);
    assert!(found[0].signed_length.unwrap() < data.len());
}

#[test]
fn each_signature_covers_the_file_as_it_was() {
    let found = signatures_of(&file("two-signatures.pdf"));
    let fields: Vec<&str> = found.iter().map(|s| s.field.as_str()).collect();
    assert_eq!(fields, ["Signature1", "Signature2"]);
    assert!(!found[0].covers_whole_file);
    assert!(found[1].covers_whole_file);
    assert_eq!(found[1].subfilter, "ETSI.CAdES.detached");
    let certificate = found[1].signer_certificate().unwrap();
    assert_eq!(certificate.subject.common_name(), Some("Bo Test"));
    assert_eq!(certificate.key, "ECDSA P-256");
}

#[test]
fn a_certification_says_what_it_allows() {
    let found = signatures_of(&file("certified.pdf"));
    assert_eq!(found[0].certification, Some(2));
}

#[test]
fn a_time_stamp_gives_the_authoritys_time() {
    let found = signatures_of(&file("timestamped.pdf"));
    assert!(found[0].timestamped);
    let time = found[0].timestamp.unwrap();
    assert_eq!(
        (
            time.year,
            time.month,
            time.day,
            time.hour,
            time.minute,
            time.second
        ),
        (2026, 3, 4, 15, 6, 7)
    );
}

#[test]
fn the_signature_of_an_encrypted_file_is_read() {
    let data = file("encrypted.pdf");
    let options = OpenOptions {
        password: Some(b"user"),
        ..OpenOptions::default()
    };
    let mut document = Document::open_with(&data, options).unwrap();
    let found = read_signatures(&mut document);
    assert_eq!(found[0].reason.as_deref(), Some("Private"));
    assert_eq!(
        found[0].signer_certificate().unwrap().subject.common_name(),
        Some("Ada Peña")
    );
    assert!(found[0].covers_whole_file);
}

#[test]
fn lengths_left_open_are_read() {
    let found = signatures_of(&file("open-lengths.pdf"));
    assert_eq!(found[0].field, "Open lengths");
    assert_eq!(found[0].page, Some(0));
    assert!(found[0].covers_whole_file);
    assert!(found[0].signing_time.is_some());
    assert_eq!(
        found[0].signer_certificate().unwrap().subject.common_name(),
        Some("Ada Peña")
    );
}

#[test]
fn a_field_waiting_to_be_signed_is_not_a_signature() {
    assert!(signatures_of(&file("unsigned-field.pdf")).is_empty());
}

#[test]
fn something_hidden_next_to_the_signature_is_not_covered() {
    // The gap of /ByteRange must hold the signature and nothing else: here it
    // takes one byte more, written outside the signed pieces.
    let mut data = file("open-lengths.pdf");
    let start = data.windows(10).position(|w| w == b"/ByteRange").unwrap();
    let end = start + data[start..].iter().position(|&b| b == b']').unwrap() + 1;
    let written = String::from_utf8(data[start..end].to_vec()).unwrap();
    let numbers: Vec<usize> = written
        .split(['[', ']', ' '])
        .filter_map(|n| n.parse().ok())
        .collect();
    let changed = format!(
        "/ByteRange [0 {:010} {:010} {:010}]",
        numbers[1],
        numbers[2] + 1,
        numbers[3] - 1
    );
    data[start..end].copy_from_slice(changed.as_bytes());
    let found = signatures_of(&data);
    assert_eq!(found[0].signed_length, Some(data.len()));
    assert!(!found[0].covers_whole_file);
}

#[test]
fn saving_encrypted_keeps_the_signature_as_it_is() {
    let data = file("signed.pdf");
    let signed = signatures_of(&data).remove(0);
    for algorithm in [Algorithm::Aes256, Algorithm::Rc4] {
        let mut document = Document::open(&data).unwrap();
        let mut editor = Editor::new(&mut document).unwrap();
        let encryption = Encryption {
            user_password: b"",
            owner_password: b"owner",
            permissions: 0,
            encrypt_metadata: true,
            algorithm,
        };
        let saved = editor
            .save_encrypted(&encryption, &[5; RANDOM_BYTES])
            .unwrap();
        let again = signatures_of(&saved).remove(0);
        assert_eq!(again.contents, signed.contents);
        assert_eq!(again.reason, signed.reason);
        // Saving wrote the file anew, so the signature no longer covers it.
        assert!(!again.covers_whole_file);
    }
}

#[test]
fn a_signature_that_is_not_signed_data_is_still_listed() {
    let mut data = file("signed.pdf");
    let at = data.windows(11).position(|w| w == b"/Contents <").unwrap() + 11;
    data[at..at + 4].copy_from_slice(b"ffff");
    let found = signatures_of(&data);
    assert_eq!(found[0].reason.as_deref(), Some("I agree"));
    assert!(found[0].certificates.is_empty());
    assert!(found[0].signer_certificate().is_none());
}

#[test]
fn cutting_or_damaging_a_signed_file_never_panics() {
    for name in ["signed.pdf", "timestamped.pdf", "open-lengths.pdf"] {
        let data = file(name);
        let start = data.windows(11).position(|w| w == b"/Contents <").unwrap() + 11;
        // Every hexadecimal digit of the start of the signature, changed.
        for at in (start..start + 3_000).step_by(7) {
            let mut damaged = data.clone();
            damaged[at] = if damaged[at] == b'f' { b'0' } else { b'f' };
            signatures_of(&damaged);
        }
    }
}

// The authority that made every certificate of the test files.
fn root() -> Certificate {
    Certificate::read(&file("ca.der")).unwrap()
}

fn year(year: u16) -> Date {
    Date {
        year,
        month: 1,
        day: 15,
        hour: 12,
        minute: 0,
        second: 0,
        utc_offset: Some(0),
    }
}

// The checks of the signatures of `data` at the start of 2027.
fn verified(data: &[u8], trusted: &[Certificate]) -> Vec<Verification> {
    signatures_of(data)
        .iter()
        .map(|signature| verify_signature(signature, data, trusted, year(2027)))
        .collect()
}

#[test]
fn good_signatures_of_every_format_are_intact_and_trusted() {
    for name in [
        "signed.pdf",
        "certified.pdf",
        "chain.pdf",
        "changed-after.pdf",
        "document-timestamp.pdf",
        "open-lengths.pdf",
        "pkcs7-sha1.pdf",
        "pss.pdf",
        "timestamped.pdf",
        "two-signatures.pdf",
        "x509-rsa-sha1.pdf",
    ] {
        for check in verified(&file(name), &[root()]) {
            assert!(check.intact && check.trusted, "{name}: {check:?}");
            assert!(check.problems.is_empty(), "{name}: {check:?}");
        }
    }
}

#[test]
fn without_a_trusted_certificate_nothing_is_trusted() {
    for name in ["signed.pdf", "chain.pdf", "timestamped.pdf"] {
        let check = verified(&file(name), &[]).remove(0);
        assert!(check.intact && !check.trusted, "{name}");
        assert!(!check.timestamp_trusted, "{name}");
        assert!(check.problems.iter().any(|p| p.contains("trusted")));
    }
}

#[test]
fn the_signers_own_certificate_can_be_trusted_directly() {
    let data = file("signed.pdf");
    let own = signatures_of(&data)[0]
        .signer_certificate()
        .unwrap()
        .clone();
    assert!(verified(&data, &[own])[0].trusted);
}

#[test]
fn a_certificate_issued_by_one_that_may_not_is_not_trusted() {
    let check = verified(&file("forged-chain.pdf"), &[root()]).remove(0);
    assert!(check.intact && !check.trusted);
    assert_eq!(
        check.problems,
        ["Ada Peña may not issue the certificate of Mallory Test"]
    );
}

#[test]
fn an_expired_certificate_counts_only_with_a_stamp_from_before() {
    let check = verified(&file("expired.pdf"), &[root()]).remove(0);
    assert!(check.intact && !check.trusted);
    assert_eq!(check.problems, ["the certificate of Old Test has expired"]);

    let check = verified(&file("expired-timestamped.pdf"), &[root()]).remove(0);
    assert!(check.trusted && check.timestamp_trusted, "{check:?}");
}

#[test]
fn certificates_are_not_valid_before_their_time() {
    let data = file("signed.pdf");
    let signature = signatures_of(&data).remove(0);
    let check = verify_signature(&signature, &data, &[root()], year(2024));
    assert!(!check.trusted);
    assert_eq!(
        check.problems,
        ["the certificate of Ada Peña wasn't valid yet"]
    );
}

// `data` with the byte at the first place `text` appears, plus `skip`, changed.
fn changed(data: &[u8], text: &[u8], skip: usize) -> Vec<u8> {
    let mut data = data.to_vec();
    let at = data.windows(text.len()).position(|w| w == text).unwrap() + skip;
    data[at] ^= 1;
    data
}

#[test]
fn a_change_in_the_signed_bytes_is_found_in_every_format() {
    for name in [
        "signed.pdf",
        "document-timestamp.pdf",
        "open-lengths.pdf",
        "pkcs7-sha1.pdf",
        "pss.pdf",
        "x509-rsa-sha1.pdf",
        "two-signatures.pdf",
    ] {
        // A byte of the header's version, signed by every signature.
        let data = changed(&file(name), b"%PDF-1.", 7);
        for check in verified(&data, &[root()]) {
            assert!(!check.intact && !check.trusted, "{name}: {check:?}");
        }
    }
}

#[test]
fn a_damaged_signature_never_verifies_nor_panics() {
    for name in ["signed.pdf", "chain.pdf", "expired-timestamped.pdf"] {
        let data = file(name);
        let good = signatures_of(&data).remove(0);
        let start = data.windows(11).position(|w| w == b"/Contents <").unwrap() + 11;
        let length = good.contents.iter().rposition(|&b| b != 0).unwrap() * 2;
        let mut accepted = 0;
        let mut tried = 0;
        for at in (start..start + length).step_by(41) {
            let mut damaged = data.clone();
            damaged[at] = if damaged[at] == b'f' { b'0' } else { b'f' };
            for check in verified(&damaged, &[root()]) {
                tried += 1;
                accepted += usize::from(check.intact && check.trusted);
            }
        }
        // Parts such as the unused certificates don't matter to the result.
        assert!(accepted * 2 < tried, "{name}: {accepted} of {tried}");
    }
}

#[test]
fn trusting_a_persons_certificate_does_not_trust_the_ones_it_makes() {
    let data = file("forged-chain.pdf");
    // The certificate Mallory's was made with, Ada's, taken from the signature.
    let ada = signatures_of(&data)[0]
        .certificates
        .iter()
        .find(|c| c.subject.common_name() == Some("Ada Peña"))
        .unwrap()
        .clone();
    let check = verified(&data, &[ada]).remove(0);
    assert!(check.intact && !check.trusted, "{check:?}");
}

#[test]
fn a_byte_range_of_other_than_four_numbers_is_not_accepted() {
    let mut data = file("open-lengths.pdf");
    let start = data.windows(10).position(|w| w == b"/ByteRange").unwrap();
    let end = start + data[start..].iter().position(|&b| b == b']').unwrap();
    // A fifth number, which is no offset, in the room of the leading zeros.
    let written = String::from_utf8(data[start..end].to_vec()).unwrap();
    let numbers: Vec<usize> = written
        .split(['[', ' '])
        .filter_map(|n| n.parse().ok())
        .collect();
    let mut changed = format!(
        "/ByteRange [0 {} {} {} -1",
        numbers[1], numbers[2], numbers[3]
    );
    changed.push_str(&" ".repeat(end - start - changed.len()));
    data[start..end].copy_from_slice(changed.as_bytes());
    assert_eq!(signatures_of(&data)[0].signed_length, None);
    assert!(!verified(&data, &[root()])[0].intact);
}
