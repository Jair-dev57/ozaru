#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::Document;
use ozaru_engine::writer::{ImagesToPdf, Orientation, PageSize, exif_orientation, images_to_pdf};

// Makes a PDF of the input as a picture, with the page and the margin chosen by
// its first bytes; if it can, the result must open again with a page. The Exif
// tag is read from any input. It never panics.
fuzz_target!(|data: &[u8]| {
    let _ = exif_orientation(data);
    let (control, picture) = match data.split_first() {
        Some((control, rest)) => (*control, rest),
        None => return,
    };
    let options = ImagesToPdf {
        size: match control & 3 {
            0 => PageSize::Image { dpi: 72.0 },
            1 => PageSize::Image { dpi: f64::from(control) },
            2 => PageSize::Fixed { width: 595.0, height: 842.0 },
            _ => PageSize::Fixed { width: f64::from(control), height: 1.0 },
        },
        margin: f64::from(control >> 2) - 8.0,
        orientation: match control >> 6 {
            0 => Orientation::Auto,
            1 => Orientation::Portrait,
            _ => Orientation::Landscape,
        },
    };
    if let Ok(pdf) = images_to_pdf(&[picture, picture], &options) {
        let document = Document::open(&pdf).expect("a PDF of pictures opens");
        assert_eq!(document.page_count(), 2);
    }
});
