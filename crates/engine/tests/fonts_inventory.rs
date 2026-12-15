//! The fonts of a document and their font files.

use ozaru_engine::Document;
use ozaru_engine::fonts::{FontFileKind, document_fonts};

mod common;
use common::one_page;

fn corpus(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/corpus/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn standard_fonts_are_listed_and_not_embedded() {
    let pdf = one_page("BT /F1 12 Tf (a) Tj ET", "");
    let mut document = Document::open(&pdf).unwrap();
    let fonts = document_fonts(&mut document);
    let names: Vec<_> = fonts.iter().map(|f| f.base_font.as_deref()).collect();
    assert_eq!(names, [Some("Helvetica"), Some("Courier")]);
    assert!(
        fonts
            .iter()
            .all(|f| !f.embedded && f.file.is_none() && f.pages == [0])
    );
    assert!(fonts[0].read_file(&mut document).is_none());
}

#[test]
fn programs_come_with_their_kind_and_data() {
    for (name, kind) in [
        ("fonts-type1.pdf", FontFileKind::Type1),
        ("fonts-cff.pdf", FontFileKind::Cff),
        ("fonts-cairo-latin.pdf", FontFileKind::TrueType),
    ] {
        let pdf = corpus(name);
        let mut document = Document::open(&pdf).unwrap();
        let fonts = document_fonts(&mut document);
        let font = fonts
            .iter()
            .find(|f| f.file_kind == Some(kind))
            .expect(name);
        assert!(font.embedded && font.subset);
        let file = font.read_file(&mut document).unwrap();
        assert_eq!(file.kind, kind);
        assert!(!file.data.is_empty());
    }
}

#[test]
fn a_composite_font_says_its_descendant_and_encoding() {
    let pdf = corpus("fonts-cairo-cjk.pdf");
    let mut document = Document::open(&pdf).unwrap();
    let fonts = document_fonts(&mut document);
    let composite = fonts.iter().find(|f| f.subtype == "Type0").unwrap();
    assert_eq!(composite.descendant.as_deref(), Some("CIDFontType2"));
    assert_eq!(composite.encoding.as_deref(), Some("Identity-H"));
    assert!(composite.embedded);
}
