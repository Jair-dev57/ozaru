//! Only a later fill covering text is evidence of a possible overlay.
use ozaru_engine::Document;
use ozaru_engine::content::Interpreter;
use ozaru_engine::redaction::{Audit, audit_page};

mod common;

fn inspect(operators: &str) -> Audit {
    let bytes = common::one_page(operators, "");
    let mut doc = Document::open(&bytes).unwrap();
    let page = doc.pages()[0].clone();
    let content = Interpreter::painting(doc.limits()).run_page(doc.resolver(), &page);
    audit_page(&content, page.crop_box())
}

const TEXT: &str = "BT /F1 12 Tf 72 700 Td (AB CD) Tj ET";
const RECT: &str = "65 690 70 25 re";

#[test]
fn checks_paint_order_and_counts_only_non_space_glyphs() {
    assert!(inspect(&format!("{RECT} f {TEXT}")).overlays.is_empty());
    let audit = inspect(&format!("{TEXT} {RECT} f {TEXT}"));
    assert_eq!(audit.overlays.len(), 1);
    assert_eq!(audit.overlays[0].glyphs, 4);
    assert_eq!(audit.overlays[0].unmapped, 0);
    assert!(!audit.incomplete);
}

#[test]
fn ignores_outlines_and_small_intersections() {
    for shape in ["65 690 70 25 re S", "65 700 70 1 re f", "10 10 40 40 re f"] {
        assert!(inspect(&format!("{TEXT} {shape}")).overlays.is_empty());
    }
}

#[test]
fn transformed_white_overlay_is_found() {
    let audit = inspect(&format!("{TEXT} q 1 g 1 0 0 1 65 690 cm 0 0 70 25 re f Q"));
    assert_eq!(audit.overlays[0].color, [255; 3]);
    assert_eq!(audit.overlays[0].bbox.left, 65.0);
}

#[test]
fn stops_at_the_comparison_budget() {
    let text = "A".repeat(100);
    let fills = "0 0 610 790 re f ".repeat(50001);
    let audit = inspect(&format!("BT /F1 5 Tf 10 700 Td ({text}) Tj ET {fills}"));
    assert!(audit.incomplete);
}
