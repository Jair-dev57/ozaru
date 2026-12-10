//! PDF/A checks on the files of `corpus/pdfa.py`: a PDF/A-2b file written by
//! hand, and copies that each break the rule they are named after.

use ozaru_engine::Document;
use ozaru_engine::standards::{PdfaLevel, Report, check_pdfa};

fn check(name: &str, level: Option<&str>) -> Report {
    let path = format!("{}/tests/files/{name}", env!("CARGO_MANIFEST_DIR"));
    let data = std::fs::read(path).unwrap();
    let mut document = Document::open(&data).unwrap();
    check_pdfa(&mut document, level.and_then(PdfaLevel::parse))
}

fn rules(report: &Report) -> Vec<&str> {
    report.failures.iter().map(|failure| failure.rule).collect()
}

#[test]
fn levels_are_read() {
    let two_b = PdfaLevel {
        part: 2,
        conformance: 'b',
    };
    for text in ["2b", "2B", "PDF/A-2b", "pdfa-2b", " pdf/a2B "] {
        assert_eq!(PdfaLevel::parse(text), Some(two_b), "{text}");
    }
    assert_eq!(PdfaLevel::parse("1u"), None);
    assert_eq!(PdfaLevel::parse("4"), None);
    assert_eq!(PdfaLevel::parse("2x"), None);
    assert_eq!(two_b.to_string(), "PDF/A-2b");
}

#[test]
fn a_pdfa_file_passes() {
    for (name, standard) in [("pdfa-2b", "PDF/A-2b"), ("pdfa-1b", "PDF/A-1b")] {
        let report = check(&format!("pdfa/{name}.pdf"), None);
        assert_eq!(report.standard, standard);
        assert_eq!(report.claimed.as_deref(), Some(standard));
        assert!(report.is_compliant(), "{name}: {:?}", report.failures);
    }
    // Part 3 asks the same of a file without attachments, but the metadata
    // says part 2.
    let report = check("pdfa/pdfa-2b.pdf", Some("3b"));
    assert_eq!(rules(&report), ["pdfa-identification"]);
}

#[test]
fn each_rule_broken_is_found() {
    for name in [
        "action",
        "after-end",
        "annotation-print",
        "device-colour",
        "embedded-file",
        "font-not-embedded",
        "image",
        "info-xmp",
        "lzw",
        "need-appearances",
        "object-header",
        "pdfa-identification",
        "resources",
        "stream-length",
        "trailer-id",
        "transfer-function",
        "transparency",
        "undefined-operator",
    ] {
        let report = check(&format!("pdfa/{name}.pdf"), None);
        assert_eq!(rules(&report), [name], "{:?}", report.failures);
        assert_eq!(report.failures[0].count, 1);
    }
}

// Rules veraPDF showed were missed at first: each file is broken as
// veraPDF 1.30 says.
#[test]
fn rules_found_against_verapdf() {
    for (name, expected, clause) in [
        ("compatibility", vec!["undefined-operator"], "6.2.2"),
        ("implicit-gray", vec!["device-colour"], "6.2.4.3"),
        (
            "blending-space",
            vec!["transparency", "device-colour"],
            "6.2.10",
        ),
        (
            "unnamed-file",
            vec!["embedded-file", "embedded-file"],
            "6.8",
        ),
        ("object-header", vec!["object-header"], "6.1.9"),
        ("composite-font", vec!["font", "font"], "6.2.11"),
        ("symbolic-encoding", vec!["font"], "6.2.11"),
        ("lzw-data", vec!["lzw"], "6.1.7.2"),
        ("form-action", vec!["form-action"], "6.4.1"),
        ("limits", vec!["limits"], "6.1.13"),
        ("signature", vec!["signature"], "6.4.3"),
    ] {
        let report = check(&format!("pdfa/{name}.pdf"), None);
        assert_eq!(rules(&report), expected, "{name}: {:?}", report.failures);
        assert_eq!(report.failures[0].clause, clause, "{name}");
    }
    let report = check("pdfa/implicit-gray.pdf", None);
    assert!(report.failures[0].message.contains("DeviceGray"));
    // The same rules carry the clauses of part 1 when checked so.
    let report = check("pdfa/info-xmp.pdf", None);
    assert_eq!(report.failures[0].clause, "6.7.3");
    let report = check("pdfa/font-not-embedded.pdf", Some("1b"));
    let failure = report
        .failures
        .iter()
        .find(|f| f.rule == "font-not-embedded")
        .unwrap();
    assert_eq!(failure.clause, "6.3.4");
}

#[test]
fn what_is_on_a_page_says_so() {
    let report = check("pdfa/font-not-embedded.pdf", None);
    let failure = &report.failures[0];
    assert_eq!(failure.page, Some(0));
    assert_eq!(failure.message, "The font Helvetica isn't embedded");
    assert_eq!(failure.object.map(|id| id.number), Some(5));
}

#[test]
fn transparency_is_allowed_from_part_2() {
    let report = check("pdfa/transparency.pdf", Some("1b"));
    assert_eq!(rules(&report), ["transparency"]);
    let report = check("pdfa/transparency.pdf", Some("2b"));
    assert_eq!(rules(&report), ["pdfa-identification"]);
}

#[test]
fn the_levels_u_and_a_ask_more() {
    // The text maps to Unicode, but the metadata says level b.
    let report = check("pdfa/pdfa-2b.pdf", Some("2u"));
    assert_eq!(rules(&report), ["pdfa-identification"]);
    let report = check("pdfa/pdfa-2b.pdf", Some("2a"));
    assert_eq!(rules(&report), ["pdfa-identification", "not-tagged"]);
    // A tagged file, though not PDF/A: its tags are fine.
    let report = check("tags/tagged.pdf", Some("2a"));
    let found = rules(&report);
    assert!(!found.contains(&"not-tagged") && !found.contains(&"structure-type"));
    assert!(!found.contains(&"language"));
    assert!(found.contains(&"font-not-embedded") && found.contains(&"metadata"));
}

#[test]
fn a_file_that_says_nothing_is_checked_as_2b() {
    let report = check("report-flate.pdf", None);
    assert_eq!(report.standard, "PDF/A-2b");
    assert_eq!(report.claimed, None);
    assert!(rules(&report).contains(&"pdfa-identification"));
}
