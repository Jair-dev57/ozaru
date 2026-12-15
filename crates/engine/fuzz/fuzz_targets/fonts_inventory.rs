#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::base::Limits;
use ozaru_engine::fonts::document_fonts;
use ozaru_engine::{Document, OpenOptions};

// Lists the fonts of the input and reads each embedded font file. The pages
// of a font exist, and a font with a file is embedded. Forms and patterns
// that hold themselves are followed once. It never panics.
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
    let pages = document.pages().len();
    for font in document_fonts(&mut document).iter().take(64) {
        assert!(font.pages.iter().all(|&page| page < pages));
        assert_eq!(font.embedded, font.file.is_some());
        if font.embedded {
            let _ = font.read_file(&mut document);
        }
    }
});
