//! JPEG 2000 images in pages: drawn, read with their own alpha, and saved.

use std::fs;
use std::path::Path;

use ozaru_engine::Document;
use ozaru_engine::images::{document_images, read_png};
use ozaru_engine::render::{RenderOptions, render_page};

fn jpx(name: &str) -> (Vec<u8>, Vec<u8>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/files/jpx")
        .join(name);
    (
        fs::read(&path).unwrap(),
        fs::read(path.with_extension("raw")).unwrap(),
    )
}

// A page of 83 by 61 points with the JPEG 2000 `data` drawn over it, its
// dictionary with `entries`.
fn pdf(data: &[u8], entries: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    let mut object = |out: &mut Vec<u8>, body: &[u8]| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    object(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
    object(&mut out, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    object(
        &mut out,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 83 61] /Contents 4 0 R /Resources << /XObject << /Im 5 0 R >> >> >>",
    );
    let content = b"q 83 0 0 61 0 0 cm /Im Do Q";
    let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    stream.extend_from_slice(content);
    stream.extend_from_slice(b"\nendstream");
    object(&mut out, &stream);
    let mut image = format!(
        "<< /Type /XObject /Subtype /Image /Width 83 /Height 61 /Filter /JPXDecode {entries} /Length {} >>\nstream\n",
        data.len()
    )
    .into_bytes();
    image.extend_from_slice(data);
    image.extend_from_slice(b"\nendstream");
    object(&mut out, &image);
    let start = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
    );
    for offset in &offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn draw(data: &[u8]) -> ozaru_engine::render::Pixmap {
    let mut document = Document::open(data).unwrap();
    let page = document.page(0).unwrap().clone();
    let limits = document.limits();
    render_page(
        document.resolver(),
        &page,
        &RenderOptions::default(),
        limits,
    )
    .unwrap()
}

#[test]
fn a_jpeg_2000_image_is_drawn() {
    for (name, entries, channels) in [
        (
            "rgb-lossless.jp2",
            "/ColorSpace /DeviceRGB /BitsPerComponent 8",
            3,
        ),
        // The color space left to the data.
        ("rgb-lossless.jp2", "", 3),
        ("gray-lossless.jp2", "", 1),
        ("rgb-lossy.jp2", "", 3),
    ] {
        let (data, reference) = jpx(name);
        let pixmap = draw(&pdf(&data, entries));
        let mut worst = 0u8;
        for y in 0..61 {
            for x in 0..83 {
                let [r, g, b, _] = pixmap.pixel(x, y).unwrap();
                let at = (y * 83 + x) * channels;
                let want = if channels == 1 {
                    [reference[at]; 3]
                } else {
                    [reference[at], reference[at + 1], reference[at + 2]]
                };
                for (ours, want) in [r, g, b].iter().zip(want) {
                    worst = worst.max(ours.abs_diff(want));
                }
            }
        }
        assert!(worst <= 2, "{name} {entries}: {worst}");
    }
}

#[test]
fn smask_in_data_uses_the_alpha_of_the_jpeg_2000_data() {
    let (data, reference) = jpx("rgba-lossless.jp2");
    let pixmap = draw(&pdf(&data, "/SMaskInData 1"));
    // Over white: the color mixed with white by the alpha.
    for (x, y) in [(5, 5), (40, 30), (80, 58)] {
        let at = (y * 83 + x) * 4;
        let a = u32::from(reference[at + 3]);
        let [r, _, _, _] = pixmap.pixel(x, y).unwrap();
        let want = (u32::from(reference[at]) * a + 255 * (255 - a)) / 255;
        assert!(u32::from(r).abs_diff(want) <= 2, "({x}, {y}): {r} {want}");
    }
    // Without /SMaskInData the alpha is ignored.
    let opaque = draw(&pdf(&data, ""));
    let at = (58 * 83 + 80) * 4;
    assert_eq!(opaque.pixel(80, 58).unwrap()[0], reference[at]);
}

#[test]
fn extracting_keeps_the_file_unless_it_has_alpha_to_give() {
    let (data, reference) = jpx("rgba-lossless.jp2");
    let file = pdf(&data, "");
    let mut document = Document::open(&file).unwrap();
    let images = document_images(&mut document);
    let image = &images[0].images[0];
    assert_eq!(image.file.as_ref().unwrap().data, data);
    // With its alpha asked for, it becomes a PNG with that alpha.
    let file = pdf(&data, "/SMaskInData 1");
    let mut document = Document::open(&file).unwrap();
    let images = document_images(&mut document);
    let png = read_png(&images[0].images[0].file.as_ref().unwrap().data).unwrap();
    let alpha = png.alpha.unwrap();
    assert_eq!(alpha[0], reference[3]);
    assert_eq!(alpha[83 * 61 - 1], reference[83 * 61 * 4 - 1]);
}
