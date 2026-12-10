#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::base::Limits;
use ozaru_engine::content::Interpreter;
use ozaru_engine::document::read_layers;
use ozaru_engine::writer::Editor;
use ozaru_engine::{Document, OpenOptions};

// Reads the layers of the input and runs its first pages following them; then
// switches every layer and saves. The file saved must open with every layer
// switched. It never panics.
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
    let catalog = document.catalog().dictionary().clone();
    let layers = read_layers(document.resolver(), &catalog);
    let pages: Vec<_> = document.pages().iter().take(4).cloned().collect();
    let mut interpreter = Interpreter::new(limits).following_layers();
    for page in &pages {
        interpreter.run_page(document.resolver(), page);
    }
    if layers.is_empty() {
        return;
    }
    let switched: Vec<_> = layers.iter().map(|l| (l.id, !l.visible)).collect();
    let Ok(mut editor) = Editor::new(&mut document) else {
        return;
    };
    if editor.set_layers(&switched).is_err() {
        return;
    }
    let Ok(saved) = editor.save_incremental() else {
        return;
    };
    let mut again = Document::open_with(&saved, options).expect("the file saved opens");
    let catalog = again.catalog().dictionary().clone();
    let now = read_layers(again.resolver(), &catalog);
    // A group listed twice gets one state: compare by id.
    for layer in &now {
        let before = layers.iter().find(|l| l.id == layer.id).unwrap();
        let wanted = switched.iter().rev().find(|(id, _)| *id == layer.id).unwrap().1;
        assert_eq!(layer.visible, wanted, "{before:?} became {layer:?}");
    }
});
