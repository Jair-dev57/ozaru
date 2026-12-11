#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::base::Limits;
use ozaru_engine::standards::{PdfaLevel, check_pdfa, convert_to_pdfa};
use ozaru_engine::{Document, OpenOptions};

// Converts the input to PDF/A-1b and 3b. It never panics, the file written
// opens again, and its report is the check of that file.
fuzz_target!(|data: &[u8]| {
    let limits = Limits {
        max_decoded_length: 1024 * 1024,
        ..Limits::default()
    };
    let options = OpenOptions {
        limits,
        password: None,
    };
    for level in ["1b", "3b"] {
        let Ok(mut document) = Document::open_with(data, options) else {
            return;
        };
        if document.needs_password() {
            return;
        }
        let level = PdfaLevel::parse(level).unwrap();
        let Ok(conversion) = convert_to_pdfa(&mut document, level) else {
            continue;
        };
        let mut written = Document::open(&conversion.data).expect("the file written opens");
        let report = check_pdfa(&mut written, Some(level));
        assert_eq!(report.failures.len(), conversion.report.failures.len());
        assert_eq!(report.claimed.as_deref(), Some(level.to_string().as_str()));
    }
});
