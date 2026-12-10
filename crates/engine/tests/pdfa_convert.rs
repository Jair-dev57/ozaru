//! Converting to PDF/A: the files of `corpus/pdfa.py`, each breaking one rule,
//! made PDF/A where the rule can be met without changing how the pages look.

use ozaru_engine::Document;
use ozaru_engine::standards::{PdfaConversion, PdfaLevel, check_pdfa, convert_to_pdfa};

fn convert(name: &str, level: &str) -> PdfaConversion {
    let path = format!("{}/tests/files/{name}", env!("CARGO_MANIFEST_DIR"));
    let data = std::fs::read(path).unwrap();
    let mut document = Document::open(&data).unwrap();
    convert_to_pdfa(&mut document, PdfaLevel::parse(level).unwrap()).unwrap()
}

fn rules(conversion: &PdfaConversion) -> Vec<&str> {
    conversion.report.failures.iter().map(|f| f.rule).collect()
}

fn changed(conversion: &PdfaConversion, change: &str) -> usize {
    conversion
        .changes
        .iter()
        .find(|(name, _)| *name == change)
        .map_or(0, |(_, count)| *count)
}

#[test]
fn what_can_be_fixed_is_fixed() {
    for name in [
        "action",
        "after-end",
        "annotation-print",
        "blending-space",
        "device-colour",
        "embedded-file",
        "font-not-embedded",
        "form-action",
        "image",
        "implicit-gray",
        "lzw-data",
        "need-appearances",
        "object-header",
        "pdfa-identification",
        "resources",
        "signature",
        "stream-length",
        "symbolic-encoding",
        "trailer-id",
        "transfer-function",
        "unnamed-file",
    ] {
        let conversion = convert(&format!("pdfa/{name}.pdf"), "2b");
        assert!(
            conversion.report.is_compliant(),
            "{name}: {:?}",
            conversion.report.failures
        );
        assert_eq!(conversion.report.claimed.as_deref(), Some("PDF/A-2b"));
        // The report is the check of the file written.
        let mut written = Document::open(&conversion.data).unwrap();
        assert!(check_pdfa(&mut written, None).is_compliant(), "{name}");
    }
    for name in ["info-xmp", "pdfa-1b"] {
        let conversion = convert(&format!("pdfa/{name}.pdf"), "1b");
        assert!(
            conversion.report.is_compliant(),
            "{name}: {:?}",
            conversion.report.failures
        );
    }
}

#[test]
fn what_cant_be_fixed_stays_in_the_report() {
    for (name, level, expected) in [
        ("transparency", "1b", vec!["transparency"]),
        ("undefined-operator", "2b", vec!["undefined-operator"]),
        ("compatibility", "2b", vec!["undefined-operator"]),
        ("composite-font", "2b", vec!["font"]),
        ("limits", "2b", vec!["limits"]),
    ] {
        let conversion = convert(&format!("pdfa/{name}.pdf"), level);
        assert_eq!(rules(&conversion), expected, "{name}");
    }
    // Level a asks for tags the conversion can't make.
    let conversion = convert("pdfa/pdfa-2b.pdf", "2a");
    assert_eq!(rules(&conversion), ["not-tagged"]);
}

#[test]
fn the_changes_say_what_was_done() {
    for (name, change) in [
        ("font-not-embedded", "fonts-embedded"),
        ("action", "actions"),
        ("form-action", "actions"),
        ("lzw-data", "lzw"),
        ("signature", "signatures"),
        ("annotation-print", "annotations"),
        ("device-colour", "output-intent"),
        ("transfer-function", "graphics-states"),
        ("image", "images"),
        ("need-appearances", "interactive-form"),
        ("resources", "resources"),
        ("symbolic-encoding", "fonts"),
        ("embedded-file", "attachments"),
    ] {
        let conversion = convert(&format!("pdfa/{name}.pdf"), "2b");
        assert_eq!(
            changed(&conversion, change),
            1,
            "{name}: {:?}",
            conversion.changes
        );
        assert_eq!(changed(&conversion, "metadata"), 1);
    }
}

#[test]
fn a_pdfa_1_file_is_pdf_1_4_without_object_streams() {
    let conversion = convert("pdfa/pdfa-2b.pdf", "1b");
    assert!(conversion.data.starts_with(b"%PDF-1.4\n"));
    assert!(!conversion.data.windows(7).any(|w| w == b"/ObjStm"));
    assert!(
        conversion.report.is_compliant(),
        "{:?}",
        conversion.report.failures
    );
    assert_eq!(conversion.report.claimed.as_deref(), Some("PDF/A-1b"));
}

#[test]
fn levels_u_and_3_are_met_too() {
    // The fonts embedded map their text to Unicode.
    let conversion = convert("pdfa/font-not-embedded.pdf", "2u");
    assert!(
        conversion.report.is_compliant(),
        "{:?}",
        conversion.report.failures
    );
    // Part 3 keeps an attached file of any kind, described.
    let conversion = convert("pdfa/unnamed-file.pdf", "3b");
    assert!(
        conversion.report.is_compliant(),
        "{:?}",
        conversion.report.failures
    );
    assert_eq!(changed(&conversion, "attachments"), 0);
    assert_eq!(changed(&conversion, "attachments-described"), 1);
}

#[test]
fn converting_again_only_writes_the_metadata() {
    let first = convert("pdfa/font-not-embedded.pdf", "2b");
    let mut document = Document::open(&first.data).unwrap();
    let second = convert_to_pdfa(&mut document, PdfaLevel::parse("2b").unwrap()).unwrap();
    assert_eq!(second.changes, [("metadata", 1)]);
    assert!(second.report.is_compliant());
}

#[test]
fn the_document_information_is_in_the_metadata() {
    let conversion = convert("pdfa/info-xmp.pdf", "1b");
    let xml = String::from_utf8_lossy(&conversion.data);
    assert!(xml.contains("<rdf:li xml:lang=\"x-default\">PDF/A sample changed</rdf:li>"));
    assert!(xml.contains("<xmp:CreateDate>2026-12-10T12:00:00Z</xmp:CreateDate>"));
    assert!(xml.contains("<pdfaid:part>1</pdfaid:part>"));
}
