#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::images::{read_bmp, read_gif, read_tiff};
use ozaru_engine::writer::EmbeddedImage;

// Reads the input as a BMP, a GIF and a TIFF, and as any picture; whatever it
// gives has as many samples as its size says. It never panics.
fuzz_target!(|data: &[u8]| {
    let check = |width: u32, height: u32, pixels: &[u8], alpha: &Option<Vec<u8>>| {
        let count = width as usize * height as usize;
        assert!(pixels.len() == count || pixels.len() == count * 3);
        if let Some(alpha) = alpha {
            assert_eq!(alpha.len(), count);
        }
    };
    if let Ok(picture) = read_bmp(data) {
        check(picture.width, picture.height, &picture.pixels, &picture.alpha);
    }
    if let Ok(picture) = read_gif(data) {
        check(picture.width, picture.height, &picture.pixels, &picture.alpha);
    }
    if let Ok(pages) = read_tiff(data) {
        for picture in pages {
            check(picture.width, picture.height, &picture.pixels, &picture.alpha);
        }
    }
    let _ = EmbeddedImage::parse_all(data);
});
