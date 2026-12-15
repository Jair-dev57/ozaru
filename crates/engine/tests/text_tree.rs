//! The text of a page as a tree of blocks, lines, spans and characters.

use ozaru_engine::Document;
use ozaru_engine::text::{TreeBlock, document_blocks_colored, page_tree};

mod common;
use common::one_page;

fn tree(content: &str) -> Vec<TreeBlock> {
    let pdf = one_page(content, "");
    let mut document = Document::open(&pdf).unwrap();
    let page = document_blocks_colored(&mut document).remove(0);
    page_tree(&page.blocks)
}

#[test]
fn spans_split_by_font_and_have_characters_with_quads() {
    let blocks = tree("BT /F1 12 Tf 10 100 Td (Hello ) Tj /F2 12 Tf (code) Tj ET");
    let line = &blocks[0].lines[0];
    assert!(!line.vertical && line.direction == (1.0, 0.0));
    assert_eq!(line.spans.len(), 2);
    let (a, b) = (&line.spans[0], &line.spans[1]);
    assert_eq!(a.text, "Hello ");
    assert_eq!(a.chars.len(), 6);
    assert_eq!(b.flags & 8, 8, "Courier is monospaced");
    // The quad is bottom left, bottom right, top right, top left.
    let q = a.chars[0].quad;
    assert!(q[0].1 < q[3].1 && q[0].0 < q[1].0);
    assert_eq!(a.origin, (10.0, 100.0));
}

#[test]
fn a_space_the_text_needs_is_a_character_of_no_width() {
    // Two words painted apart with no space glyph between them.
    let blocks = tree("BT /F1 12 Tf 10 100 Td (ab) Tj 20 0 Td (cd) Tj ET");
    let span = &blocks[0].lines[0].spans[0];
    assert_eq!(span.text, "ab cd");
    let space = span.chars.iter().find(|c| c.text == " ").unwrap();
    assert_eq!(space.quad[0].0, space.quad[1].0);
}

#[test]
fn turned_text_has_a_turned_quad() {
    let blocks = tree("BT /F1 12 Tf 0 1 -1 0 50 20 Tm (up) Tj ET");
    let line = &blocks[0].lines[0];
    assert!(line.direction.0.abs() < 1e-6 && line.direction.1 > 0.9);
    assert!((line.quad[1].0 - line.quad[0].0).abs() < 1e-6);
}

mod trace_and_selection {
    use super::*;
    use ozaru_engine::content::TextRenderingMode;
    use ozaru_engine::document::Rectangle;
    use ozaru_engine::text::{document_trace, text_between, text_in_rectangle};

    fn page(content: &str) -> (Document<'static>, Vec<ozaru_engine::text::TextBlock>) {
        let pdf: &'static [u8] = Box::leak(one_page(content, "").into_boxed_slice());
        let mut document = Document::open(pdf).unwrap();
        let blocks = document_blocks_colored(&mut document).remove(0).blocks;
        (document, blocks)
    }

    #[test]
    fn the_trace_joins_glyphs_of_a_text_object_and_cuts_at_the_next() {
        let (mut document, _) = page(
            "BT /F1 12 Tf 10 100 Td (ab) Tj 30 0 Td (cd) Tj ET \
             BT /F1 12 Tf 10 50 Td 1 Tr (ef) Tj ET",
        );
        let trace = document_trace(&mut document).remove(0);
        assert_eq!(trace.spans.len(), 2);
        assert_eq!(trace.spans[0].chars.len(), 4);
        assert_eq!(trace.spans[0].mode, TextRenderingMode::Fill);
        assert_eq!(trace.spans[1].mode, TextRenderingMode::Stroke);
        assert!(trace.spans[0].sequence < trace.spans[1].sequence);
    }

    #[test]
    fn text_in_a_rectangle_and_between_points() {
        let (_, blocks) = page("BT /F1 12 Tf 10 100 Td (one two) Tj 0 -30 Td (three) Tj ET");
        let all = Rectangle {
            left: 0.0,
            bottom: 0.0,
            right: 200.0,
            top: 200.0,
        };
        assert_eq!(text_in_rectangle(&blocks, &all), "one two\nthree");
        let none = Rectangle {
            left: 150.0,
            bottom: 0.0,
            right: 200.0,
            top: 20.0,
        };
        assert_eq!(text_in_rectangle(&blocks, &none), "");
        assert_eq!(
            text_between(&blocks, (0.0, 110.0), (40.0, 65.0)),
            "one two\nthree"
        );
        assert_eq!(
            text_between(&blocks, (40.0, 65.0), (0.0, 110.0)),
            "one two\nthree"
        );
        assert_eq!(text_between(&[], (0.0, 0.0), (1.0, 1.0)), "");
    }
}

#[test]
fn a_character_that_ends_in_spaces_is_cut_with_its_span() {
    // An /ActualText with spaces after it: the text of the span and of its
    // characters are trimmed alike.
    let blocks = tree("/Span << /ActualText (fi   ) >> BDC BT /F1 12 Tf 10 100 Td (x) Tj ET EMC");
    let span = &blocks[0].lines[0].spans[0];
    let joined: String = span.chars.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(span.text, "fi");
    assert_eq!(joined, span.text);
}
