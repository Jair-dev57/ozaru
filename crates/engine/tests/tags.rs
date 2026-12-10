//! The structure tree of tagged files: `files/tags/tagged.pdf` is made by
//! `corpus/tags.py`, and Poppler's `pdfinfo -struct-text` reads the same tree.

use ozaru_engine::Document;
use ozaru_engine::document::{TagElement, TagNode, read_tags};
use ozaru_engine::text::{element_text, tag_texts};

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/files/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn elements(element: &TagElement) -> Vec<&TagElement> {
    element
        .children
        .iter()
        .filter_map(|node| match node {
            TagNode::Element(e) => Some(e),
            _ => None,
        })
        .collect()
}

// The tree as Poppler prints it: each element's kind, indented.
fn outline(element: &TagElement, depth: usize, out: &mut Vec<String>) {
    out.push(format!("{}{}", "  ".repeat(depth), element.kind));
    for child in elements(element) {
        outline(child, depth + 1, out);
    }
}

#[test]
fn the_tree_is_read() {
    let data = file("tags/tagged.pdf");
    let mut document = Document::open(&data).unwrap();
    let tags = read_tags(&mut document).unwrap();
    assert!(tags.marked && !tags.truncated);
    assert_eq!(tags.language.as_deref(), Some("es-CO"));
    assert_eq!(tags.roots.len(), 1);
    let mut lines = Vec::new();
    outline(&tags.roots[0], 0, &mut lines);
    let expected = "Document|  H1|  P|  Figure|  Table|    TR|      TH|      TH|    TR|      TD|      TD|  L|    LI|      Lbl|      LBody|  Link|  Span|  Span|  P";
    assert_eq!(lines.join("|"), expected);

    let parts = elements(&tags.roots[0]);
    assert_eq!(
        (parts[0].tag.as_str(), parts[0].kind.as_str()),
        ("Heading1", "H1")
    );
    assert_eq!(parts[0].title.as_deref(), Some("Title"));
    assert_eq!(parts[1].language.as_deref(), Some("en-US"));
    assert_eq!(parts[2].alt.as_deref(), Some("A blue square, the logo"));
    assert_eq!(
        parts[7].expansion.as_deref(),
        Some("Universal Accessibility")
    );
    // The last paragraph says its page only on its marked-content reference.
    assert_eq!(parts[8].page, None);
    assert_eq!(parts[8].content(), vec![(1, 0)]);
    assert!(matches!(
        parts[5].children[1],
        TagNode::Object { page: Some(0), .. }
    ));
}

#[test]
fn the_text_follows_the_tags() {
    let data = file("tags/tagged.pdf");
    let mut document = Document::open(&data).unwrap();
    let tags = read_tags(&mut document).unwrap();
    let texts = tag_texts(&mut document, &tags);
    let text = element_text(&tags.roots[0], &texts);
    assert_eq!(
        text,
        "Annual report\nFirst piece of the paragraph, Second piece of the paragraph.\n\
         Name\tAmount\nAda\t42\n1. First item\nVisit the site ozaru PDF/UA\nText of the second page."
    );
    // The page header is an artifact: no element has it.
    assert!(!text.contains("header"));
}

#[test]
fn a_document_without_tags_has_none() {
    let data = file("report-flate.pdf");
    let mut document = Document::open(&data).unwrap();
    assert!(read_tags(&mut document).is_none());
}

#[test]
fn a_tree_that_loops_is_cut() {
    let data = file("tags/tagged.pdf");
    // The list's item points back at the document.
    let looped = String::from_utf8_lossy(&data)
        .replace("/K [48 0 R 49 0 R]", "/K [48 0 R 31 0 R]")
        .into_bytes();
    let mut document = Document::open(&looped).unwrap();
    let tags = read_tags(&mut document).unwrap();
    assert!(tags.truncated);
}
