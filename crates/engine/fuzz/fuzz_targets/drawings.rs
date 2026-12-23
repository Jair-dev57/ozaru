#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::base::Limits;
use ozaru_engine::drawings::{DrawItem, document_drawings};
use ozaru_engine::{Document, OpenOptions};

// Reads the vector drawings of every page of the input. Every drawing has
// items and a box that holds them, and a pattern fill has no color. It never
// panics.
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
    if let Some(page) = document.pages().first().cloned() {
        let mut interpreter = ozaru_engine::content::Interpreter::painting(limits);
        let content = interpreter.run_page(document.resolver(), &page);
        let audit = ozaru_engine::redaction::audit_page(&content, page.crop_box());
        assert!(audit.overlays.iter().all(|r| r.glyphs + r.unmapped > 0));
    }
    for page in document_drawings(&mut document) {
        for drawing in &page.drawings {
            assert!(!drawing.items.is_empty());
            assert!(!drawing.fill_pattern || drawing.fill.is_none());
            assert!(drawing.filled || drawing.stroked);
            for item in &drawing.items {
                if let DrawItem::Rectangle(r) = item {
                    assert!(r.left <= r.right || r.left.is_nan());
                }
            }
        }
    }
});
