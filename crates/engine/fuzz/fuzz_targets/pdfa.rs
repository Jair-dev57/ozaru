#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::base::Limits;
use ozaru_engine::standards::{PdfaLevel, check_pdfa};
use ozaru_engine::{Document, OpenOptions};

// Checks the input against PDF/A, at the level it claims and at 1b and 3a,
// which ask the most of fonts and tags. It never panics, and a failure is
// never counted twice.
fuzz_target!(|data: &[u8]| {
    let limits = Limits {
        max_decoded_length: 1024 * 1024,
        ..Limits::default()
    };
    let options = OpenOptions {
        limits,
        password: None,
    };
    let Ok(mut document) = Document::open_with(data, options) else {
        return;
    };
    if document.needs_password() {
        return;
    }
    for level in [None, PdfaLevel::parse("1b"), PdfaLevel::parse("3a")] {
        let report = check_pdfa(&mut document, level);
        let mut seen = std::collections::HashSet::new();
        for failure in &report.failures {
            assert!(failure.count >= 1);
            assert!(seen.insert((failure.rule, failure.message.clone())));
        }
    }
});
