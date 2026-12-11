//! The structure tree of tagged files: `files/tags/tagged.pdf` is made by
//! `corpus/tags.py`, and Poppler's `pdfinfo -struct-text` reads the same tree.

use std::collections::HashSet;

use ozaru_engine::Document;
use ozaru_engine::base::ErrorKind;
use ozaru_engine::document::{TagElement, TagNode, read_tags};
use ozaru_engine::syntax::{Object, ObjectId};
use ozaru_engine::text::{element_text, tag_texts};
use ozaru_engine::writer::{Editor, TagChanges};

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

// The text of each top element's children, by kind, as `(kind, page, text)`.
fn parts(data: &[u8]) -> Vec<(String, Option<usize>, String)> {
    let mut document = Document::open(data).unwrap();
    let tags = read_tags(&mut document).unwrap();
    assert!(!tags.truncated);
    let texts = tag_texts(&mut document, &tags);
    let mut found = Vec::new();
    for root in &tags.roots {
        for part in elements(root) {
            let page = part.content().first().map(|(page, _)| *page);
            found.push((part.kind.clone(), page, element_text(part, &texts)));
        }
    }
    found
}

fn resolve(document: &mut Document<'_>, value: &Object) -> Object {
    match value {
        Object::Reference(id) => document.resolver().resolve(*id).unwrap().as_ref().clone(),
        other => other.clone(),
    }
}

// Whether element `element` has, among its kids, `wanted`: an MCID of `page`
// or an object.
fn owns(document: &mut Document<'_>, element: ObjectId, page: ObjectId, wanted: &Object) -> bool {
    let element = resolve(document, &Object::Reference(element));
    let element = element.as_dictionary().unwrap();
    let own_page = element.get("Pg").and_then(Object::as_reference);
    let kids = match resolve(document, element.get("K").unwrap_or(&Object::Null)) {
        Object::Array(items) => items,
        other => vec![other],
    };
    kids.iter().any(|kid| {
        let kid = resolve(document, kid);
        match (&kid, wanted) {
            (Object::Integer(mcid), Object::Integer(want)) => {
                mcid == want && own_page == Some(page)
            }
            (Object::Dictionary(kid), Object::Integer(want)) => {
                kid.get("MCID").and_then(Object::as_integer) == Some(*want)
                    && kid.get("Pg").and_then(Object::as_reference).or(own_page) == Some(page)
            }
            (Object::Dictionary(kid), Object::Reference(object)) => {
                kid.get("Obj").and_then(Object::as_reference) == Some(*object)
            }
            _ => false,
        }
    })
}

// Checks that the parent tree takes each MCID of each page, and each
// annotation, back to the element that has it, with a key of its own.
fn check_parent_tree(data: &[u8]) -> (usize, usize) {
    let (mut contents, mut objects) = (0, 0);
    let mut document = Document::open(data).unwrap();
    let catalog = document.catalog().dictionary().clone();
    let root = resolve(&mut document, catalog.get("StructTreeRoot").unwrap());
    let root = root.as_dictionary().unwrap().clone();
    let tree = resolve(&mut document, root.get("ParentTree").unwrap());
    let nums = tree
        .as_dictionary()
        .unwrap()
        .get("Nums")
        .unwrap()
        .as_array()
        .unwrap()
        .to_vec();
    let entry = |key: i64| {
        nums.chunks(2)
            .find(|pair| pair[0].as_integer() == Some(key))
            .map(|pair| pair[1].clone())
    };
    let next = root
        .get("ParentTreeNextKey")
        .and_then(Object::as_integer)
        .unwrap();
    let mut keys = HashSet::new();
    let pages: Vec<_> = document.pages().to_vec();
    for page in &pages {
        let id = page.id().unwrap();
        if let Some(key) = page
            .dictionary()
            .get("StructParents")
            .and_then(Object::as_integer)
        {
            assert!(keys.insert(key) && key < next, "key {key} again");
            let items = resolve(&mut document, &entry(key).unwrap());
            for (mcid, element) in items.as_array().unwrap().iter().enumerate() {
                if let Some(element) = element.as_reference() {
                    let mcid = Object::Integer(mcid as i64);
                    assert!(
                        owns(&mut document, element, id, &mcid),
                        "MCID {mcid:?} of {id:?}"
                    );
                    contents += 1;
                }
            }
        }
        let annotations = resolve(
            &mut document,
            page.dictionary().get("Annots").unwrap_or(&Object::Null),
        );
        for annotation in annotations.as_array().unwrap_or_default() {
            let object = resolve(&mut document, annotation);
            if let Some(key) = object
                .as_dictionary()
                .unwrap()
                .get("StructParent")
                .and_then(Object::as_integer)
            {
                assert!(keys.insert(key) && key < next, "key {key} again");
                let element = entry(key).unwrap().as_reference().unwrap();
                assert!(owns(&mut document, element, id, annotation));
                objects += 1;
            }
        }
    }
    (contents, objects)
}

#[test]
fn entries_of_a_tag_are_changed() {
    let data = file("tags/tagged.pdf");
    let mut document = Document::open(&data).unwrap();
    let tags = read_tags(&mut document).unwrap();
    let figure = elements(&tags.roots[0])[2].id.unwrap();
    let heading = elements(&tags.roots[0])[0].id.unwrap();
    let page = document.page(0).unwrap().id().unwrap();
    let mut editor = Editor::new(&mut document).unwrap();
    let alt = TagChanges {
        alt: Some(Some("Logotipo azul".into())),
        language: Some(Some("es".into())),
        ..TagChanges::default()
    };
    editor.set_tag(figure, &alt).unwrap();
    let untitled = TagChanges {
        title: Some(None),
        ..TagChanges::default()
    };
    editor.set_tag(heading, &untitled).unwrap();
    let error = editor.set_tag(page, &alt).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotATag);
    editor.set_language(Some("en-GB")).unwrap();
    let saved = editor.save_incremental().unwrap();

    let mut document = Document::open(&saved).unwrap();
    let tags = read_tags(&mut document).unwrap();
    assert_eq!(tags.language.as_deref(), Some("en-GB"));
    let parts = elements(&tags.roots[0]);
    assert_eq!(parts[2].alt.as_deref(), Some("Logotipo azul"));
    assert_eq!(parts[2].language.as_deref(), Some("es"));
    assert_eq!(parts[0].title, None);
}

#[test]
fn pages_left_out_take_their_tags() {
    let data = file("tags/tagged.pdf");
    let mut document = Document::open(&data).unwrap();
    let mut editor = Editor::new(&mut document).unwrap();
    editor.select_pages(&[1]).unwrap();
    let saved = editor.save().unwrap();
    assert_eq!(
        parts(&saved),
        vec![(
            "P".to_string(),
            Some(0),
            "Text of the second page.".to_string()
        )]
    );
    check_parent_tree(&saved);

    // The first page keeps all but the last paragraph, and its link.
    let mut document = Document::open(&data).unwrap();
    let mut editor = Editor::new(&mut document).unwrap();
    editor.select_pages(&[0]).unwrap();
    let saved = editor.save().unwrap();
    let kinds: Vec<_> = parts(&saved).into_iter().map(|(kind, _, _)| kind).collect();
    assert_eq!(
        kinds,
        ["H1", "P", "Figure", "Table", "L", "Link", "Span", "Span"]
    );
    let (contents, objects) = check_parent_tree(&saved);
    assert!(contents >= 10 && objects == 1, "{contents} {objects}");
}

#[test]
fn joined_documents_join_their_tags() {
    let data = file("tags/tagged.pdf");
    let mut first = Document::open(&data).unwrap();
    let mut second = Document::open(&data).unwrap();
    let mut editor = Editor::new(&mut first).unwrap();
    editor.import_pages(&mut second, &[0, 1]).unwrap();
    let saved = editor.save().unwrap();
    let joined = parts(&saved);
    // One `Document`, with the elements of both in page order.
    assert_eq!(joined.len(), 18);
    assert_eq!(
        joined[9],
        ("H1".to_string(), Some(2), "Annual report".to_string())
    );
    assert_eq!(joined[17].2, "Text of the second page.");
    let (contents, objects) = check_parent_tree(&saved);
    assert!(contents >= 20 && objects == 2, "{contents} {objects}");

    // Pages put first bring their tags first.
    let mut first = Document::open(&data).unwrap();
    let mut second = Document::open(&data).unwrap();
    let mut editor = Editor::new(&mut first).unwrap();
    editor.insert_pages(0, &mut second, &[1]).unwrap();
    let saved = editor.save().unwrap();
    let joined = parts(&saved);
    assert_eq!(
        joined[0],
        (
            "P".to_string(),
            Some(0),
            "Text of the second page.".to_string()
        )
    );
    assert_eq!(joined[1].0, "H1");
    check_parent_tree(&saved);

    // Into a document without tags, they come with a tree of their own.
    let plain = file("report-flate.pdf");
    let mut first = Document::open(&plain).unwrap();
    let mut second = Document::open(&data).unwrap();
    let pages = first.page_count();
    let mut editor = Editor::new(&mut first).unwrap();
    editor.import_pages(&mut second, &[0]).unwrap();
    let saved = editor.save().unwrap();
    let joined = parts(&saved);
    assert_eq!(
        joined[0],
        ("H1".to_string(), Some(pages), "Annual report".to_string())
    );
    check_parent_tree(&saved);
}
