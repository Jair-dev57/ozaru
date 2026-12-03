#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::text::document_text;
use ozaru_engine::writer::{Editor, SaveOptions};
use ozaru_engine::{Document, OpenOptions};

// Opens the input as a PDF and saves it as it is, then with its content
// cleaned and as small as it can be; both must be PDFs the engine reads again,
// with as many pages and the same text. It never panics.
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
    let count = document.page_count();
    let Ok(mut editor) = Editor::new(&mut document) else {
        return;
    };
    let Ok(plain) = editor.save() else {
        return;
    };
    if editor.clean_content().is_err() {
        return;
    }
    let Ok((small, _)) = editor.save_with_options(&SaveOptions::smallest()) else {
        return;
    };
    let text = |file: &[u8]| {
        let mut reopened = Document::open(file).expect("a saved document opens");
        assert_eq!(reopened.page_count(), count);
        document_text(&mut reopened)
            .into_iter()
            .map(|page| page.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(text(&plain), text(&small));
});
