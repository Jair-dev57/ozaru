#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::base::Limits;
use ozaru_engine::text::{
    document_blocks_colored, document_trace, page_tree, text_between, text_in_rectangle,
};
use ozaru_engine::{Document, OpenOptions};

// Reads the text of the input as a tree of blocks, lines, spans and
// characters, as a trace of what the pages show, and the text in a rectangle
// and between two points. The characters of a span make up its text. It never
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
    let areas: Vec<_> = document.pages().iter().map(|p| p.crop_box()).collect();
    for (page, area) in document_blocks_colored(&mut document).iter().zip(&areas) {
        for block in page_tree(&page.blocks) {
            for line in &block.lines {
                for span in &line.spans {
                    let joined: String = span.chars.iter().map(|c| c.text.as_str()).collect();
                    assert_eq!(joined, span.text);
                }
            }
        }
        let _ = text_in_rectangle(&page.blocks, area);
        let corner = (area.left, area.bottom);
        let _ = text_between(&page.blocks, corner, (area.right, area.top));
    }
    for page in document_trace(&mut document) {
        for span in &page.spans {
            assert!(!span.chars.is_empty());
        }
    }
});
