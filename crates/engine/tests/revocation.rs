//! Whether certificates were revoked, from the OCSP responses and the CRL that
//! OpenSSL made: see tests/corpus/keys.py.

use ozaru_engine::document::Date;
use ozaru_engine::signatures::{
    Certificate, Revocation, ocsp_request, read_key_file, revocation_status,
};

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/files/signatures/keys/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn certificate(name: &str) -> Certificate {
    Certificate::read(&read_key_file(&file(name), None).unwrap().certificates[0]).unwrap()
}

fn day(year: u16, month: u8) -> Date {
    Date {
        year,
        month,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
        utc_offset: Some(0),
    }
}

#[test]
fn certificates_say_where_to_ask() {
    let signer = certificate("rsa.pem");
    assert_eq!(signer.ocsp_urls(), ["http://127.0.0.1:47321/ocsp"]);
    assert_eq!(signer.crl_urls(), ["http://127.0.0.1:47321/ca.crl"]);
    assert!(certificate("ca.pem").is_self_issued());
    assert!(!signer.is_self_issued());
}

#[test]
fn the_ocsp_request_is_the_one_openssl_makes() {
    let request = ocsp_request(&certificate("rsa.pem"), &certificate("ca.pem"));
    assert_eq!(request, file("rsa.ocsp-request"));
}

#[test]
fn ocsp_and_crl_tell_a_revoked_certificate() {
    let ca = certificate("ca.pem");
    let good = certificate("rsa.pem");
    let revoked = certificate("revoked.pem");
    let ocsp = [file("rsa.ocsp"), file("revoked.ocsp")];
    let crl = [file("ca.crl")];
    let later = day(2030, 1);
    for (ocsps, crls) in [(&ocsp[..], &[][..]), (&[][..], &crl[..])] {
        assert_eq!(
            revocation_status(&good, &ca, ocsps, crls, later),
            Revocation::Good
        );
        assert_eq!(
            revocation_status(&revoked, &ca, ocsps, crls, later),
            Revocation::Revoked(day(2026, 1))
        );
        // Before its revocation it was good.
        assert_eq!(
            revocation_status(&revoked, &ca, ocsps, crls, day(2025, 6)),
            Revocation::Good
        );
    }
    // After the answers stop being current, nothing is known.
    assert!(matches!(
        revocation_status(&good, &ca, &ocsp, &crl, day(2040, 1)),
        Revocation::Unknown(_)
    ));
    // Answers from another issuer, or none, say nothing.
    let other = certificate("p256.pem");
    assert!(matches!(
        revocation_status(&good, &other, &ocsp, &crl, later),
        Revocation::Unknown(_)
    ));
    assert!(matches!(
        revocation_status(&good, &ca, &[], &[], later),
        Revocation::Unknown(_)
    ));
}

#[test]
fn changed_answers_are_left_aside() {
    let ca = certificate("ca.pem");
    let revoked = certificate("revoked.pem");
    for name in ["revoked.ocsp", "ca.crl"] {
        let data = file(name);
        // A change anywhere breaks the signature or the reading, so nothing
        // claims the certificate is good.
        for at in (0..data.len()).step_by(7) {
            let mut changed = data.clone();
            changed[at] ^= 0x10;
            let (ocsps, crls) = if name.ends_with("ocsp") {
                (vec![changed], vec![])
            } else {
                (vec![], vec![changed])
            };
            let status = revocation_status(&revoked, &ca, &ocsps, &crls, day(2030, 1));
            assert_ne!(status, Revocation::Good, "{name} changed at {at}");
        }
    }
}
