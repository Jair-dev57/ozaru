//! The vector graphics of a page, as `get_drawings` gives them.

use ozaru_engine::Document;
use ozaru_engine::drawings::{DrawItem, PageDrawings, document_drawings};
use ozaru_engine::render::{LineCap, LineJoin};

mod common;
use common::one_page;

fn draw(content: &str) -> PageDrawings {
    let pdf = one_page(content, "");
    let mut document = Document::open(&pdf).unwrap();
    document_drawings(&mut document).remove(0)
}

#[test]
fn a_rectangle_is_one_item_with_its_fill() {
    let page = draw("1 0 0 rg 10 20 30 40 re f");
    assert_eq!(page.drawings.len(), 1);
    let d = &page.drawings[0];
    assert_eq!(d.fill, Some([1.0, 0.0, 0.0]));
    assert_eq!(d.stroke, None);
    assert!(d.closed && !d.even_odd);
    match d.items[..] {
        [DrawItem::Rectangle(r)] => {
            assert_eq!((r.left, r.bottom, r.right, r.top), (10.0, 20.0, 40.0, 60.0));
        }
        ref other => panic!("{other:?}"),
    }
    assert_eq!(d.bbox.right, 40.0);
}

#[test]
fn lines_and_curves_keep_their_points_and_the_stroke() {
    let page = draw("2 w 1 J 2 j [3 1] 2 d 0 0 1 RG 0 0 m 10 0 l 20 10 30 10 40 0 c S");
    let d = &page.drawings[0];
    assert_eq!(d.stroke, Some([0.0, 0.0, 1.0]));
    assert_eq!(d.fill, None);
    assert_eq!(
        (d.width, d.cap, d.join),
        (2.0, LineCap::Round, LineJoin::Bevel)
    );
    assert_eq!((d.dashes.clone(), d.dash_phase), (vec![3.0, 1.0], 2.0));
    assert!(!d.closed);
    assert_eq!(
        d.items,
        [
            DrawItem::Line {
                from: (0.0, 0.0),
                to: (10.0, 0.0)
            },
            DrawItem::Curve {
                from: (10.0, 0.0),
                control1: (20.0, 10.0),
                control2: (30.0, 10.0),
                to: (40.0, 0.0)
            },
        ]
    );
}

#[test]
fn the_matrix_scales_points_and_width_and_fill_and_stroke_make_one_drawing() {
    let page = draw("2 0 0 2 5 5 cm 3 w 0 0 m 10 0 l 10 10 l h B*");
    let d = &page.drawings[0];
    assert!(d.even_odd && d.closed);
    assert_eq!(d.width, 6.0);
    assert_eq!(
        d.items[0],
        DrawItem::Line {
            from: (5.0, 5.0),
            to: (25.0, 5.0)
        }
    );
    // `h` closes with a line back to the start.
    assert_eq!(
        d.items[2],
        DrawItem::Line {
            from: (25.0, 25.0),
            to: (5.0, 5.0)
        }
    );
    assert_eq!((d.fill.is_some(), d.stroke.is_some()), (true, true));
}

#[test]
fn clips_and_paths_that_paint_nothing_are_no_drawings_and_order_is_kept() {
    let page = draw("0 0 5 5 re W n  0 0 m 9 9 l n  0 0 1 1 re f  2 2 3 3 re S");
    assert_eq!(page.drawings.len(), 2);
    assert!(page.drawings[0].sequence < page.drawings[1].sequence);
}

#[test]
fn a_tilted_square_is_four_lines_not_a_rectangle() {
    let page = draw("1 1 -1 1 0 0 cm 0 0 5 5 re f");
    assert_eq!(page.drawings[0].items.len(), 4);
    assert!(
        page.drawings[0]
            .items
            .iter()
            .all(|i| matches!(i, DrawItem::Line { .. }))
    );
}

#[test]
fn a_fill_then_a_stroke_of_the_same_path_is_one_drawing() {
    let page =
        draw("1 0 0 rg 0 0 1 RG 4 w 0 0 m 10 0 l 10 10 l h f 0 0 m 10 0 l 10 10 l 0 0 l h S");
    assert_eq!(page.drawings.len(), 1);
    let d = &page.drawings[0];
    assert_eq!((d.filled, d.stroked, d.width), (true, true, 4.0));
    // With something between, they stay two.
    let page = draw("0 0 m 10 0 l 10 10 l h f 20 20 5 5 re f 0 0 m 10 0 l 10 10 l h S");
    assert_eq!(page.drawings.len(), 3);
}

#[test]
fn the_paths_of_type_3_glyphs_are_not_drawings() {
    let pdf = common::file_with(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string()),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
             /Resources << /Font << /T3 5 0 R >> >> >>"
                .to_string(),
        ),
        (4, common::stream_object("", "BT /T3 10 Tf 10 10 Td (a) Tj ET 0 0 5 5 re f")),
        (
            5,
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] \
             /CharProcs << /a 6 0 R >> /Encoding << /Type /Encoding /Differences [97 /a] >> \
             /FirstChar 97 /LastChar 97 /Widths [1000] /Resources << >> >>"
                .to_string(),
        ),
        (6, common::stream_object("", "1000 0 d0 0 0 500 500 re f")),
    ]);
    let mut document = Document::open(&pdf).unwrap();
    let page = document_drawings(&mut document).remove(0);
    assert_eq!(page.drawings.len(), 1);
}

#[test]
fn a_pattern_fill_has_no_color() {
    let pdf = one_page(
        "/Pattern cs /P1 scn 0 0 10 10 re f 1 0 0 rg 20 20 5 5 re f",
        "/Pattern << /P1 << /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceRGB \
         /Coords [0 0 10 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [0 0 0] /C1 [1 1 1] /N 1 >> >> >> >>",
    );
    let mut document = Document::open(&pdf).unwrap();
    let page = document_drawings(&mut document).remove(0);
    assert_eq!(page.drawings.len(), 2);
    let (a, b) = (&page.drawings[0], &page.drawings[1]);
    assert!(a.filled && a.fill_pattern && a.fill.is_none());
    assert!(b.filled && !b.fill_pattern && b.fill == Some([1.0, 0.0, 0.0]));
}
