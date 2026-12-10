#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::base::Limits;
use ozaru_engine::document::{TagElement, TagNode, read_tags};
use ozaru_engine::text::{element_text, tag_texts};
use ozaru_engine::{Document, OpenOptions};

// Reads the tags of the input (its structure tree) and the text of each
// element. Loops and deep trees are cut, never followed. It never panics.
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
    let Some(tags) = read_tags(&mut document) else {
        return;
    };
    let pages = document.pages().len();
    let texts = tag_texts(&mut document, &tags);
    let mut pending: Vec<&TagElement> = tags.roots.iter().collect();
    let mut seen = 0;
    while let Some(element) = pending.pop() {
        seen += 1;
        assert!(element.page.is_none_or(|page| page < pages));
        for node in &element.children {
            match node {
                TagNode::Element(child) => pending.push(child),
                TagNode::Content { page, .. } | TagNode::Object { page, .. } => {
                    assert!(page.is_none_or(|page| page < pages));
                }
            }
        }
        if seen < 64 {
            let _ = element_text(element, &texts);
        }
    }
});
