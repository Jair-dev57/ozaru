#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::base::Limits;
use ozaru_engine::document::Rectangle;
use ozaru_engine::render::{PictureFormat, PictureOptions, RenderOptions, render_page};
use ozaru_engine::{Document, OpenOptions};

// Opens the input as a PDF and draws its first page small, then a part of it on
// transparent paper, and saves them in every format. It never panics, and
// takes no more than the limits allow.
fuzz_target!(|data: &[u8]| {
    let limits = Limits {
        max_decoded_length: 1 << 22,
        max_content_operations: 20_000,
        ..Limits::default()
    };
    let options = OpenOptions {
        limits,
        password: None,
    };
    let Ok(mut document) = Document::open_with(data, options) else {
        return;
    };
    if document.needs_password() {
        return;
    }
    let Some(page) = document.page(0).cloned() else {
        return;
    };
    let options = RenderOptions {
        scale: 0.25,
        ..RenderOptions::default()
    };
    let Ok(pixmap) = render_page(document.resolver(), &page, &options, limits) else {
        return;
    };
    // The format and its options from the size of the input.
    let pick = data.len();
    let format = match pick % 5 {
        0 => PictureFormat::Png,
        1 => PictureFormat::Jpeg((pick % 100) as u8 + 1),
        2 => PictureFormat::Bmp,
        3 => PictureFormat::Pnm,
        _ => PictureFormat::Tiff,
    };
    let picture = PictureOptions {
        format,
        gray: pick % 2 == 0,
        alpha: pick % 3 == 0,
        dpi: Some((pick % 600) as u16),
        ..PictureOptions::default()
    };
    // Only a JPEG wider or taller than 65,535 pixels can't be made.
    let fits = pixmap.width() <= 65_535 && pixmap.height() <= 65_535;
    let encoded = pixmap.encode(&picture);
    assert!(encoded.is_some() || !fits && matches!(format, PictureFormat::Jpeg(_)));
    let area = page.crop_box();
    let part = RenderOptions {
        scale: 0.5,
        clip: Some(Rectangle::new(
            area.left,
            area.bottom,
            area.left + area.width() / 3.0,
            area.bottom + area.height() / 4.0,
        )),
        transparent: true,
        ..RenderOptions::default()
    };
    let _ = render_page(document.resolver(), &page, &part, limits);
});
