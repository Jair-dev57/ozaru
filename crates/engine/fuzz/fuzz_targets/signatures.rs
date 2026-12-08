#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::signatures::{Certificate, read_signatures};
use ozaru_engine::{Document, OpenOptions};

// Reads the input as a certificate, and as a PDF whose signatures are read. It
// never panics.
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
        read_signatures(&mut document);
    }
});
