//! The fonts of a document and their font files.

use ozaru_engine::Document;
use ozaru_engine::fonts::{FontFileKind, document_fonts};

mod common;
use common::{file_with, one_page, stream_object};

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

#[test]
fn encodings_files_forms_and_odd_fonts_are_all_described() {
    let pdf = file_with(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_string(),
        ),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 20 0 R \
             /Resources << /Font << /A 10 0 R /B 11 0 R /C 12 0 R /D 13 0 R /E 14 0 R \
             /F << /Type /Font /Subtype /Type1 /BaseFont /Symbol >> /G 99 0 R >> \
             /XObject << /X 21 0 R /Y 21 0 R >> >> >>"
                .to_string(),
        ),
        (
            4,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 20 0 R \
             /Resources << /Font << /A 10 0 R >> >> >>"
                .to_string(),
        ),
        (
            10,
            "<< /Type /Font /Subtype /Type0 /BaseFont /ABCDEF+Face /Encoding 30 0 R \
             /DescendantFonts [ 15 0 R ] >>"
                .to_string(),
        ),
        (
            11,
            "<< /Type /Font /Subtype /TrueType /BaseFont /Plain \
             /Encoding << /Differences [65 /x] >> /FontDescriptor 16 0 R >>"
                .to_string(),
        ),
        (
            12,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Based \
             /Encoding << /BaseEncoding /MacRomanEncoding >> /FontDescriptor 17 0 R >>"
                .to_string(),
        ),
        (
            13,
            "<< /Type /Font /Subtype /Type0 /BaseFont /Empty /DescendantFonts [] >>".to_string(),
        ),
        (
            14,
            "<< /Type /Font /Subtype /Type0 /BaseFont /Lost /DescendantFonts [ 5 ] \
             /Encoding 7 >>"
                .to_string(),
        ),
        (
            15,
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /ABCDEF+Face \
             /FontDescriptor 18 0 R >>"
                .to_string(),
        ),
        (
            16,
            "<< /Type /FontDescriptor /FontName /Plain /FontFile2 31 0 R >>".to_string(),
        ),
        (
            17,
            "<< /Type /FontDescriptor /FontName /Based /FontFile 31 0 R >>".to_string(),
        ),
        (
            18,
            "<< /Type /FontDescriptor /FontName /Face /FontFile3 32 0 R >>".to_string(),
        ),
        (20, stream_object("", "BT ET")),
        (
            21,
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1] \
                 /Resources << /Font << /H << /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >> >> \
                 /XObject << /Y 21 0 R >> >>",
                "",
            ),
        ),
        (30, stream_object("/CMapName /Special", "")),
        (31, stream_object("/Length1 3", "abc")),
        (32, stream_object("/Subtype /OpenType", "abc")),
    ]);
    let mut document = Document::open(&pdf).unwrap();
    let fonts = document_fonts(&mut document);
    let by = |name: &str| {
        fonts
            .iter()
            .find(|f| f.base_font.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("{name}"))
    };
    let composite = by("ABCDEF+Face");
    assert_eq!(composite.descendant.as_deref(), Some("CIDFontType0"));
    assert_eq!(composite.encoding.as_deref(), Some("Special"));
    assert_eq!(composite.file_kind, Some(FontFileKind::OpenType));
    assert_eq!(composite.pages, [0, 1]);
    assert_eq!(by("Plain").encoding.as_deref(), Some("Custom"));
    assert_eq!(by("Plain").file_kind, Some(FontFileKind::TrueType));
    assert_eq!(by("Based").encoding.as_deref(), Some("MacRomanEncoding"));
    assert_eq!(by("Based").file_kind, Some(FontFileKind::Type1));
    assert!(!by("Empty").embedded && !by("Lost").embedded);
    assert!(!by("Symbol").embedded && by("Symbol").id.is_none());
    assert!(!by("Times-Roman").embedded);
    let file = by("Plain").read_file(&mut document).unwrap();
    assert_eq!(file.data, b"abc");
    assert_eq!(FontFileKind::Cff.extension(), "cff");
    assert_eq!(FontFileKind::OpenType.extension(), "otf");
    assert_eq!(FontFileKind::TrueType.extension(), "ttf");
    assert_eq!(FontFileKind::Type1.extension(), "pfa");
}
