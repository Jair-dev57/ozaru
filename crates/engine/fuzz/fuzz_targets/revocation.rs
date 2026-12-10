#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::crypto::Hash;
use ozaru_engine::document::Date;
use ozaru_engine::signatures::{
    Certificate, read_key_file, read_timestamp_response, revocation_status, timestamp_request,
};
use std::sync::LazyLock;

// The certificate of rsa.p12, and the authority's, whose revocation the input
// answers about.
static PAIR: LazyLock<(Certificate, Certificate)> = LazyLock::new(|| {
    let read = |pem: &[u8]| {
        let file = read_key_file(pem, None).unwrap();
        Certificate::read(&file.certificates[0]).unwrap()
    };
    (
        read(include_bytes!("../../tests/files/signatures/keys/rsa.pem")),
        read(include_bytes!("../../tests/files/signatures/keys/ca.pem")),
    )
});

// Reads the input as an OCSP response, as a CRL and as the answer of a time
// stamp authority. It never panics.
fuzz_target!(|data: &[u8]| {
    let (certificate, issuer) = &*PAIR;
    let now = Date {
        year: 2027,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
        utc_offset: Some(0),
    };
    let answers = [data.to_vec()];
    let _ = revocation_status(certificate, issuer, &answers, &[], now);
    let _ = revocation_status(certificate, issuer, &[], &answers, now);
    let _ = timestamp_request(Hash::Sha256, data, &[0; 8]);
    let _ = read_timestamp_response(data, &[b"signed"], &[0; 8]);
});
