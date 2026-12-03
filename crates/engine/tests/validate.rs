//! Validating: every part of a file read, and what is wrong reported with
//! how serious it is and where.

use ozaru_engine::Document;
use ozaru_engine::validate::{Severity, ValidationReport, validate};
use ozaru_engine::writer::{Editor, SaveOptions};

mod common;
use common::{file_with, one_page, stream_object};

fn checked(data: &[u8]) -> ValidationReport {
    let mut document = Document::open(data).unwrap();
    validate(&mut document)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn codes(report: &ValidationReport) -> Vec<&str> {
    report
        .issues
        .iter()
        .map(|issue| issue.code.as_str())
        .collect()
}

// One page with `extra` objects, the page's resources given by `resources`.
fn page_with(resources: &str, content: &str, extra: &[(u32, String)]) -> Vec<u8> {
    let mut objects = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string()),
        (
            3,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] \
                 /Resources << {resources} >> /Contents 4 0 R >>"
            ),
        ),
        (4, stream_object("", content)),
    ];
    objects.extend_from_slice(extra);
    file_with(&objects)
}

#[test]
fn a_sound_file_has_nothing_to_report() {
    let data = one_page("BT /F1 12 Tf 72 720 Td (Hello) Tj ET", "");
    let report = checked(&data);
    assert!(report.is_valid());
    assert!(report.issues.is_empty(), "{:?}", report.issues);
    assert_eq!(report.version, "1.7");
    assert_eq!(report.pages, 1);
    assert_eq!(report.objects, 6);
    assert!(!report.encrypted && !report.linearized);
}

#[test]
fn a_reference_to_a_missing_object_is_a_warning() {
    let data = page_with("", "", &[(5, "<< /Extra 99 0 R >>".to_string())]);
    // Object 5 isn't reachable, but it is in the file and read too.
    let report = checked(&data);
    assert!(report.is_valid());
    let issue = &report.issues[0];
    assert_eq!(
        (issue.code.as_str(), issue.severity, issue.object),
        ("MissingObject", Severity::Warning, Some(5))
    );
    assert!(issue.message.contains("object 99"));
}

#[test]
fn damaged_stream_data_is_an_error() {
    let mut damaged = vec![0x78, 0x9c];
    damaged.extend_from_slice(&[0xff; 12]);
    let data = page_with(
        "",
        "",
        &[(
            5,
            stream_object(
                "/Filter [/ASCIIHexDecode /FlateDecode]",
                &format!("{}>", hex(&damaged)),
            ),
        )],
    );
    let report = checked(&data);
    assert!(!report.is_valid());
    let issue = &report.issues[0];
    assert_eq!(issue.severity, Severity::Error);
    assert_eq!(issue.object, Some(5));
    assert!(matches!(
        issue.code.as_str(),
        "DamagedFlateData" | "DamagedStream"
    ));
}

#[test]
fn a_damaged_jpeg_image_is_an_error() {
    let jpeg = [0xff, 0xd8, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x01, 0x02];
    let data = page_with(
        "/XObject << /Im1 5 0 R >>",
        "q 10 0 0 10 0 0 cm /Im1 Do Q",
        &[(
            5,
            stream_object(
                "/Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceGray \
                 /BitsPerComponent 8 /Filter [/ASCIIHexDecode /DCTDecode]",
                &format!("{}>", hex(&jpeg)),
            ),
        )],
    );
    let report = checked(&data);
    assert!(!report.is_valid());
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == "DamagedImage" && issue.object == Some(5)),
        "{:?}",
        report.issues
    );
}

#[test]
fn a_sound_jpeg_image_is_fine() {
    let jpeg = std::fs::read("tests/files/jpeg/gray.jpg").unwrap();
    let data = page_with(
        "/XObject << /Im1 5 0 R >>",
        "q 10 0 0 10 0 0 cm /Im1 Do Q",
        &[(
            5,
            stream_object(
                "/Type /XObject /Subtype /Image /Width 16 /Height 16 /ColorSpace /DeviceGray \
                 /BitsPerComponent 8 /Filter [/ASCIIHexDecode /DCTDecode]",
                &format!("{}>", hex(&jpeg)),
            ),
        )],
    );
    let report = checked(&data);
    assert!(report.issues.is_empty(), "{:?}", report.issues);
}

#[test]
fn an_embedded_font_program_that_cant_be_read_is_an_error() {
    let data = page_with(
        "/Font << /F1 5 0 R >>",
        "BT /F1 12 Tf 10 10 Td (Hi) Tj ET",
        &[
            (
                5,
                "<< /Type /Font /Subtype /TrueType /BaseFont /Broken /FirstChar 72 \
                 /LastChar 105 /Widths [] /FontDescriptor 6 0 R >>"
                    .to_string(),
            ),
            (
                6,
                "<< /Type /FontDescriptor /FontName /Broken /Flags 32 \
                 /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 800 /Descent -200 \
                 /CapHeight 700 /StemV 80 /FontFile2 7 0 R >>"
                    .to_string(),
            ),
            (7, stream_object("", "this is not a font")),
        ],
    );
    let report = checked(&data);
    assert!(!report.is_valid());
    let issue = report
        .issues
        .iter()
        .find(|issue| issue.code == "DamagedFontProgram")
        .unwrap();
    assert_eq!(issue.object, Some(5));
    assert!(issue.message.contains("Broken"));
}

#[test]
fn content_with_errors_is_reported_on_its_page() {
    let data = page_with("", "BT /F9 12 Tf (no font) Tj ET", &[]);
    let report = checked(&data);
    let issue = report
        .issues
        .iter()
        .find(|issue| issue.code == "MissingFont")
        .unwrap();
    assert_eq!((issue.severity, issue.page), (Severity::Error, Some(0)));
}

#[test]
fn a_rebuilt_table_is_an_error() {
    let mut data = one_page("", "");
    let at = data.windows(9).rposition(|w| w == b"startxref").unwrap();
    data.truncate(at);
    data.extend_from_slice(b"startxref\n9999\n%%EOF\n");
    let report = checked(&data);
    assert!(!report.is_valid());
    assert_eq!(report.issues[0].code, "XrefRebuilt");
    assert_eq!(report.pages, 1);
}

#[test]
fn errors_come_before_warnings() {
    let data = page_with(
        "",
        "BT /F9 12 Tf (no font) Tj ET",
        &[(5, "<< /Extra 99 0 R >>".to_string())],
    );
    let report = checked(&data);
    let severities: Vec<Severity> = report.issues.iter().map(|issue| issue.severity).collect();
    let mut sorted = severities.clone();
    sorted.sort_by(|a, b| b.cmp(a));
    assert_eq!(severities, sorted);
    assert!(codes(&report).contains(&"MissingObject"));
}

#[test]
fn linearization_is_checked_against_the_file() {
    let data = one_page("BT /F1 12 Tf 72 720 Td (Hello) Tj ET", "");
    let mut document = Document::open(&data).unwrap();
    let options = SaveOptions {
        linearize: true,
        ..SaveOptions::default()
    };
    let (mut linearized, _) = Editor::new(&mut document)
        .unwrap()
        .save_with_options(&options)
        .unwrap();
    let report = checked(&linearized);
    assert!(report.linearized);
    assert!(report.issues.is_empty(), "{:?}", report.issues);

    // Bytes added after: the dictionary no longer matches.
    linearized.extend_from_slice(b"% changed\n");
    let report = checked(&linearized);
    assert!(!report.linearized);
    assert!(report.is_valid());
    assert_eq!(codes(&report), ["LinearizationOutdated"]);
}

#[test]
fn a_wrong_linearization_dictionary_is_reported() {
    let data = file_with(&[
        (
            1,
            "<< /Linearized 1 /L 99999 /H [0 0] /O 9 /E 0 /N 5 /T 0 >>".to_string(),
        ),
        (2, "<< /Type /Catalog /Pages 3 0 R >>".to_string()),
        (3, "<< /Type /Pages /Kids [4 0 R] /Count 1 >>".to_string()),
        (
            4,
            "<< /Type /Page /Parent 3 0 R /MediaBox [0 0 10 10] >>".to_string(),
        ),
    ]);
    // Its /L is wrong for this file: the length is set to match, so that the
    // other entries are checked.
    let length = data.len();
    let text = String::from_utf8(data).unwrap();
    let padded = format!("{length:<5}");
    let fixed = text.replacen("/L 99999", &format!("/L {padded}"), 1);
    let fixed = fixed.replacen("/Root 1 0 R", "/Root 2 0 R", 1);
    let report = checked(fixed.as_bytes());
    assert!(!report.linearized);
    let issue = &report.issues[0];
    assert_eq!(issue.code, "BrokenLinearization");
    assert!(issue.message.contains("/N") && issue.message.contains("/H"));
}
