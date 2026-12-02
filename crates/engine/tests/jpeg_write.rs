//! The JPEG writer: what it writes decodes again, by ozaru and by others, close
//! to the pixels it was given.

use ozaru_engine::base::Limits;
use ozaru_engine::filters::decode_jpeg;
use ozaru_engine::images::write_jpeg;

// A picture of `w` by `h` with gradients and sharp edges.
fn picture(w: usize, h: usize, gray: bool) -> Vec<u8> {
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let edge = if (x / 10 + y / 10) % 2 == 0 { 40 } else { 0 };
            let r = ((x * 255) / w) as u8;
            let g = ((y * 255) / h) as u8;
            let b = ((x + y) % 256) as u8 / 2 + edge;
            if gray {
                out.push(r / 2 + g / 2);
            } else {
                out.extend([r, g, b]);
            }
        }
    }
    out
}

fn mean_error(a: &[u8], b: &[u8]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| f64::from(x.abs_diff(*y)))
        .sum::<f64>()
        / a.len() as f64
}

#[test]
fn what_it_writes_decodes_close_to_what_it_was_given() {
    for (w, h) in [(64, 48), (37, 23), (1, 1), (17, 300)] {
        for gray in [false, true] {
            let pixels = picture(w, h, gray);
            let data = write_jpeg(w as u32, h as u32, gray, &pixels, 90, Some(144)).unwrap();
            let image = decode_jpeg(&data, None, 0, Limits::default()).unwrap();
            assert_eq!((image.width, image.height), (w, h));
            assert_eq!(image.components, if gray { 1 } else { 3 });
            let error = mean_error(&image.data, &pixels);
            assert!(error < 4.0, "{w}x{h} gray={gray}: {error}");
        }
    }
}

#[test]
fn quality_trades_size_for_fidelity() {
    let pixels = picture(200, 150, false);
    let low = write_jpeg(200, 150, false, &pixels, 20, None).unwrap();
    let high = write_jpeg(200, 150, false, &pixels, 95, None).unwrap();
    assert!(low.len() < high.len() / 2, "{} {}", low.len(), high.len());
    let decode = |data: &[u8]| decode_jpeg(data, None, 0, Limits::default()).unwrap().data;
    assert!(mean_error(&decode(&low), &pixels) > mean_error(&decode(&high), &pixels));
    // The density goes into the JFIF header.
    let data = write_jpeg(200, 150, false, &pixels, 80, Some(300)).unwrap();
    assert_eq!(&data[6..11], b"JFIF\0");
    assert_eq!(data[13], 1);
    assert_eq!(u16::from_be_bytes([data[14], data[15]]), 300);
}

#[test]
fn sizes_jpeg_cannot_hold_are_refused() {
    assert!(write_jpeg(0, 10, true, &[], 80, None).is_none());
    assert!(write_jpeg(70_000, 1, true, &vec![0; 70_000], 80, None).is_none());
    assert!(write_jpeg(2, 2, false, &[0; 4], 80, None).is_none());
}
