//! The images of a page located without decoding them.

use ozaru_engine::Document;
use ozaru_engine::images::{document_image_placements, document_images};

mod common;
use common::one_page;

#[test]
fn placements_have_the_place_and_the_description_but_no_file() {
    let content = "q 20 0 0 10 5 5 cm BI /W 2 /H 1 /BPC 8 /CS /G ID \x10\x20 EI Q";
    let pdf = one_page(content, "");
    let mut document = Document::open(&pdf).unwrap();
    let light = document_image_placements(&mut document).remove(0);
    let full = document_images(&mut document).remove(0);
    assert_eq!(light.images.len(), 1);
    let (a, b) = (&light.images[0], &full.images[0]);
    assert!(a.file.is_none() && b.file.is_some());
    assert_eq!((a.bbox, a.matrix, a.id), (b.bbox, b.matrix, b.id));
    assert_eq!(a.description, b.description);
    assert_eq!(
        a.description.as_ref().map(|d| (d.width, d.height)),
        Some((2, 1))
    );
}
