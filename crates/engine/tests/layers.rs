//! Optional content: layers read, followed when text is extracted and pages
//! drawn, and shown or hidden by the editor. `files/layers/layers.pdf` is made
//! by `corpus/layers.py`; Poppler agrees with what is hidden.

use ozaru_engine::Document;
use ozaru_engine::content::Interpreter;
use ozaru_engine::document::{Visibility, read_layers, set_visibility};
use ozaru_engine::render::{RenderOptions, render_page};
use ozaru_engine::text::document_text;
use ozaru_engine::writer::Editor;

fn file() -> Vec<u8> {
    std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/files/layers/layers.pdf"
    ))
    .unwrap()
}

fn text_of(data: &[u8]) -> String {
    let mut document = Document::open(data).unwrap();
    document_text(&mut document).remove(0).text
}

fn shown(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect()
}

#[test]
fn the_layers_are_read() {
    let data = file();
    let mut document = Document::open(&data).unwrap();
    let catalog = document.catalog().dictionary().clone();
    let layers = read_layers(document.resolver(), &catalog);
    let names: Vec<&str> = layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Layer one", "Layer two", "Design"]);
    assert_eq!(
        layers.iter().map(|l| l.visible).collect::<Vec<_>>(),
        [true, false, false]
    );
    assert_eq!(
        layers.iter().map(|l| l.locked).collect::<Vec<_>>(),
        [true, false, false]
    );
    assert_eq!(layers[2].intents, ["Design"]);
    assert_eq!(layers[0].intents, ["View"]);
}

#[test]
fn hidden_text_isnt_extracted() {
    let text = text_of(&file());
    assert!(!text.contains("HIDDEN"), "{text}");
    assert_eq!(
        shown(&text),
        [
            "shown always",
            "shown layer one",
            "shown any of one and two",
            "shown not two",
            "shown after the hidden one",
            "shown end",
        ]
    );
}

#[test]
fn hidden_content_isnt_drawn() {
    let data = file();
    let mut document = Document::open(&data).unwrap();
    let page = document.page(0).unwrap().clone();
    let limits = document.limits();
    let pixmap = render_page(
        document.resolver(),
        &page,
        &RenderOptions::default(),
        limits,
    )
    .unwrap();
    let at = |x: usize, y: f64| pixmap.pixel(x, (792.0 - y) as usize).unwrap();
    // The red square of the hidden layer, its annotation, and the green one.
    assert_eq!(at(350, 350.0)[..3], [255, 255, 255]);
    assert_eq!(at(475, 625.0)[..3], [255, 255, 255]);
    assert_eq!(at(350, 200.0)[..3], [0, 255, 0]);

    // With every layer shown, they are.
    set_visibility(document.resolver(), Visibility::all_visible());
    let pixmap = render_page(
        document.resolver(),
        &page,
        &RenderOptions::default(),
        limits,
    )
    .unwrap();
    let at = |x: usize, y: f64| pixmap.pixel(x, (792.0 - y) as usize).unwrap();
    assert_eq!(at(350, 350.0)[..3], [255, 0, 0]);
    assert_eq!(at(475, 625.0)[..3], [255, 0, 0]);
}

#[test]
fn without_following_layers_everything_is_there() {
    // As redacting needs: content of hidden layers must be found to go.
    let data = file();
    let mut document = Document::open(&data).unwrap();
    let page = document.page(0).unwrap().clone();
    let limits = document.limits();
    let all = Interpreter::new(limits).run_page(document.resolver(), &page);
    let followed = Interpreter::new(limits)
        .following_layers()
        .run_page(document.resolver(), &page);
    let hidden = all.glyphs.len() - followed.glyphs.len();
    assert!(hidden > 50, "{hidden}");
}

#[test]
fn layers_are_shown_and_hidden() {
    let data = file();
    let mut document = Document::open(&data).unwrap();
    let catalog = document.catalog().dictionary().clone();
    let layers = read_layers(document.resolver(), &catalog);
    let (one, two) = (layers[0].id, layers[1].id);
    let mut editor = Editor::new(&mut document).unwrap();
    assert_eq!(editor.set_layers(&[(two, true), (one, false)]).unwrap(), 3);
    let saved = editor.save().unwrap();

    let mut again = Document::open(&saved).unwrap();
    let catalog = again.catalog().dictionary().clone();
    let visible: Vec<bool> = read_layers(again.resolver(), &catalog)
        .iter()
        .map(|l| l.visible)
        .collect();
    assert_eq!(visible, [false, true, false]);
    let text = text_of(&saved);
    assert!(
        text.contains("HIDDEN layer two") && text.contains("HIDDEN form"),
        "{text}"
    );
    assert!(!text.contains("shown layer one"), "{text}");

    // Incremental, and with both on, the lines that need both show.
    // A full save numbers the objects again: the layers are read again.
    let mut document = Document::open(&saved).unwrap();
    let catalog = document.catalog().dictionary().clone();
    let ids: Vec<_> = read_layers(document.resolver(), &catalog)
        .iter()
        .map(|l| (l.id, true))
        .collect();
    let mut editor = Editor::new(&mut document).unwrap();
    editor.set_layers(&ids).unwrap();
    let updated = editor.save_incremental().unwrap();
    assert!(updated.starts_with(&saved));
    let text = text_of(&updated);
    assert!(
        text.contains("HIDDEN all of one and two") && text.contains("HIDDEN one and two"),
        "{text}"
    );
    assert!(text.contains("HIDDEN design layer"));
}

#[test]
fn a_document_without_layers_is_left_alone() {
    let data = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/files/report-flate.pdf"
    ))
    .unwrap();
    let mut document = Document::open(&data).unwrap();
    let catalog = document.catalog().dictionary().clone();
    assert!(read_layers(document.resolver(), &catalog).is_empty());
    let mut editor = Editor::new(&mut document).unwrap();
    assert_eq!(editor.set_layers(&[]).unwrap(), 0);
}
