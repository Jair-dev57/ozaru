//! Optimizing images: smaller without loss, and with fewer pixels or as JPEG
//! when asked.

use ozaru_engine::Document;
use ozaru_engine::render::{RenderOptions, render_page};
use ozaru_engine::syntax::{Object, ObjectId};
use ozaru_engine::writer::{Editor, ImageOptions, ImageReport};

mod common;
use common::{file_with, stream_object};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn image(entries: &str, data: &[u8]) -> String {
    stream_object(
        &format!("/Type /XObject /Subtype /Image /Filter /ASCIIHexDecode {entries}"),
        &hex(data),
    )
}

// A page of 200 by 100 points that shows images 10 to 16 side by side, each
// 40 points wide and high (`Im6` 20), and the JPEG of object 17, 40 points.
//
// 10: RGB whose pixels are all grays. 11: gray with two levels. 12: RGB of
// 400 by 400 (720 dpi shown) with soft mask 13, as large. 14: with /Decode.
// 15: CMYK. 16: a palette of RGB colors. 17: a JPEG of 203 by 121 pixels
// (218 dpi shown).
fn sample() -> Vec<u8> {
    let grays: Vec<u8> = (0..64u32 * 64).flat_map(|i| [(i % 251) as u8; 3]).collect();
    let levels: Vec<u8> = (0..64u32 * 64)
        .map(|i| if (i / 7) % 3 == 0 { 255 } else { 0 })
        .collect();
    let photo: Vec<u8> = (0..400u32 * 400)
        .flat_map(|i| {
            // A gradient with grain, as photographs have.
            let (x, y) = (i % 400, i / 400);
            let grain = (i.wrapping_mul(2_654_435_761) >> 28) as u8;
            [
                (x * 240 / 400) as u8 + grain,
                (y * 240 / 400) as u8 + grain,
                ((x + y) % 240) as u8 + grain,
            ]
        })
        .collect();
    let mask: Vec<u8> = (0..400u32 * 400)
        .map(|i| ((i % 400) * 255 / 400) as u8)
        .collect();
    let small: Vec<u8> = (0..16u32 * 16 * 4).map(|i| (i * 7) as u8).collect();
    let palette: Vec<u8> = (0..32u32 * 32).map(|i| (i % 4) as u8).collect();
    let jpeg = std::fs::read("tests/files/jpeg/rgb-420-big.jpg").unwrap();
    let place =
        |name: &str, x: u32, size: u32| format!("q {size} 0 0 {size} {x} 30 cm /{name} Do Q ");
    let content = [
        place("Im0", 0, 40),
        place("Im1", 25, 40),
        place("Im2", 50, 40),
        place("Im4", 75, 40),
        place("Im5", 100, 40),
        place("Im6", 125, 20),
        place("Im7", 150, 40),
    ]
    .concat();
    file_with(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string()),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R \
             /Resources << /XObject << /Im0 10 0 R /Im1 11 0 R /Im2 12 0 R /Im4 14 0 R \
             /Im5 15 0 R /Im6 16 0 R /Im7 17 0 R >> >> >>"
                .to_string(),
        ),
        (4, stream_object("", &content)),
        (
            10,
            image(
                "/Width 64 /Height 64 /ColorSpace /DeviceRGB /BitsPerComponent 8",
                &grays,
            ),
        ),
        (
            11,
            image(
                "/Width 64 /Height 64 /ColorSpace /DeviceGray /BitsPerComponent 8",
                &levels,
            ),
        ),
        (
            12,
            image(
                "/Width 400 /Height 400 /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 13 0 R",
                &photo,
            ),
        ),
        (
            13,
            image(
                "/Width 400 /Height 400 /ColorSpace /DeviceGray /BitsPerComponent 8",
                &mask,
            ),
        ),
        (
            14,
            image(
                "/Width 64 /Height 64 /ColorSpace /DeviceGray /BitsPerComponent 8 /Decode [1 0]",
                &levels,
            ),
        ),
        (
            15,
            image(
                "/Width 16 /Height 16 /ColorSpace /DeviceCMYK /BitsPerComponent 8",
                &small,
            ),
        ),
        (
            16,
            image(
                "/Width 32 /Height 32 /ColorSpace [/Indexed /DeviceRGB 3 <ff000000ff000000ff808080>] \
                 /BitsPerComponent 8",
                &palette,
            ),
        ),
        (
            17,
            stream_object(
                "/Type /XObject /Subtype /Image /Width 203 /Height 121 /ColorSpace /DeviceRGB \
                 /BitsPerComponent 8 /Filter [/ASCIIHexDecode /DCTDecode]",
                &hex(&jpeg),
            ),
        ),
    ])
}

fn optimized(data: &[u8], options: &ImageOptions) -> (Vec<u8>, ImageReport) {
    let mut document = Document::open(data).unwrap();
    let mut editor = Editor::new(&mut document).unwrap();
    let report = editor.optimize_images(options).unwrap();
    (editor.save().unwrap(), report)
}

fn render(data: &[u8]) -> Vec<[u8; 4]> {
    let mut document = Document::open(data).unwrap();
    let page = document.page(0).unwrap().clone();
    let limits = document.limits();
    let options = RenderOptions {
        scale: 4.0,
        ..RenderOptions::default()
    };
    let pixmap = render_page(document.resolver(), &page, &options, limits).unwrap();
    let mut pixels = Vec::new();
    for y in 0..pixmap.height() {
        for x in 0..pixmap.width() {
            pixels.push(pixmap.pixel(x, y).unwrap());
        }
    }
    pixels
}

// The image whose resource name is `name`, as a dictionary written out.
fn image_entries(data: &[u8], name: &str) -> String {
    let mut document = Document::open(data).unwrap();
    let page = document.page(0).unwrap().clone();
    let resources = page.resources().dictionary().clone();
    let resolver = document.resolver();
    let xobjects = match resources.get("XObject").unwrap() {
        Object::Reference(id) => resolver.resolve(*id).unwrap().as_ref().clone(),
        other => other.clone(),
    };
    let id: ObjectId = match xobjects.as_dictionary().unwrap().get(name).unwrap() {
        Object::Reference(id) => *id,
        _ => panic!("not a reference"),
    };
    let object = resolver.resolve(id).unwrap();
    let mut out = Vec::new();
    ozaru_engine::writer::write_dictionary(&mut out, object.as_stream().unwrap().dictionary());
    String::from_utf8_lossy(&out).into_owned()
}

// The largest difference of a channel between two drawings, and the share of
// samples that differ.
fn difference(a: &[[u8; 4]], b: &[[u8; 4]]) -> (u8, f64) {
    let mut largest = 0;
    let mut differ = 0;
    for (p, q) in a.iter().zip(b) {
        for c in 0..3 {
            let d = p[c].abs_diff(q[c]);
            largest = largest.max(d);
            differ += usize::from(d > 0);
        }
    }
    (largest, differ as f64 / (a.len() * 3) as f64)
}

#[test]
fn without_loss_the_page_is_drawn_the_same() {
    let data = sample();
    let (out, report) = optimized(&data, &ImageOptions::default());
    assert!(render(&data) == render(&out));
    // The grays, the two levels, the photograph, its mask and the palette.
    assert_eq!(report.images, 5);
    assert_eq!((report.downsampled, report.jpeg), (0, 0));
    assert!(report.bytes_after < report.bytes_before);
    let grays = image_entries(&out, "Im0");
    assert!(grays.contains("/ColorSpace /DeviceGray"), "{grays}");
    let levels = image_entries(&out, "Im1");
    assert!(levels.contains("/BitsPerComponent 1"), "{levels}");
    // Left as they were: /Decode, CMYK, and the JPEG.
    assert!(image_entries(&out, "Im4").contains("/ASCIIHexDecode"));
    assert!(image_entries(&out, "Im5").contains("/ASCIIHexDecode"));
    assert!(image_entries(&out, "Im7").contains("/ASCIIHexDecode"));
}

#[test]
fn images_shown_at_more_dots_per_inch_get_fewer_pixels() {
    let data = sample();
    let options = ImageOptions {
        max_dpi: Some(144.0),
        ..ImageOptions::default()
    };
    let (out, report) = optimized(&data, &options);
    // The photograph and its mask (720 dpi), and the JPEG (218 dpi).
    assert_eq!(report.downsampled, 3);
    assert_eq!(report.jpeg, 1);
    let photo = image_entries(&out, "Im2");
    assert!(photo.contains("/Width 80 /Height 80"), "{photo}");
    // Without a JPEG quality, an image without loss stays without loss.
    assert!(photo.contains("/FlateDecode"), "{photo}");
    let jpeg = image_entries(&out, "Im7");
    assert!(jpeg.contains("/Width 134 /Height 80"), "{jpeg}");
    assert!(jpeg.contains("/Filter /DCTDecode"), "{jpeg}");
    // At 4 times the size of the page (288 dpi), what was averaged differs
    // little.
    let (largest, share) = difference(&render(&data), &render(&out));
    assert!(largest < 160 && share < 0.25, "{largest} {share}");
}

#[test]
fn a_jpeg_quality_writes_photographs_as_jpeg_but_masks() {
    let data = sample();
    let options = ImageOptions {
        jpeg_quality: Some(75),
        ..ImageOptions::default()
    };
    let (out, report) = optimized(&data, &options);
    assert!(report.jpeg >= 1);
    let photo = image_entries(&out, "Im2");
    assert!(photo.contains("/Filter /DCTDecode"), "{photo}");
    let mut document = Document::open(&out).unwrap();
    let mask = document
        .resolver()
        .resolve(match image_entries(&out, "Im2").split("/SMask ").nth(1) {
            Some(rest) => {
                let number: u32 = rest.split(' ').next().unwrap().parse().unwrap();
                ObjectId::new(number, 0)
            }
            None => panic!("no mask"),
        })
        .unwrap();
    let mut entries = Vec::new();
    ozaru_engine::writer::write_dictionary(&mut entries, mask.as_stream().unwrap().dictionary());
    assert!(!String::from_utf8_lossy(&entries).contains("DCTDecode"));
    let (largest, share) = difference(&render(&data), &render(&out));
    assert!(largest < 160 && share < 0.4, "{largest} {share}");
}

#[test]
fn nothing_changes_when_nothing_is_asked() {
    let data = sample();
    let options = ImageOptions {
        lossless: false,
        ..ImageOptions::default()
    };
    let (_, report) = optimized(&data, &options);
    assert_eq!(report, ImageReport::default());
}
