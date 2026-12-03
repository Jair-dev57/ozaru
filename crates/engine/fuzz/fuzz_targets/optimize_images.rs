#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::writer::{Editor, ImageOptions};
use ozaru_engine::{Document, OpenOptions};

// Opens the input as a PDF, writes its images again without loss, with fewer
// pixels and as JPEG, and saves it: the result must be a PDF the engine reads
// again with as many pages. It never panics.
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
    let images = ImageOptions {
        max_dpi: Some(50.0),
        jpeg_quality: Some(60),
        lossless: true,
    };
    if editor.optimize_images(&images).is_err() {
        return;
    }
    if let Ok(saved) = editor.save() {
        let reopened = Document::open(&saved).expect("a saved document opens");
        assert_eq!(reopened.page_count(), count);
    }
});
