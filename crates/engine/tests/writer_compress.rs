//! Saving smaller: streams compressed again and duplicates merged, with the
//! pages drawn as they were.

use ozaru_engine::Document;
use ozaru_engine::filters::deflate_zlib;
use ozaru_engine::render::{RenderOptions, render_page};
use ozaru_engine::syntax::Object;
use ozaru_engine::text::document_text;
use ozaru_engine::writer::{Editor, SaveOptions, SaveReport};

mod common;
use common::{file_with, stream_object};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

// A gray image of 32 by 32 that a PNG predictor helps: rows that change
// little from one to the next.
fn gradient() -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..32u8 {
        for x in 0..32u8 {
            pixels.push(x.wrapping_mul(7).wrapping_add(y));
        }
    }
    pixels
}

// The same rows, with the PNG "up" predictor on each (a tag byte, then the
// differences with the row above).
fn predicted(pixels: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for (row, line) in pixels.chunks(32).enumerate() {
        out.push(2);
        for (x, &value) in line.iter().enumerate() {
            let above = if row == 0 {
                0
            } else {
                pixels[(row - 1) * 32 + x]
            };
            out.push(value.wrapping_sub(above));
        }
    }
    out
}

// Two pages that show the same text, font and image, each with objects of its
// own: a content stream without a filter, a font, and an image whose data is
// hexadecimal over Flate with a predictor at level 0 (the least compressed).
// Page 3 is a copy of page 2, the same byte for byte. Object 30 is metadata
// and 31 a stream in ASCII hex.
fn sample() -> Vec<u8> {
    let image = hex(&deflate_zlib(&predicted(&gradient()), 0));
    let jpeg = hex(&std::fs::read("tests/files/jpeg/gray.jpg").unwrap());
    let content = "BT /F1 18 Tf 30 150 Td (Same text on every page, again and again) Tj ET \
                   q 64 0 0 64 30 30 cm /Im1 Do Q q 32 0 0 32 120 30 cm /Im2 Do Q";
    let page = |contents: u32, font: u32, image: u32| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents {contents} 0 R \
             /Resources << /Font << /F1 {font} 0 R >> /XObject << /Im1 {image} 0 R /Im2 32 0 R >> >> >>"
        )
    };
    let image_object = || {
        stream_object(
            "/Type /XObject /Subtype /Image /Width 32 /Height 32 /ColorSpace /DeviceGray \
             /BitsPerComponent 8 /Filter [/ASCIIHexDecode /FlateDecode] \
             /DecodeParms [null << /Predictor 12 /Columns 32 /Colors 1 /BitsPerComponent 8 >>]",
            &image,
        )
    };
    file_with(&[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /Metadata 30 0 R /Extra 31 0 R >>".to_string(),
        ),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_string(),
        ),
        (3, page(10, 20, 22)),
        (4, page(11, 21, 23)),
        (5, page(11, 21, 23)),
        (10, stream_object("", content)),
        (11, stream_object("", content)),
        (
            20,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ),
        (
            21,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ),
        (22, image_object()),
        (23, image_object()),
        (
            30,
            stream_object(
                "/Type /Metadata /Subtype /XML",
                "<x:xmpmeta>the metadata</x:xmpmeta>",
            ),
        ),
        (
            31,
            stream_object("/Filter /ASCIIHexDecode", &hex(&[b'a'; 400])),
        ),
        (
            32,
            stream_object(
                "/Type /XObject /Subtype /Image /Width 16 /Height 16 /ColorSpace /DeviceGray \
                 /BitsPerComponent 8 /Filter [/ASCIIHexDecode /DCTDecode]",
                &jpeg,
            ),
        ),
    ])
}

fn saved(data: &[u8], options: &SaveOptions) -> (Vec<u8>, SaveReport) {
    let mut document = Document::open(data).unwrap();
    let mut editor = Editor::new(&mut document).unwrap();
    editor.save_with_options(options).unwrap()
}

fn render(data: &[u8], index: usize) -> Vec<[u8; 4]> {
    let mut document = Document::open(data).unwrap();
    let page = document.page(index).unwrap().clone();
    let limits = document.limits();
    let pixmap = render_page(
        document.resolver(),
        &page,
        &RenderOptions::default(),
        limits,
    )
    .unwrap();
    let mut pixels = Vec::new();
    for y in 0..pixmap.height() {
        for x in 0..pixmap.width() {
            pixels.push(pixmap.pixel(x, y).unwrap());
        }
    }
    pixels
}

fn text(data: &[u8]) -> Vec<String> {
    let mut document = Document::open(data).unwrap();
    document_text(&mut document)
        .into_iter()
        .map(|page| page.text)
        .collect()
}

fn same_pages(original: &[u8], saved: &[u8]) {
    assert_eq!(text(original), text(saved));
    for index in 0..3 {
        assert!(
            render(original, index) == render(saved, index),
            "page {index}"
        );
    }
}

fn has(data: &[u8], word: &str) -> bool {
    data.windows(word.len()).any(|w| w == word.as_bytes())
}

// The dictionaries of the streams in `data`, as the engine reads them.
fn stream_dictionaries(data: &[u8]) -> Vec<String> {
    let mut document = Document::open(data).unwrap();
    let resolver = document.resolver();
    let numbers: Vec<u32> = resolver.table().iter().map(|(number, _)| number).collect();
    let mut found = Vec::new();
    for number in numbers {
        if let Ok(object) = resolver.resolve(ozaru_engine::syntax::ObjectId::new(number, 0))
            && let Object::Stream(stream) = object.as_ref()
        {
            let mut out = Vec::new();
            ozaru_engine::writer::write_dictionary(&mut out, stream.dictionary());
            found.push(String::from_utf8_lossy(&out).into_owned());
        }
    }
    found
}

#[test]
fn the_default_options_write_what_save_writes() {
    let data = sample();
    let mut document = Document::open(&data).unwrap();
    let plain = Editor::new(&mut document).unwrap().save().unwrap();
    let (with_options, report) = saved(&data, &SaveOptions::default());
    assert_eq!(plain, with_options);
    assert_eq!(report, SaveReport::default());
}

#[test]
fn streams_without_a_filter_are_compressed_but_metadata() {
    let data = sample();
    let options = SaveOptions {
        compress: true,
        ..SaveOptions::default()
    };
    let (out, report) = saved(&data, &options);
    assert_eq!(report.compressed, 2);
    assert_eq!(report.recompressed, 0);
    assert!(!has(&out, "Same text on every page"));
    assert!(has(&out, "<x:xmpmeta>the metadata</x:xmpmeta>"));
    same_pages(&data, &out);
}

#[test]
fn compressed_streams_are_compressed_again_smaller() {
    let data = sample();
    let options = SaveOptions {
        recompress: true,
        ..SaveOptions::default()
    };
    let (out, report) = saved(&data, &options);
    // The two images, the hexadecimal stream and the JPEG under hexadecimal.
    assert_eq!(report.recompressed, 4);
    assert!(out.len() < data.len() / 2);
    let dictionaries = stream_dictionaries(&out);
    assert!(!dictionaries.iter().any(|d| d.contains("ASCIIHexDecode")));
    // The images keep a predictor, which makes them smaller.
    assert!(dictionaries.iter().any(|d| d.contains("/Predictor 12")));
    assert!(
        dictionaries
            .iter()
            .any(|d| d.contains("/Filter /DCTDecode"))
    );
    same_pages(&data, &out);

    // The JPEG is the file's, as it was.
    let jpeg = std::fs::read("tests/files/jpeg/gray.jpg").unwrap();
    assert!(out.windows(jpeg.len()).any(|w| w == jpeg));
}

#[test]
fn duplicates_are_written_once_but_pages() {
    let data = sample();
    let options = SaveOptions {
        merge_duplicates: true,
        ..SaveOptions::default()
    };
    let (out, report) = saved(&data, &options);
    // The second content stream, font and image.
    assert_eq!(report.merged, 3);
    let document = Document::open(&out).unwrap();
    assert_eq!(document.page_count(), 3);
    let ids: Vec<_> = (0..3).map(|i| document.page(i).unwrap().id()).collect();
    assert_ne!(ids[1], ids[2]);
    assert_eq!(
        stream_dictionaries(&out).len(),
        stream_dictionaries(&data).len() - 2
    );
    same_pages(&data, &out);
}

#[test]
fn objects_that_point_at_duplicates_are_merged_too() {
    // Two forms, each drawing its own copy of the same image: once the images
    // are merged, the forms are the same too.
    let image = stream_object(
        "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8",
        "\u{40}",
    );
    let form = |image: u32| {
        stream_object(
            &format!(
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Resources << /XObject << /I {image} 0 R >> >>"
            ),
            "/I Do",
        )
    };
    let data = file_with(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string()),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 50 50] /Contents 4 0 R \
             /Resources << /XObject << /A 5 0 R /B 6 0 R >> >> >>"
                .to_string(),
        ),
        (
            4,
            stream_object(
                "",
                "q 20 0 0 20 0 0 cm /A Do Q q 20 0 0 20 25 25 cm /B Do Q",
            ),
        ),
        (5, form(7)),
        (6, form(8)),
        (7, image.clone()),
        (8, image),
    ]);
    let (out, report) = saved(
        &data,
        &SaveOptions {
            merge_duplicates: true,
            ..SaveOptions::default()
        },
    );
    assert_eq!(report.merged, 2);
    assert!(render(&data, 0) == render(&out, 0));
}

#[test]
fn object_streams_are_written_as_asked() {
    let data = sample();
    let packed = SaveOptions {
        object_streams: Some(true),
        ..SaveOptions::default()
    };
    let (out, _) = saved(&data, &packed);
    assert!(has(&out, "/ObjStm"));
    assert!(has(&out, "/XRef"));
    assert!(!has(&out, "\nxref\n"));
    same_pages(&data, &out);

    let (back, _) = saved(
        &out,
        &SaveOptions {
            object_streams: Some(false),
            ..SaveOptions::default()
        },
    );
    assert!(!has(&back, "/ObjStm"));
    same_pages(&data, &back);
}

#[test]
fn everything_together_makes_the_smallest_file() {
    let data = sample();
    let (out, report) = saved(&data, &SaveOptions::smallest());
    assert_eq!(
        report,
        SaveReport {
            compressed: 2,
            recompressed: 4,
            merged: 3,
            linearized: false,
        }
    );
    same_pages(&data, &out);
    for options in [
        SaveOptions::default(),
        SaveOptions {
            compress: true,
            recompress: true,
            ..SaveOptions::default()
        },
    ] {
        assert!(out.len() < saved(&data, &options).0.len());
    }
}

#[test]
fn damaged_streams_are_left_as_they_are() {
    // Flate data cut in half: what a reader decodes of it is all there is.
    let full = deflate_zlib(&[b'z'; 3000], 0);
    let cut = hex(&full[..full.len() / 2]);
    let data = file_with(&[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /Extra 3 0 R >>".to_string(),
        ),
        (2, "<< /Type /Pages /Kids [] /Count 0 >>".to_string()),
        (
            3,
            stream_object("/Filter [/ASCIIHexDecode /FlateDecode]", &cut),
        ),
    ]);
    let (out, report) = saved(&data, &SaveOptions::smallest());
    assert_eq!(report.recompressed, 0);
    assert!(has(&out, &cut));
}

#[test]
fn a_stream_too_large_to_share_the_memory_is_recompressed_after() {
    // 40 MiB of text under hexadecimal: more than the streams done at once.
    let hex = format!("{}>", "20".repeat(40 << 20));
    let data = file_with(&[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /Extra 3 0 R >>".to_string(),
        ),
        (2, "<< /Type /Pages /Kids [] /Count 0 >>".to_string()),
        (3, stream_object("/Filter /ASCIIHexDecode", &hex)),
    ]);
    let mut document = Document::open(&data).unwrap();
    let options = SaveOptions {
        recompress: true,
        ..SaveOptions::default()
    };
    let (saved, report) = Editor::new(&mut document)
        .unwrap()
        .save_with_options(&options)
        .unwrap();
    assert_eq!(report.recompressed, 1);
    assert!(saved.len() < 1 << 20);
}
