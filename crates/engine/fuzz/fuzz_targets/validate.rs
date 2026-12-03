#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::validate::{Severity, validate};
use ozaru_engine::{Document, OpenOptions};

// Opens the input as a PDF and validates it: every object, stream, page,
// image and font is read. It never panics, and the report agrees with
// itself.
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
    let pages = document.page_count();
    let report = validate(&mut document);
    assert_eq!(report.pages, pages);
    assert_eq!(
        report.is_valid(),
        report
            .issues
            .iter()
            .all(|issue| issue.severity == Severity::Warning)
    );
    // Errors come first.
    let errors = report
        .issues
        .iter()
        .take_while(|issue| issue.severity == Severity::Error)
        .count();
    assert!(
        report.issues[errors..]
            .iter()
            .all(|issue| issue.severity == Severity::Warning)
    );
    for issue in &report.issues {
        assert!(issue.page.is_none_or(|page| page < pages));
        assert!(issue.offset.is_none_or(|offset| offset <= data.len()));
    }
});
