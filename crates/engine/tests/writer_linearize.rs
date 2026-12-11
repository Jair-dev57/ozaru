//! Saving linearized, for fast web view (ISO 32000-2, Annex F): the first
//! page first, a hint table of where every page is, and the pages drawn as
//! they were.

use ozaru_engine::Document;
use ozaru_engine::render::{RenderOptions, render_page};
use ozaru_engine::syntax::{Dictionary, Object, ObjectId};
use ozaru_engine::text::document_text;
use ozaru_engine::writer::{Editor, SaveOptions, SaveReport};
use ozaru_engine::xref::XrefEntry;

mod common;
use common::{file_with, stream_object};

// Three pages: the first with a font of its own and a thumbnail, the other
// two sharing a font. Bookmarks point at the second page, and the catalog
// has `extra` added.
fn sample(extra: &str) -> Vec<u8> {
    let page = |contents: u32, font: u32, more: &str| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents {contents} 0 R \
             /Resources << /Font << /F1 {font} 0 R >> >> {more} >>"
        )
    };
    let content = |text: &str| stream_object("", &format!("BT /F1 18 Tf 30 150 Td ({text}) Tj ET"));
    file_with(&[
        (
            1,
            format!("<< /Type /Catalog /Pages 2 0 R /Outlines 40 0 R {extra} >>"),
        ),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_string(),
        ),
        (3, page(10, 21, "/Thumb 60 0 R")),
        (4, page(11, 20, "")),
        (5, page(12, 20, "")),
        (10, content("The first page")),
        (11, content("The second page")),
        (12, content("The third page")),
        (
            20,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ),
        (
            21,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".to_string(),
        ),
        (
            40,
            "<< /Type /Outlines /First 41 0 R /Last 41 0 R /Count 1 >>".to_string(),
        ),
        (
            41,
            "<< /Title (Second) /Parent 40 0 R /Dest [4 0 R /Fit] >>".to_string(),
        ),
        (
            60,
            stream_object(
                "/Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8",
                "abcd",
            ),
        ),
    ])
}

fn linearized(data: &[u8]) -> (Vec<u8>, SaveReport) {
    let mut document = Document::open(data).unwrap();
    let mut editor = Editor::new(&mut document).unwrap();
    let options = SaveOptions {
        linearize: true,
        ..SaveOptions::smallest()
    };
    editor.save_with_options(&options).unwrap()
}

fn offsets(document: &mut Document) -> Vec<(usize, u32)> {
    let mut offsets: Vec<(usize, u32)> = document
        .resolver()
        .table()
        .iter()
        .filter_map(|(number, entry)| match entry {
            XrefEntry::InUse { offset, .. } => Some((offset, number)),
            _ => None,
        })
        .collect();
    offsets.sort();
    offsets
}

fn offset_of(document: &mut Document, number: u32) -> usize {
    match document.resolver().table().get(number) {
        Some(XrefEntry::InUse { offset, .. }) => offset,
        entry => panic!("object {number}: {entry:?}"),
    }
}

fn dictionary(document: &mut Document, number: u32) -> Dictionary {
    let object = document
        .resolver()
        .resolve(ObjectId::new(number, 0))
        .unwrap();
    match object.as_ref() {
        Object::Dictionary(dictionary) => dictionary.clone(),
        Object::Stream(stream) => stream.dictionary().clone(),
        other => panic!("object {number}: {other:?}"),
    }
}

fn integer(dictionary: &Dictionary, key: &str) -> usize {
    dictionary.get(key).and_then(Object::as_integer).unwrap() as usize
}

fn reference(dictionary: &Dictionary, key: &str) -> u32 {
    dictionary
        .get(key)
        .and_then(Object::as_reference)
        .unwrap()
        .number
}

fn find(data: &[u8], word: &[u8], from: usize) -> Option<usize> {
    data[from..]
        .windows(word.len())
        .position(|window| window == word)
        .map(|at| at + from)
}

// Reads bits of the hint stream, high first.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, width: usize) -> usize {
        let mut value = 0;
        for _ in 0..width {
            let bit = self.data[self.at / 8] >> (7 - self.at % 8) & 1;
            value = value << 1 | usize::from(bit);
            self.at += 1;
        }
        value
    }
}

// The parts of a linearized file, checked against each other; the
// linearization dictionary and the decoded hint stream.
fn check(file: &[u8], pages: usize) -> (Dictionary, Vec<u8>) {
    let mut document = Document::open(file).unwrap();
    assert!(document.diagnostics().is_empty());
    assert_eq!(document.page_count(), pages);
    let offsets = offsets(&mut document);

    // The linearization dictionary is the first object.
    let (first_offset, first) = offsets[0];
    assert!(first_offset < 32);
    let lin = dictionary(&mut document, first);
    assert_eq!(integer(&lin, "Linearized"), 1);
    assert_eq!(integer(&lin, "L"), file.len());
    assert_eq!(integer(&lin, "N"), pages);
    let first_page = document.page(0).unwrap().id().unwrap().number;
    assert_eq!(integer(&lin, "O") as u32, first_page);

    // The hint stream is where /H says, and as long.
    let hints = lin.get("H").and_then(Object::as_array).unwrap();
    let hint_offset = hints[0].as_integer().unwrap() as usize;
    let hint_length = hints[1].as_integer().unwrap() as usize;
    let hint_index = offsets.iter().position(|(o, _)| *o == hint_offset).unwrap();
    let hint_number = offsets[hint_index].1;
    assert_eq!(offsets[hint_index + 1].0, hint_offset + hint_length);
    let hint_data = document
        .resolver()
        .stream_data(ObjectId::new(hint_number, 0))
        .unwrap()
        .data
        .to_vec();

    // The first page and its content end the first section, before /E;
    // the other pages come after.
    let end = integer(&lin, "E");
    let first_dictionary = dictionary(&mut document, first_page);
    assert!(offset_of(&mut document, first_page) < end);
    assert!(offset_of(&mut document, reference(&first_dictionary, "Contents")) < end);
    for index in 1..pages {
        let page = document.page(index).unwrap().id().unwrap().number;
        assert!(offset_of(&mut document, page) >= end, "page {index}");
    }

    // The last `startxref` gives the first page's table, whose trailer gives
    // the main table with /Prev; /T is where the entries of that one start.
    let number_after = |at: usize| -> usize {
        file[at..]
            .iter()
            .skip_while(|b| !b.is_ascii_digit())
            .take_while(|b| b.is_ascii_digit())
            .fold(0, |n, b| n * 10 + usize::from(b - b'0'))
    };
    let last = file.windows(9).rposition(|w| w == b"startxref").unwrap();
    let first_table = find(file, b"xref", 0).unwrap();
    assert_eq!(number_after(last + 9), first_table);
    let prev = find(file, b"/Prev", first_table).unwrap();
    let main = number_after(prev + 5);
    assert!(file[main..].starts_with(b"xref"));
    let table = integer(&lin, "T");
    assert!(table > main && table < main + 32);

    // The page hint table starts with the least objects of a page and where
    // the first page's object is, counted as if the hint stream weren't there.
    let mut bits = Bits {
        data: &hint_data,
        at: 0,
    };
    assert!(bits.take(32) >= 1);
    assert_eq!(
        bits.take(32),
        offset_of(&mut document, first_page) - hint_length
    );
    (lin, hint_data)
}

// The dictionary of the hint stream.
fn hint_dictionary(file: &[u8]) -> Dictionary {
    let mut document = Document::open(file).unwrap();
    let offsets = offsets(&mut document);
    let lin = dictionary(&mut document, offsets[0].1);
    let hints = lin.get("H").and_then(Object::as_array).unwrap();
    let hint_offset = hints[0].as_integer().unwrap() as usize;
    let number = offsets.iter().find(|(o, _)| *o == hint_offset).unwrap().1;
    dictionary(&mut document, number)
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

#[test]
fn the_first_page_comes_first_and_the_pages_are_the_same() {
    let data = sample("");
    let (out, report) = linearized(&data);
    assert!(report.linearized);
    check(&out, 3);
    assert_eq!(text(&data), text(&out));
    for index in 0..3 {
        assert!(render(&data, index) == render(&out, index), "page {index}");
    }
}

#[test]
fn the_table_is_classic_without_object_streams() {
    let (out, _) = linearized(&sample(""));
    let has = |word: &[u8]| out.windows(word.len()).any(|w| w == word);
    assert!(!has(b"/ObjStm"));
    assert!(!has(b"/XRef"));
}

#[test]
fn the_thumbnail_isnt_part_of_the_first_page() {
    let (out, _) = linearized(&sample(""));
    let (lin, _) = check(&out, 3);
    let mut document = Document::open(&out).unwrap();
    let first_page = document.page(0).unwrap().id().unwrap().number;
    let thumb = reference(&dictionary(&mut document, first_page), "Thumb");
    assert!(offset_of(&mut document, thumb) > integer(&lin, "E"));
}

#[test]
fn bookmarks_get_a_hint_table_of_their_own() {
    let (out, _) = linearized(&sample(""));
    let at = integer(&hint_dictionary(&out), "O");
    let (lin, data) = check(&out, 3);
    let hints = lin.get("H").and_then(Object::as_array).unwrap();
    let mut document = Document::open(&out).unwrap();
    let offsets = offsets(&mut document);

    // The first bookmark object, where it is, how many there are, and their
    // length: the two objects, one after the other, after the first page.
    let mut bits = Bits {
        data: &data,
        at: at * 8,
    };
    let first = bits.take(32) as u32;
    let location = bits.take(32);
    assert_eq!(bits.take(32), 2);
    let length = bits.take(32);
    let catalog = document
        .resolver()
        .trailer()
        .get("Root")
        .unwrap()
        .as_reference()
        .unwrap();
    let outlines = reference(&dictionary(&mut document, catalog.number), "Outlines");
    assert_eq!(first, outlines);
    let hint_length = hints[1].as_integer().unwrap() as usize;
    let offset = offset_of(&mut document, first);
    assert_eq!(location, offset - hint_length);
    let next = offsets.iter().position(|(o, _)| *o == offset).unwrap() + 2;
    assert_eq!(offsets[next].0 - offset, length);
}

#[test]
fn bookmarks_shown_on_opening_come_with_the_first_page() {
    let (out, _) = linearized(&sample("/PageMode /UseOutlines"));
    let (lin, _) = check(&out, 3);
    let mut document = Document::open(&out).unwrap();
    let catalog = document
        .resolver()
        .trailer()
        .get("Root")
        .unwrap()
        .as_reference()
        .unwrap();
    let outlines = reference(&dictionary(&mut document, catalog.number), "Outlines");
    assert!(offset_of(&mut document, outlines) < integer(&lin, "E"));
    assert_eq!(text(&out).len(), 3);
}

#[test]
fn one_page_and_no_bookmarks() {
    let data = common::one_page("BT /F1 12 Tf 72 720 Td (Alone) Tj ET", "");
    let (out, report) = linearized(&data);
    assert!(report.linearized);
    check(&out, 1);
    assert_eq!(text(&data), text(&out));
    let hints = hint_dictionary(&out);
    assert!(hints.get("S").is_some());
    assert!(hints.get("O").is_none());
}

#[test]
fn a_file_without_pages_is_written_as_usual() {
    let data = file_with(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [] /Count 0 >>".to_string()),
    ]);
    let (out, report) = linearized(&data);
    assert!(!report.linearized);
    assert!(find(&out, b"/Linearized", 0).is_none());
    Document::open(&out).unwrap();
}

#[test]
fn off_by_default() {
    let (out, report) = {
        let data = sample("");
        let mut document = Document::open(&data).unwrap();
        let mut editor = Editor::new(&mut document).unwrap();
        editor.save_with_options(&SaveOptions::smallest()).unwrap()
    };
    assert!(!report.linearized);
    assert!(find(&out, b"/Linearized", 0).is_none());
}

#[test]
fn a_damaged_parent_gives_nothing_to_its_page() {
    // The page's /Parent points at a font, not at the page tree: readers
    // don't inherit from it, and the linearized file mustn't write its
    // entries in the page (found by fuzzing).
    let data = file_with(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string()),
        (
            3,
            "<< /Type /Page /Parent 4 0 R /MediaBox [0 0 200 200] /Resources << >> >>".to_string(),
        ),
        (
            4,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /CropBox /Type1 >>".to_string(),
        ),
    ]);
    let (saved, report) = linearized(&data);
    assert!(report.linearized);
    let document = Document::open(&saved).unwrap();
    assert_eq!(document.page_count(), 1);
    assert!(
        document.diagnostics().is_empty(),
        "{:?}",
        document.diagnostics()
    );
}
