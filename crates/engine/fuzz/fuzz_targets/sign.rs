#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::crypto::Hash;
use ozaru_engine::document::Date;
use ozaru_engine::signatures::{read_key_file, read_signatures, verify_signature};
use ozaru_engine::writer::{SignatureOptions, sign_document};
use ozaru_engine::{Document, OpenOptions};

const KEY: &[u8] = include_bytes!("../../tests/files/signatures/keys/p384-with-chain.pem");

// Signs the input as a PDF with a test key. It never panics, and a file it
// signs has a last signature that is intact and covers it all.
fuzz_target!(|data: &[u8]| {
    let options = OpenOptions {
        password: None,
        ..OpenOptions::default()
    };
    let Ok(mut document) = Document::open_with(data, options) else {
        return;
    };
    if document.needs_password() || document.page_count() > 16 {
        return;
    }
    let read = read_key_file(KEY, None).expect("the test key");
    let key = read.key.expect("a key");
    let now = Date {
        year: 2027,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
        utc_offset: Some(0),
    };
    let mut sign = SignatureOptions::new(now);
    sign.hash = Hash::Sha384;
    if data.len() % 2 == 0 {
        sign.rect = Some([10.0, 10.0, 200.0, 60.0]);
        sign.reason = Some("Fuzz (é)".into());
    }
    if data.len() % 3 == 0 {
        sign.pades = true;
    }
    let Ok(signed) = sign_document(&mut document, &read.certificates, &sign, &mut |bytes| {
        key.sign(Hash::Sha384, bytes, &[1; 8]).ok_or_else(String::new)
    }) else {
        return;
    };
    let mut again = Document::open(&signed).expect("a signed file opens");
    let found = read_signatures(&mut again);
    let last = found.iter().find(|s| s.covers_whole_file).expect("a signature of it all");
    let check = verify_signature(last, &signed, &[], now);
    assert!(check.intact, "{:?}", check.problems);
});
