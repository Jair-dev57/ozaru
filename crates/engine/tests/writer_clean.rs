//! Cleaning content: the same pages in fewer operations, without the
//! resources nothing names.

use ozaru_engine::Document;
use ozaru_engine::base::Limits;
use ozaru_engine::render::{RenderOptions, render_page};
use ozaru_engine::text::document_text;
use ozaru_engine::writer::{CleanReport, Editor, clean_content};

mod common;
use common::{file_with, stream_object};

fn cleaned(content: &str) -> String {
    let result = clean_content(content.as_bytes(), Limits::default()).unwrap();
    String::from_utf8(result.data).unwrap()
}

#[test]
fn operations_are_written_in_their_shortest_form() {
    assert_eq!(
        cleaned("  1.0   0.0 0.0 RG\n0.50 w 10.25 -0.5 m 20 20 l S"),
        "1 0 0 RG\n.5 w\n10.25 -.5 m\n20 20 l\nS\n"
    );
    assert_eq!(
        cleaned("BT /F1 12 Tf [ (A) -120 (B) ] TJ <0041> Tj ET"),
        "BT\n/F1 12 Tf\n[(A)-120(B)]TJ\n<0041>Tj\nET\n"
    );
    // Reals too large to be integers keep their point.
    assert_eq!(
        cleaned("33333333333333333333333333333333.5 TL T*"),
        "33333333333333334000000000000000.0 TL\nT*\n"
    );
}

#[test]
fn states_set_to_what_they_are_go() {
    assert_eq!(
        cleaned("0 g 0 0 10 10 re f 0 g 5 5 10 10 re f 1 0 0 1 0 0 cm 2 w 2 w 0 0 m 1 1 l S"),
        "0 g\n0 0 10 10 re\nf\n5 5 10 10 re\nf\n2 w\n0 0 m\n1 1 l\nS\n"
    );
    // A restore brings back the state before the save: the color must be set
    // again after it.
    assert_eq!(
        cleaned("q 1 0 0 rg 0 0 5 5 re f Q 1 0 0 rg 0 0 5 5 re f"),
        "q\n1 0 0 rg\n0 0 5 5 re\nf\nQ\n1 0 0 rg\n0 0 5 5 re\nf\n"
    );
    // A color space resets the color; the same color in another space isn't
    // the same operation.
    assert_eq!(
        cleaned("/CS0 cs 1 sc 0 0 5 5 re f /CS0 cs 1 sc 0 0 5 5 re f 1 g 0 0 5 5 re f"),
        "/CS0 cs\n1 sc\n0 0 5 5 re\nf\n/CS0 cs\n1 sc\n0 0 5 5 re\nf\n1 g\n0 0 5 5 re\nf\n"
    );
    assert_eq!(
        cleaned("/CS0 cs 1 sc 1 sc 0 0 5 5 re f"),
        "/CS0 cs\n1 sc\n0 0 5 5 re\nf\n"
    );
    // A graphics state dictionary may set the line width.
    assert_eq!(
        cleaned("2 w /GS0 gs 2 w 0 0 m 1 1 l S"),
        "2 w\n/GS0 gs\n2 w\n0 0 m\n1 1 l\nS\n"
    );
}

#[test]
fn states_nothing_is_drawn_with_go() {
    assert_eq!(
        cleaned("q Q q 1 g q 2 w Q Q 0 0 5 5 re f"),
        "0 0 5 5 re\nf\n"
    );
    assert_eq!(cleaned("q 0 0 5 5 re f 1 g 3 w Q"), "q\n0 0 5 5 re\nf\nQ\n");
    assert_eq!(cleaned("0 0 5 5 re f 1 g q 2 w"), "0 0 5 5 re\nf\n");
    // Marked content stays, even with nothing in it.
    assert_eq!(
        cleaned("q /Artifact BMC EMC Q"),
        "q\n/Artifact BMC\nEMC\nQ\n"
    );
}

#[test]
fn the_names_used_are_listed() {
    let result = clean_content(
        b"/F1 9 Tf /F2 9 Tf /Im1 Do /GS1 gs /CS1 cs /P1 scn /Sh1 sh /OC /MC1 BDC EMC \
          BI /W 1 /H 1 /CS /CS2 /BPC 8 ID \x80 EI 0 0 1 1 re f",
        Limits::default(),
    )
    .unwrap();
    let names = |set: &std::collections::HashSet<Vec<u8>>| {
        let mut list: Vec<String> = set
            .iter()
            .map(|n| String::from_utf8_lossy(n).into())
            .collect();
        list.sort();
        list
    };
    assert!(result.names.complete);
    assert_eq!(names(&result.names.fonts), ["F1", "F2"]);
    assert_eq!(names(&result.names.xobjects), ["Im1"]);
    assert_eq!(names(&result.names.states), ["GS1"]);
    assert_eq!(names(&result.names.color_spaces), ["CS1", "CS2"]);
    assert_eq!(names(&result.names.patterns), ["P1"]);
    assert_eq!(names(&result.names.shadings), ["Sh1"]);
    assert_eq!(names(&result.names.properties), ["MC1"]);

    // An operator outside the standard could name anything.
    let result = clean_content(b"/F1 9 Tf /X1 foo", Limits::default()).unwrap();
    assert!(!result.names.complete);
}

#[test]
fn damaged_content_is_left_alone() {
    assert!(clean_content(b"0 0 m 1 1 l S ) 5 w", Limits::default()).is_none());
    assert!(clean_content(b"0 0 m 1 1 l S 1 2", Limits::default()).is_none());
}

#[test]
fn inline_images_keep_their_data() {
    let content = b"q 2 0 0 2 0 0 cm BI /W 2 /H 1 /CS /G /BPC 8 ID \x00\xff EI Q";
    let result = clean_content(content, Limits::default()).unwrap();
    assert!(result.data.windows(4).any(|w| w == b"\x00\xff\nE"));
    let again = clean_content(&result.data, Limits::default()).unwrap();
    assert_eq!(again.data, result.data);
}

// A page with two content streams that only make sense joined (the operands
// of an operation in the first, its operator in the second), fonts and images
// it doesn't use, a form that draws its own content, and a form without
// resources, which uses the page's.
fn sample(form_without_resources: bool) -> Vec<u8> {
    let page_xobjects = if form_without_resources {
        "/Fm1 10 0 R /Fm2 12 0 R /Unused 11 0 R"
    } else {
        "/Fm1 10 0 R /Unused 11 0 R"
    };
    let draw_second = if form_without_resources {
        "/Fm2 Do"
    } else {
        ""
    };
    file_with(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string()),
        (
            3,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents [4 0 R 5 0 R] \
                 /Resources << /Font << /F1 6 0 R /F2 7 0 R >> /XObject << {page_xobjects} >> \
                 /ExtGState << /G1 << /CA .5 >> >> /ColorSpace << /DefaultRGB /DeviceRGB /Cs9 /DeviceGray >> >> >>"
            ),
        ),
        (
            4,
            stream_object("", "q 1 0 0 1 0 0 cm 0 0 1 rg 0 0 1 rg 10 10 50"),
        ),
        (
            5,
            stream_object(
                "",
                &format!(
                    "50 re f Q q Q BT /F1 14 Tf 70 40 Td (Cleaned page) Tj ET /Fm1 Do {draw_second}"
                ),
            ),
        ),
        (
            6,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ),
        (
            7,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".to_string(),
        ),
        (
            10,
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [0 0 200 100] \
                 /Resources << /Font << /F1 6 0 R /F9 7 0 R >> >>",
                "q 1 0 0 rg 1 0 0 rg 150 10 30 30 re f Q q Q",
            ),
        ),
        (
            11,
            stream_object(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8",
                "x",
            ),
        ),
        (
            12,
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [0 0 200 100]",
                "BT /F2 10 Tf 10 80 Td (From the page) Tj ET",
            ),
        ),
    ])
}

fn clean(data: &[u8]) -> (Vec<u8>, CleanReport) {
    let mut document = Document::open(data).unwrap();
    let mut editor = Editor::new(&mut document).unwrap();
    let report = editor.clean_content().unwrap();
    (editor.save().unwrap(), report)
}

fn render(data: &[u8]) -> Vec<[u8; 4]> {
    let mut document = Document::open(data).unwrap();
    let page = document.page(0).unwrap().clone();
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

fn text(data: &[u8]) -> String {
    let mut document = Document::open(data).unwrap();
    document_text(&mut document).remove(0).text
}

fn has(data: &[u8], word: &str) -> bool {
    data.windows(word.len()).any(|w| w == word.as_bytes())
}

#[test]
fn pages_and_forms_are_cleaned_and_look_the_same() {
    let data = sample(false);
    let (out, report) = clean(&data);
    // The page's joined streams and the form.
    assert_eq!(report.streams, 2);
    // Page: the identity matrix, a color, an empty save and restore. Form: a
    // color, an empty save and restore.
    assert_eq!(report.operations, 7);
    // Page: F2, the unused image, the graphics state and Cs9; the form's two
    // fonts, which it doesn't use.
    assert_eq!(report.resources, 6);
    assert!(render(&data) == render(&out));
    assert_eq!(text(&data), text(&out));
    assert!(has(&out, "/DefaultRGB"));
    assert!(!has(&out, "/Cs9"));
    assert!(!has(&out, "/Unused"));
    assert!(!has(&out, "/F9"));
}

#[test]
fn resources_a_form_takes_from_the_page_stay() {
    let data = sample(true);
    let (out, report) = clean(&data);
    // Only the form's own fonts.
    assert_eq!(report.resources, 2);
    assert!(has(&out, "/F2"));
    assert!(render(&data) == render(&out));
    assert_eq!(text(&data), text(&out));
}

#[test]
fn cleaning_twice_changes_nothing_more() {
    let (once, _) = clean(&sample(false));
    let (_, report) = clean(&once);
    assert_eq!(report, CleanReport::default());
}

#[test]
fn new_objects_dont_take_the_numbers_of_missing_ones() {
    // A cut file: page 2's content is object 7, which isn't there, and the
    // table and /Size end just before it. The new content of page 1 must not
    // become page 2's.
    let data = file_with(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_string(),
        ),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 5 0 R \
             /Resources << /Font << /F1 6 0 R >> >> >>"
                .to_string(),
        ),
        (
            4,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 7 0 R >>".to_string(),
        ),
        (
            5,
            stream_object(
                "",
                "BT /F1 12 Tf 1 0 0 1 0 0 cm 10 10 Td (First page) Tj ET",
            ),
        ),
        (
            6,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ),
    ]);
    let (out, report) = clean(&data);
    assert_eq!(report.streams, 1);
    let document = Document::open(&out).unwrap();
    assert!(matches!(
        document.page(1).unwrap().attribute("Contents"),
        None | Some(ozaru_engine::syntax::Object::Null)
    ));
}

#[test]
fn content_whose_inline_image_would_no_longer_end_is_left_as_it_is() {
    // The spaces keep the bytes of the text out of what the reader looks at
    // to see that `EI` ends the image.
    let mut content = b"BI /W 1 /H 1 /BPC 8 /CS /G ID x EI".to_vec();
    content.extend_from_slice(&[b' '; 40]);
    content.extend_from_slice("BT (ñandú) Tj ET".as_bytes());
    assert!(clean_content(&content, Limits::default()).is_none());
    // With plain text after it, it is cleaned.
    let plain = b"BI /W 1 /H 1 /BPC 8 /CS /G ID x EI    BT (a) Tj ET";
    assert!(clean_content(plain, Limits::default()).is_some());
}

#[test]
fn content_whose_inline_image_could_end_at_two_places_is_left_as_it_is() {
    // The first `EI` isn't taken for the end because of the bytes after it,
    // which cleaning could change.
    let content = b"BI /W 1 /H 1 /BPC 8 /CS /G ID x EI \x80 EI Q";
    assert!(clean_content(content, Limits::default()).is_none());
}

#[test]
fn content_of_too_many_operations_is_left_as_it_is() {
    let limits = Limits {
        max_content_operations: 40,
        ..Limits::default()
    };
    assert!(clean_content(&b"0 0 m S ".repeat(4), limits).is_some());
    assert!(clean_content(&b"0 0 m S ".repeat(40), limits).is_none());
}

#[test]
fn cleaned_content_doesnt_keep_the_room_of_the_original() {
    let mut content = vec![b' '; 1 << 20];
    content.extend_from_slice(b"0 0 m S");
    let cleaned = clean_content(&content, Limits::default()).unwrap();
    assert!(cleaned.data.capacity() < 1024);
}
