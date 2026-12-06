//! Lines with fonts, headings with levels, and regions of a page.

use ozaru_engine::Document;
use ozaru_engine::text::{PageStructure, RegionKind, TableStrategy, document_structure};

mod common;
use common::{file_with, stream_object};

// A one-page file: F1 Helvetica, F2 Helvetica-Bold, and an image Im1.
fn page(content: &str) -> Vec<u8> {
    file_with(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string()),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R \
             /Resources << /Font << /F1 4 0 R /F2 5 0 R >> /XObject << /Im1 7 0 R >> >> >>"
                .to_string(),
        ),
        (
            4,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ),
        (
            5,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_string(),
        ),
        (6, stream_object("", content)),
        (
            7,
            stream_object(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8",
                "x",
            ),
        ),
    ])
}

fn structure(content: &str) -> PageStructure {
    let data = page(content);
    let mut document = Document::open(&data).unwrap();
    document_structure(&mut document, TableStrategy::Both).remove(0)
}

const BODY: &str = "BT /F1 11 Tf 72 650 Td (Some text that goes on for a while so that the body size is clear.) Tj \
     0 -14 Td (A second line of the same paragraph keeps going on and on.) Tj ET ";

#[test]
fn lines_have_text_size_font_and_style() {
    let page = structure(&format!("BT /F2 24 Tf 72 720 Td (Big title) Tj ET {BODY}"));
    assert_eq!(page.lines.len(), 3);
    let title = &page.lines[0];
    assert_eq!(title.text, "Big title");
    assert_eq!(title.size, 24.0);
    assert_eq!(title.font.as_deref(), Some("Helvetica-Bold"));
    assert!(title.bold && !title.italic);
    assert!(!page.lines[1].bold);
    assert!(page.lines[1].bbox.top > page.lines[2].bbox.top);
}

#[test]
fn headings_have_levels_by_size() {
    let page = structure(&format!(
        "BT /F2 24 Tf 72 740 Td (Big title) Tj ET BT /F2 16 Tf 72 700 Td (Section) Tj ET {BODY}"
    ));
    let headings = page.headings();
    let found: Vec<_> = headings
        .iter()
        .map(|h| (h.level, h.text.as_str()))
        .collect();
    assert_eq!(found, [(1, "Big title"), (2, "Section")]);
    assert_eq!(headings[0].size, 24.0);
    assert!(headings[0].bbox.top > headings[1].bbox.top);
}

#[test]
fn a_numbered_title_in_the_size_of_a_heading_is_a_heading() {
    let page = structure(&format!(
        "BT /F2 16 Tf 72 740 Td (1. Introduction) Tj ET BT /F2 16 Tf 72 700 Td (12\\) Scope and terms) Tj ET {BODY}"
    ));
    let headings = page.headings();
    let found: Vec<_> = headings
        .iter()
        .map(|h| (h.level, h.text.as_str()))
        .collect();
    assert_eq!(found, [(1, "1. Introduction"), (1, "12) Scope and terms")]);
}

#[test]
fn a_number_alone_and_the_items_of_a_list_are_not_headings() {
    let page = structure(&format!(
        "BT /F2 16 Tf 72 780 Td (3.) Tj ET BT /F2 16 Tf 72 740 Td (- Dash) Tj ET {BODY} \
         BT /F2 11 Tf 72 560 Td (4. A step in bold) Tj ET \
         BT /F2 16 Tf 72 500 Td (1. Open the box) Tj 0 -20 Td (2. Close the box) Tj ET"
    ));
    assert!(page.headings().is_empty(), "{:?}", page.regions);
}

#[test]
fn regions_are_headings_paragraphs_lists_and_images() {
    let content = format!(
        "BT /F2 20 Tf 72 740 Td (Title) Tj ET {BODY} \
         BT /F1 11 Tf 72 600 Td (- first point) Tj 0 -14 Td (- second point) Tj \
         0 -14 Td (goes on) Tj ET q 100 0 0 50 72 400 cm /Im1 Do Q"
    );
    let page = structure(&content);
    let kinds: Vec<_> = page.regions.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        [
            RegionKind::Heading,
            RegionKind::Paragraph,
            RegionKind::List,
            RegionKind::Image
        ]
    );
    assert_eq!(page.regions[0].level, Some(1));
    assert_eq!(
        page.regions[1].text,
        "Some text that goes on for a while so that the body size is clear. \
         A second line of the same paragraph keeps going on and on."
    );
    assert_eq!(page.regions[2].text, "first point\nsecond point goes on");
    let image = &page.regions[3].bbox;
    assert_eq!((image.left, image.right), (72.0, 172.0));
    assert_eq!((image.bottom, image.top), (400.0, 450.0));
}

#[test]
fn a_ruled_table_is_a_region_and_its_text_is_not_repeated() {
    let content = format!(
        "{BODY} 72 500 m 272 500 l S 72 480 m 272 480 l S 72 460 m 272 460 l S \
         72 500 m 72 460 l S 172 500 m 172 460 l S 272 500 m 272 460 l S \
         BT /F1 11 Tf 80 485 Td (A1) Tj 100 0 Td (B1) Tj 0 -20 Td (A2) Tj -100 0 Td (B2) Tj ET"
    );
    let page = structure(&content);
    let tables: Vec<_> = page
        .regions
        .iter()
        .filter(|r| r.kind == RegionKind::Table)
        .collect();
    assert_eq!(tables.len(), 1);
    assert!(tables[0].text.contains('|'));
    assert!(
        page.regions
            .iter()
            .filter(|r| r.kind != RegionKind::Table)
            .all(|r| !r.text.contains("A1"))
    );
}

#[test]
fn a_page_without_text_has_no_lines() {
    let page = structure("0 g 10 10 20 20 re f");
    assert!(page.lines.is_empty() && page.regions.is_empty());
    assert!(page.headings().is_empty());
}

#[test]
fn a_short_title_in_bold_at_the_size_of_the_text_is_a_heading() {
    // The title and the text under it are one block: the lines are as close as
    // those of a paragraph.
    let content = "BT /F1 11 Tf 72 700 Td (An opening paragraph that goes on for a while and has enough text.) Tj ET \
         BT /F2 11 Tf 72 660 Td (Safety: what you gain) Tj /F1 11 Tf 0 -14 Td (The text under the title goes on for a good while longer.) Tj \
         0 -14 Td (And a second line of the same text, regular as the rest.) Tj ET \
         BT /F1 11 Tf 72 560 Td (More regular text in the page so the bold is rare in it.) Tj ET";
    let page = structure(content);
    let headings = page.headings();
    assert_eq!(headings.len(), 1, "{:?}", page.regions);
    assert_eq!(headings[0].text, "Safety: what you gain");
    assert_eq!(headings[0].level, 1);
    let kinds: Vec<_> = page.regions.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        [
            RegionKind::Paragraph,
            RegionKind::Heading,
            RegionKind::Paragraph,
            RegionKind::Paragraph
        ]
    );
}

#[test]
fn a_document_mostly_in_bold_has_no_headings_from_the_font() {
    let content = "BT /F2 11 Tf 72 700 Td (Everything is in bold in this page, a long sentence) Tj \
         0 -30 Td (Short bold line) Tj 0 -30 Td (Another bold line) Tj ET";
    assert!(structure(content).headings().is_empty());
}
