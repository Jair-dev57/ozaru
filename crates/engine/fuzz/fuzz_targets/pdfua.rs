#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::base::Limits;
use ozaru_engine::standards::check_pdfua;
use ozaru_engine::{Document, OpenOptions};

// Checks the input against PDF/UA-1. It never panics, and a failure is never
// counted twice.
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
    let report = check_pdfua(&mut document);
    let mut seen = std::collections::HashSet::new();
    for failure in &report.failures {
        assert!(failure.count >= 1);
        assert!(!failure.clause.is_empty(), "{}", failure.rule);
        assert!(seen.insert((failure.rule, failure.message.clone())));
    }
});
