#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::document::Date;
use ozaru_engine::signatures::{
    Certificate, read_signatures, read_validation_data, verify_signature_with,
};
use ozaru_engine::{Document, OpenOptions};

// Reads the input as a certificate, and as a PDF whose signatures are read and
// checked, with its validation data. It never panics.
fuzz_target!(|data: &[u8]| {
    let _ = Certificate::read(data);
    let options = OpenOptions {
        password: None,
        ..OpenOptions::default()
    };
    if let Ok(mut document) = Document::open_with(data, options)
        && !document.needs_password()
        && document.page_count() <= 16
    {
        let now = Date {
            year: 2027,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            utc_offset: Some(0),
        };
        let stored = read_validation_data(&mut document);
        for signature in read_signatures(&mut document).iter().take(4) {
            verify_signature_with(signature, data, &signature.certificates, now, &stored, true);
        }
    }
});
