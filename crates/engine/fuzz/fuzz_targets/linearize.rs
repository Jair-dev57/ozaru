#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::writer::{Editor, SaveOptions};
use ozaru_engine::{Document, OpenOptions};

// Opens the input as a PDF and saves it linearized: the result must be a PDF
// the engine reads again with as many pages, no worse than the file saved as
// usual, and the length its linearization dictionary gives. It never panics.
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
    let Ok((plain, _)) = editor.save_with_options(&SaveOptions::default()) else {
        return;
    };
    let options = SaveOptions {
        linearize: true,
        ..SaveOptions::default()
    };
    if let Ok((saved, report)) = editor.save_with_options(&options) {
        let reopened = Document::open(&saved).expect("a saved document opens");
        assert_eq!(reopened.page_count(), count);
        if report.linearized {
            // Nothing is read worse than in the file saved as usual.
            let usual = Document::open(&plain).expect("a saved document opens");
            let kinds: Vec<_> = usual.diagnostics().iter().map(|d| d.kind()).collect();
            for diagnostic in reopened.diagnostics().iter() {
                assert!(
                    kinds.contains(&diagnostic.kind()),
                    "{:?}",
                    diagnostic.kind()
                );
            }
            let length = format!("/L {}", saved.len());
            assert!(
                saved[..saved.len().min(1024)]
                    .windows(length.len())
                    .any(|window| window == length.as_bytes())
            );
        }
    }
});
