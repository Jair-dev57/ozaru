//! Kerning and ligatures of embedded fonts, read from the tables of a font.
//!
//! The font is the one the engine bundles with tables of our own making put
//! in place of its `GPOS`, `GSUB` and `kern`.

use ozaru_engine::Document;
use ozaru_engine::text::document_text;
use ozaru_engine::writer::{Canvas, Editor, EmbeddedFont};
use std::sync::Arc;

mod common;
use common::one_page;

fn u16s(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn bundled() -> Vec<u8> {
    std::fs::read(format!(
        "{}/src/fonts/data/standard/OzaruStdSans-Regular.ttf",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

// A copy of `font` without the tables `without` and with those of `with`.
fn with_tables(font: &[u8], without: &[&[u8; 4]], with: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
    let mut tables: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    for i in 0..count {
        let record = &font[12 + 16 * i..28 + 16 * i];
        let tag: [u8; 4] = record[..4].try_into().unwrap();
        let offset = u32::from_be_bytes(record[8..12].try_into().unwrap()) as usize;
        let length = u32::from_be_bytes(record[12..16].try_into().unwrap()) as usize;
        if !without.contains(&&tag) && !with.iter().any(|(t, _)| *t == tag) {
            tables.push((tag, font[offset..offset + length].to_vec()));
        }
    }
    tables.extend(with);
    tables.sort_by_key(|(tag, _)| *tag);
    let mut out = Vec::new();
    out.extend_from_slice(&font[..4]);
    out.extend_from_slice(&u16s(&[tables.len() as u16, 0, 0, 0]));
    let mut offset = 12 + 16 * tables.len();
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += data.len().div_ceil(4) * 4;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(4) * 4, 0);
    }
    out
}

// A GPOS or GSUB table with no scripts, one feature `tag` that uses all the
// `lookups`, each as its bytes.
fn layout_table(tag: &[u8; 4], lookups: &[Vec<u8>]) -> Vec<u8> {
    let count = lookups.len();
    let mut feature = u16s(&[0, count as u16]);
    feature.extend(u16s(&(0..count as u16).collect::<Vec<_>>()));
    let mut features = u16s(&[1]);
    features.extend_from_slice(tag);
    features.extend(u16s(&[8]));
    features.extend(feature);
    let mut list = u16s(&[count as u16]);
    let mut offset = 2 + 2 * count;
    let mut bodies = Vec::new();
    for lookup in lookups {
        list.extend(u16s(&[offset as u16]));
        bodies.extend_from_slice(lookup);
        offset += lookup.len();
    }
    list.extend(bodies);
    let script_list = u16s(&[0]);
    let features_at = 10 + script_list.len();
    let lookups_at = features_at + features.len();
    let mut table = vec![0, 1, 0, 0];
    table.extend(u16s(&[10, features_at as u16, lookups_at as u16]));
    table.extend(script_list);
    table.extend(features);
    table.extend(list);
    table
}

// A lookup of `kind` with one subtable.
fn lookup(kind: u16, subtable: Vec<u8>) -> Vec<u8> {
    let mut bytes = u16s(&[kind, 0, 1, 8]);
    bytes.extend(subtable);
    bytes
}

// Kerning of the pair (`first`, `second`) by value, and of the class of
// `class_first` with that of `class_second` through an extension lookup.
fn gpos(
    first: u16,
    second: u16,
    value: i16,
    class_first: u16,
    class_second: u16,
    class_value: i16,
) -> Vec<u8> {
    let mut pair = u16s(&[1, 12, 4, 0, 1, 18]);
    pair.extend(u16s(&[1, 1, first]));
    pair.extend(u16s(&[1, second]));
    pair.extend_from_slice(&value.to_be_bytes());
    // The header, the matrix of values (two classes by two), then the coverage
    // and the class definitions it points to.
    let mut classes = u16s(&[2, 24, 4, 0, 30, 38, 2, 2]);
    classes.extend(u16s(&[0, 0, 0]));
    classes.extend_from_slice(&class_value.to_be_bytes());
    classes.extend(u16s(&[1, 1, class_first]));
    classes.extend(u16s(&[1, class_first, 1, 1]));
    classes.extend(u16s(&[1, class_second, 1, 1]));
    let mut extension = u16s(&[1, 2]);
    extension.extend_from_slice(&8_u32.to_be_bytes());
    extension.extend(classes);
    layout_table(b"kern", &[lookup(2, pair), lookup(9, extension)])
}

// `ffi` is the glyph `triple` and `fi` the glyph `double`.
fn gsub(f: u16, i: u16, triple: u16, double: u16) -> Vec<u8> {
    // The set lists the shorter ligature first, as some fonts do.
    let mut set = u16s(&[2, 6, 12]);
    set.extend(u16s(&[double, 2, i]));
    set.extend(u16s(&[triple, 3, f, i]));
    let mut subtable = u16s(&[1, 8, 1, 14]);
    subtable.extend(u16s(&[1, 1, f]));
    subtable.extend(set);
    layout_table(b"liga", &[lookup(4, subtable)])
}

struct Font {
    font: Arc<EmbeddedFont>,
}

fn font_with(tables: Vec<([u8; 4], Vec<u8>)>, without: &[&[u8; 4]]) -> Font {
    let data = with_tables(&bundled(), without, tables);
    Font {
        font: Arc::new(EmbeddedFont::parse(&data).unwrap()),
    }
}

fn standard() -> Font {
    let plain = EmbeddedFont::parse(&bundled()).unwrap();
    let glyph = |c: char| plain.glyph(c).unwrap();
    let (a, v, t, o) = (glyph('A'), glyph('V'), glyph('T'), glyph('o'));
    let (f, i, x, z) = (glyph('f'), glyph('i'), glyph('X'), glyph('Z'));
    font_with(
        vec![
            (*b"GPOS", gpos(a, v, -100, t, o, -50)),
            (*b"GSUB", gsub(f, i, x, z)),
        ],
        &[],
    )
}

#[test]
fn a_pair_of_the_font_is_kerned_by_value_and_by_class() {
    let font = standard();
    assert!(font.font.has_kerning());
    let per_em = f64::from(font.font.units_per_em());
    let shaped = font.font.shape("AV", true, false).unwrap();
    assert!((shaped[0].adjust + 100.0 * 1000.0 / per_em).abs() < 1e-9);
    assert_eq!(shaped[1].adjust, 0.0);
    let classes = font.font.shape("To", true, false).unwrap();
    assert!((classes[0].adjust + 50.0 * 1000.0 / per_em).abs() < 1e-9);
    // Other pairs, the reverse pair and text without kerning are untouched.
    for text in ["VA", "oT", "ab", "AA"] {
        assert!(
            font.font
                .shape(text, true, false)
                .unwrap()
                .iter()
                .all(|g| g.adjust == 0.0)
        );
    }
    assert!(
        font.font
            .shape("AV", false, false)
            .unwrap()
            .iter()
            .all(|g| g.adjust == 0.0)
    );
}

#[test]
fn kerning_narrows_the_width_of_a_text() {
    let font = standard();
    let plain = font.font.shaped_width(10.0, "AV", false, false).unwrap();
    let kerned = font.font.shaped_width(10.0, "AV", true, false).unwrap();
    // 100 font units of the 2048 an em has, at 10 points.
    let expected = 100.0 / f64::from(font.font.units_per_em()) * 10.0;
    assert!((plain - kerned - expected).abs() < 1e-9, "{plain} {kerned}");
    assert_eq!(plain, font.font.text_width(10.0, "AV").unwrap());
}

#[test]
fn letters_with_a_ligature_become_one_glyph_the_longest_first() {
    let font = standard();
    assert!(font.font.has_ligatures());
    let glyphs = |text: &str| -> Vec<String> {
        font.font
            .shape(text, false, true)
            .unwrap()
            .into_iter()
            .map(|g| g.text)
            .collect()
    };
    assert_eq!(glyphs("fi"), ["fi"]);
    assert_eq!(glyphs("ffi"), ["ffi"]);
    assert_eq!(glyphs("office"), ["o", "ffi", "c", "e"]);
    assert_eq!(glyphs("fa"), ["f", "a"]);
    assert_eq!(glyphs("f"), ["f"]);
    assert_eq!(glyphs("if"), ["i", "f"]);
    // Without the option the letters stay as they are.
    assert_eq!(font.font.shape("fi", false, false).unwrap().len(), 2);
}

fn drawn(font: &Font, text: &str, kerning: bool, ligatures: bool) -> (Vec<u8>, String) {
    let file = one_page("", "");
    let mut document = Document::open(&file).unwrap();
    let mut editor = Editor::new(&mut document).unwrap();
    let mut canvas = Canvas::new();
    canvas
        .text_shaped(72.0, 700.0, text, &font.font, 20.0, kerning, ligatures)
        .unwrap();
    editor.draw(0, &canvas).unwrap();
    let saved = editor.save().unwrap();
    let mut reopened = Document::open(&saved).unwrap();
    let extracted = document_text(&mut reopened)[0].text.clone();
    (canvas.content().to_vec(), extracted)
}

#[test]
fn drawn_text_has_the_adjustments_and_still_extracts_as_the_letters() {
    let font = standard();
    let (content, extracted) = drawn(&font, "AV office", true, true);
    let content = String::from_utf8(content).unwrap();
    assert!(content.contains("] TJ"), "{content}");
    // The pair adjustment is a number between the strings, positive to move closer.
    assert!(
        content.contains(" 48.8281 ") || content.contains(" 100 "),
        "{content}"
    );
    // A ligature is one glyph and extracts as its letters.
    assert_eq!(extracted, "AV office");
    let (plain, _) = drawn(&font, "AV office", false, false);
    assert!(String::from_utf8(plain).unwrap().contains(" Tj"));
}

#[test]
fn the_old_kern_table_is_used_if_there_is_no_gpos() {
    let plain = EmbeddedFont::parse(&bundled()).unwrap();
    let (a, v) = (plain.glyph('A').unwrap(), plain.glyph('V').unwrap());
    // The subtable: version, length, coverage, pairs, search range, selector, shift.
    let mut table = u16s(&[0, 1]);
    table.extend(u16s(&[0, 20, 1]));
    table.extend(u16s(&[1, 6, 0, 0]));
    table.extend(u16s(&[a, v]));
    table.extend_from_slice(&(-80_i16).to_be_bytes());
    let data = with_tables(&bundled(), &[b"GPOS"], vec![(*b"kern", table)]);
    let font = EmbeddedFont::parse(&data).unwrap();
    assert!(font.has_kerning() && !font.has_ligatures());
    let shaped = font.shape("AV", true, false).unwrap();
    let per_em = f64::from(font.units_per_em());
    assert!((shaped[0].adjust + 80.0 * 1000.0 / per_em).abs() < 1e-9);
}

#[test]
fn damaged_tables_give_no_kerning_and_no_ligatures_and_no_panic() {
    for garbage in [
        vec![],
        vec![0, 1, 0, 0],
        vec![0xFF; 64],
        (0..200).map(|i| (i * 7) as u8).collect(),
    ] {
        let data = with_tables(
            &bundled(),
            &[],
            vec![
                (*b"GPOS", garbage.clone()),
                (*b"GSUB", garbage.clone()),
                (*b"kern", garbage),
            ],
        );
        let font = EmbeddedFont::parse(&data).unwrap();
        assert!(!font.has_kerning() && !font.has_ligatures());
        assert_eq!(font.shape("AVfi", true, true).unwrap().len(), 4);
    }
    // Pointing past the end of the table.
    let mut table = gpos(1, 2, -5, 3, 4, -5);
    table.truncate(30);
    let data = with_tables(&bundled(), &[], vec![(*b"GPOS", table)]);
    let font = EmbeddedFont::parse(&data).unwrap();
    assert_eq!(font.shape("AV", true, true).unwrap().len(), 2);
}

#[test]
fn a_font_without_the_tables_draws_as_before() {
    let plain = EmbeddedFont::parse(&bundled()).unwrap();
    assert!(!plain.has_kerning() && !plain.has_ligatures());
    let shaped = plain.shape("AVfi", true, true).unwrap();
    assert_eq!(shaped.len(), 4);
    assert!(shaped.iter().all(|g| g.adjust == 0.0));
    let mut canvas = Canvas::new();
    canvas
        .text_shaped(0.0, 0.0, "AV", &Arc::new(plain), 12.0, true, true)
        .unwrap();
    let content = String::from_utf8(canvas.content().to_vec()).unwrap();
    assert!(content.contains(" Tj") && !content.contains("TJ"));
}
