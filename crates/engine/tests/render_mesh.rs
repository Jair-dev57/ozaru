//! Mesh shadings (types 4 to 7) drawn as Poppler draws them: `files/meshes/
//! shadings-mesh.pdf` (made by `corpus/meshes.py`) against Poppler's drawing
//! at 72 dots per inch. Poppler and Ghostscript start every vertex and patch
//! on a byte, and agree; MuPDF reads vertices that don't fill bytes otherwise,
//! so it isn't the reference here.

use std::path::Path;

use ozaru_engine::Document;
use ozaru_engine::render::{RenderOptions, render_page};

#[test]
fn every_mesh_type_is_drawn_as_poppler_draws_it() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/meshes");
    let data = std::fs::read(folder.join("shadings-mesh.pdf")).unwrap();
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
    let packed = std::fs::read(folder.join("shadings-mesh.poppler.rgb.z")).unwrap();
    let bytes = ozaru_engine::filters::inflate(&packed, true, usize::MAX).0;
    let width = u32::from_be_bytes(bytes[0..4].try_into().unwrap()) as usize;
    let height = u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
    assert_eq!((pixmap.width(), pixmap.height()), (width, height));
    let (mut total, mut over) = (0u64, 0u64);
    for (ours, theirs) in pixmap.data().chunks(4).zip(bytes[8..].chunks(3)) {
        let d = (0..3).map(|c| ours[c].abs_diff(theirs[c])).max().unwrap();
        total += u64::from(d);
        over += u64::from(d > 64);
    }
    let pixels = (width * height) as f64;
    let (mean, share) = (total as f64 / pixels, over as f64 / pixels);
    eprintln!("mean {mean:.3}, share over 64 {share:.5}");
    // Ghostscript is 1.95 and 0.0048 from Poppler on this page.
    assert!(mean < 1.6 && share < 0.003, "mean {mean}, share {share}");
}
