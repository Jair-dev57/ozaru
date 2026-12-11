//! PDF/UA checks on the files of `corpus/pdfua.py`: a PDF/UA-1 file written
//! by hand, and copies that each break the rule they are named after. veraPDF
//! 1.30 (PDF/UA-1 profile) finds the same: nothing in the first, and in each
//! copy the clause given here.

use ozaru_engine::Document;
use ozaru_engine::standards::{Report, check_pdfua};

fn check(name: &str) -> Report {
    let path = format!("{}/tests/files/{name}", env!("CARGO_MANIFEST_DIR"));
    let data = std::fs::read(path).unwrap();
    let mut document = Document::open(&data).unwrap();
    check_pdfua(&mut document)
}

fn rules(report: &Report) -> Vec<&str> {
    report.failures.iter().map(|failure| failure.rule).collect()
}

#[test]
fn a_pdfua_file_passes() {
    let report = check("pdfua/pdfua.pdf");
    assert_eq!(report.standard, "PDF/UA-1");
    assert_eq!(report.claimed.as_deref(), Some("PDF/UA-1"));
    assert!(report.is_compliant(), "{:?}", report.failures);
}

#[test]
fn each_rule_broken_is_found() {
    for (name, clause) in [
        ("annotation-alt", "7.18.1"),
        ("artifact-in-tags", "7.1"),
        ("display-title", "7.1"),
        ("figure-alt", "7.3"),
        ("headings", "7.4"),
        ("language", "7.2"),
        ("list-structure", "7.2"),
        ("note-id", "7.9"),
        ("not-tagged", "6.2"),
        ("pdfua-identification", "5"),
        ("role-map", "7.1"),
        ("structure-type", "7.1"),
        ("suspects", "7.1"),
        ("tab-order", "7.18.3"),
        ("table-headers", "7.5"),
        ("table-structure", "7.2"),
        ("title", "7.1"),
        ("untagged-content", "7.1"),
    ] {
        let report = check(&format!("pdfua/{name}.pdf"));
        let found = rules(&report);
        assert!(
            !found.is_empty()
                && found.iter().all(|rule| *rule == name
                    // A cell out of its row also leaves the rows uneven, and
                    // a link without a description breaks the rule on links
                    // too, as veraPDF finds.
                    || (name, *rule) == ("table-structure", "table-regular")
                    || (name, *rule) == ("annotation-alt", "link")),
            "{name}: {:?}",
            report.failures
        );
        assert_eq!(report.failures[0].clause, clause, "{name}");
    }
}

#[test]
fn what_is_wrong_says_where() {
    let report = check("pdfua/figure-alt.pdf");
    let failure = &report.failures[0];
    assert_eq!(
        failure.message,
        "A figure has no alternate description (/Alt) or actual text"
    );
    assert_eq!(failure.object.map(|id| id.number), Some(24));
    let report = check("pdfua/untagged-content.pdf");
    assert_eq!(report.failures[0].page, Some(0));
}

#[test]
fn untagged_files_fail_on_tags_and_fonts() {
    // A PDF/A file with no tags: not tagged, no language known, its content
    // in no tag; its font is embedded, so no font rule.
    let report = check("pdfa/pdfa-2b.pdf");
    let found = rules(&report);
    for rule in ["not-tagged", "untagged-content", "pdfua-identification"] {
        assert!(found.contains(&rule), "{rule}: {found:?}");
    }
    assert!(!found.contains(&"font-not-embedded"));
    let report = check("pdfa/font-not-embedded.pdf");
    let failure = report
        .failures
        .iter()
        .find(|f| f.rule == "font-not-embedded")
        .unwrap();
    assert_eq!(failure.clause, "7.21.4.1");
}
