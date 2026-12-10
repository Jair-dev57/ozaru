#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::base::Limits;
use ozaru_engine::document::{TagElement, TagNode, read_tags};
use ozaru_engine::text::{element_text, tag_texts};
use ozaru_engine::writer::{Editor, TagChanges};
use ozaru_engine::{Document, OpenOptions};

// Reads the tags of the input (its structure tree) and the text of each
// element; then changes the first element, keeps the first page and joins the
// input to itself, which must save files that open with tags. Loops and deep
// trees are cut, never followed. It never panics.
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

    let first = tags.roots.first().and_then(|root| root.id);
    let page_count = document.page_count();
    let Ok(mut editor) = Editor::new(&mut document) else {
        return;
    };
    if let Some(first) = first {
        let changes = TagChanges {
            alt: Some(Some("alt".into())),
            title: Some(None),
            ..TagChanges::default()
        };
        let _ = editor.set_tag(first, &changes);
    }
    let _ = editor.set_language(Some("es"));
    if page_count > 0 && editor.select_pages(&[0]).is_err() {
        return;
    }
    if let Ok(saved) = editor.save() {
        let mut again = Document::open_with(&saved, options).expect("the file saved opens");
        let _ = read_tags(&mut again);
    }
    let Ok(mut other) = Document::open_with(data, options) else {
        return;
    };
    let Ok(mut base) = Document::open_with(data, options) else {
        return;
    };
    let Ok(mut editor) = Editor::new(&mut base) else {
        return;
    };
    let pages: Vec<usize> = (0..other.page_count().min(4)).collect();
    if editor.insert_pages(0, &mut other, &pages).is_err() {
        return;
    }
    if let Ok(saved) = editor.save() {
        let mut again = Document::open_with(&saved, options).expect("the file saved opens");
        let _ = read_tags(&mut again);
    }
});
