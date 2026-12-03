//! Subsetting embedded fonts: only the glyphs the document shows stay, and
//! the pages look and read the same.

use ozaru_engine::Document;
use ozaru_engine::fonts::outline::{Cff, TrueType, Type1};
use ozaru_engine::render::{RenderOptions, render_page};
use ozaru_engine::syntax::{Dictionary, Object};
use ozaru_engine::text::document_text;
use ozaru_engine::writer::{Editor, FontReport};

mod common;
use common::{file_with, stream_object};

const SANS: &[u8] = include_bytes!("../src/fonts/data/standard/OzaruStdSans-Regular.ttf");
const SANS_OTF: &[u8] = include_bytes!("files/fonts/ozaru-sans-cff.otf");
const SANS_CFF: &[u8] = include_bytes!("files/fonts/ozaru-sans.cff");

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

// A stream of binary data, written in hexadecimal.
fn binary(entries: &str, data: &[u8]) -> String {
    stream_object(&format!("/Filter /ASCIIHexDecode {entries}"), &hex(data))
}

const DESCRIPTOR: &str = "/Type /FontDescriptor /Flags 32 /FontBBox [-200 -300 1200 1000] \
     /ItalicAngle 0 /Ascent 900 /Descent -200 /CapHeight 700 /StemV 80";

// A one-page file that draws `content` with font 5 as /F1, whose descriptor
// is 6 and program 7; `extra` objects are added.
fn file(
    content: &str,
    font: &str,
    descriptor: &str,
    program: String,
    extra: &[(u32, String)],
) -> Vec<u8> {
    let mut objects = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string()),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>"
                .to_string(),
        ),
        (4, stream_object("", content)),
        (5, font.to_string()),
        (6, format!("<< {DESCRIPTOR} {descriptor} >>")),
        (7, program),
    ];
    for (number, body) in extra {
        objects.retain(|(n, _)| n != number);
        objects.push((*number, body.clone()));
    }
    file_with(&objects)
}

fn subset(data: &[u8]) -> (Vec<u8>, FontReport) {
    let mut document = Document::open(data).unwrap();
    let mut editor = Editor::new(&mut document).unwrap();
    let report = editor.subset_fonts().unwrap();
    (editor.save().unwrap(), report)
}

fn render(data: &[u8]) -> Vec<[u8; 4]> {
    let mut document = Document::open(data).unwrap();
    let page = document.page(0).unwrap().clone();
    let limits = document.limits();
    let options = RenderOptions {
        scale: 2.0,
        ..RenderOptions::default()
    };
    let pixmap = render_page(document.resolver(), &page, &options, limits).unwrap();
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

// The font /F1 of the page of `data`, its descriptor, and the decoded data
// of the program under `key` in the descriptor.
fn font_parts(data: &[u8], key: &str) -> (Dictionary, Dictionary, Vec<u8>) {
    let mut document = Document::open(data).unwrap();
    let page = document.page(0).unwrap().clone();
    let resolver = document.resolver();
    let mut resolve = |object: &Object| match object {
        Object::Reference(id) => resolver.resolve(*id).unwrap().as_ref().clone(),
        other => other.clone(),
    };
    let fonts = resolve(page.resources().dictionary().get("Font").unwrap());
    let font = resolve(fonts.as_dictionary().unwrap().get("F1").unwrap());
    let font = font.as_dictionary().unwrap().clone();
    let mut holder = font.clone();
    if let Some(descendants) = font.get("DescendantFonts") {
        let descendants = resolve(descendants);
        holder = resolve(&descendants.as_array().unwrap()[0])
            .as_dictionary()
            .unwrap()
            .clone();
    }
    let descriptor = resolve(holder.get("FontDescriptor").unwrap());
    let descriptor = descriptor.as_dictionary().unwrap().clone();
    let program = descriptor.get(key).and_then(Object::as_reference);
    let data = program.map_or(Vec::new(), |id| resolver.stream_data(id).unwrap().data);
    (font, descriptor, data)
}

fn program(data: &[u8], key: &str) -> Vec<u8> {
    font_parts(data, key).2
}

fn name_of(dictionary: &Dictionary, key: &str) -> String {
    let name = dictionary.get(key).unwrap().as_name().unwrap();
    String::from_utf8_lossy(name.as_bytes()).into_owned()
}

fn base_font(data: &[u8]) -> String {
    name_of(&font_parts(data, "").0, "BaseFont")
}

fn is_tagged(name: &str) -> bool {
    name.len() > 7
        && name.as_bytes()[6] == b'+'
        && name[..6].bytes().all(|b| b.is_ascii_uppercase())
}

// Checks what every subset must be: smaller, named as a subset, and drawn
// and read as the original.
fn check(original: &[u8], name: &str) -> Vec<u8> {
    let (out, report) = subset(original);
    assert_eq!(report.fonts, 1, "{name}");
    assert!(
        report.bytes_after < report.bytes_before / 3,
        "{name}: {report:?}"
    );
    assert!(
        render(original) == render(&out),
        "{name}: drawn differently"
    );
    assert_eq!(text(original), text(&out), "{name}");
    let base = base_font(&out);
    assert!(is_tagged(&base), "{base}");
    out
}

fn simple_truetype() -> Vec<u8> {
    file(
        "BT /F1 24 Tf 10 50 Td (Hello, W\\351rld!) Tj ET",
        "<< /Type /Font /Subtype /TrueType /BaseFont /OzaruStdSans /Encoding /WinAnsiEncoding \
         /FontDescriptor 6 0 R >>",
        "/FontName /OzaruStdSans /FontFile2 7 0 R",
        binary(&format!("/Length1 {}", SANS.len()), SANS),
        &[],
    )
}

#[test]
fn a_truetype_font_keeps_the_glyphs_shown() {
    let original = simple_truetype();
    let out = check(&original, "TrueType");
    let before = TrueType::parse(SANS).unwrap();
    let after = TrueType::parse(&program(&out, "FontFile2")).unwrap();
    assert_eq!(after.glyph_count(), before.glyph_count());
    let glyph = |font: &TrueType, c: char| font.map(3, 1).unwrap().glyph(c as u32).unwrap();
    for c in "Helo,Wérd!".chars() {
        let gid = glyph(&before, c);
        assert_eq!(after.outline(gid), before.outline(gid), "{c}");
        assert_eq!(glyph(&after, c), gid);
    }
    let gone = glyph(&before, 'Z');
    assert!(after.outline(gone).unwrap().segments.is_empty());
    assert!(after.map(3, 1).unwrap().glyph('Z' as u32).is_none());
    let (_, descriptor, _) = font_parts(&out, "");
    assert_eq!(name_of(&descriptor, "FontName"), base_font(&out));
}

#[test]
fn a_composite_truetype_font_keeps_its_glyph_numbers() {
    let font = TrueType::parse(SANS).unwrap();
    let gids: String = "Hi there"
        .chars()
        .map(|c| format!("{:04x}", font.map(3, 1).unwrap().glyph(c as u32).unwrap()))
        .collect();
    let original = file(
        &format!("BT /F1 24 Tf 10 50 Td <{gids}> Tj ET"),
        "<< /Type /Font /Subtype /Type0 /BaseFont /OzaruStdSans /Encoding /Identity-H \
         /DescendantFonts [8 0 R] /ToUnicode 9 0 R >>",
        "/FontName /OzaruStdSans /FontFile2 7 0 R",
        binary("", SANS),
        &[
            (
                8,
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /OzaruStdSans \
                 /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
                 /FontDescriptor 6 0 R /CIDToGIDMap /Identity /DW 600 >>"
                    .to_string(),
            ),
            (9, stream_object("", &to_unicode(&font, "Hi there"))),
        ],
    );
    check(&original, "Type0 TrueType");
}

// A ToUnicode CMap for the glyphs of `text` in `font`.
fn to_unicode(font: &TrueType, text: &str) -> String {
    let mut map = String::from(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
         1 begincodespacerange <0000> <FFFF> endcodespacerange\n",
    );
    let chars: Vec<char> = text.chars().collect();
    map.push_str(&format!("{} beginbfchar\n", chars.len()));
    for c in chars {
        let gid = font.map(3, 1).unwrap().glyph(c as u32).unwrap();
        map.push_str(&format!("<{gid:04x}> <{:04x}>\n", c as u32));
    }
    map.push_str("endbfchar endcmap CMapName currentdict /CMap defineresource pop end end");
    map
}

#[test]
fn a_bare_cff_font_keeps_the_glyphs_shown() {
    let original = file(
        "BT /F1 24 Tf 10 50 Td (Compact Font) Tj ET",
        "<< /Type /Font /Subtype /Type1 /BaseFont /OzaruStdSans-CFF /Encoding /WinAnsiEncoding \
         /FontDescriptor 6 0 R >>",
        "/FontName /OzaruStdSans-CFF /FontFile3 7 0 R",
        binary("/Subtype /Type1C", SANS_CFF),
        &[],
    );
    let out = check(&original, "CFF");
    let before = Cff::parse(SANS_CFF).unwrap();
    let after = Cff::parse(&program(&out, "FontFile3")).unwrap();
    assert_eq!(after.glyph_count(), before.glyph_count());
    let none = |_: u8| None;
    for name in ["C", "o", "m", "space", "F"] {
        let gid = before.glyph_by_name(name.as_bytes()).unwrap();
        assert_eq!(
            after.outline(gid, &none),
            before.outline(gid, &none),
            "{name}"
        );
    }
    let gone = before.glyph_by_name(b"Z").unwrap();
    assert!(after.outline(gone, &none).unwrap().segments.is_empty());
}

#[test]
fn an_opentype_font_with_cff_outlines_keeps_the_glyphs_shown() {
    let original = file(
        "BT /F1 24 Tf 10 50 Td (OpenType) Tj ET",
        "<< /Type /Font /Subtype /TrueType /BaseFont /OzaruStdSans-CFF /Encoding /WinAnsiEncoding \
         /FontDescriptor 6 0 R >>",
        "/FontName /OzaruStdSans-CFF /FontFile3 7 0 R",
        binary("/Subtype /OpenType", SANS_OTF),
        &[],
    );
    let out = check(&original, "OpenType");
    let after = TrueType::parse(&program(&out, "FontFile3")).unwrap();
    assert!(after.cff_table().is_some());
}

// Type 1 encryption (Adobe Type 1 Font Format, section 7).
fn encrypt(plain: &[u8], key: u16) -> Vec<u8> {
    let mut r = key;
    plain
        .iter()
        .map(|&byte| {
            let cipher = byte ^ (r >> 8) as u8;
            r = u16::from(cipher)
                .wrapping_add(r)
                .wrapping_mul(52845)
                .wrapping_add(22719);
            cipher
        })
        .collect()
}

// A Type 1 font whose glyphs `A` to `Z` are boxes as wide as their
// position in the alphabet, and the lengths of its three parts.
fn type1_font() -> (Vec<u8>, [usize; 3]) {
    let number = |value: i32, out: &mut Vec<u8>| match value {
        -107..=107 => out.push((value + 139) as u8),
        108..=1131 => {
            let v = value - 108;
            out.extend([(v / 256 + 247) as u8, (v % 256) as u8]);
        }
        -1131..=-108 => {
            let v = -value - 108;
            out.extend([(v / 256 + 251) as u8, (v % 256) as u8]);
        }
        _ => panic!("not needed"),
    };
    let mut private = b"dup /Private 8 dict dup begin /lenIV 4 def /Subrs 0 array\n\
        2 index /CharStrings 27 dict dup begin\n"
        .to_vec();
    let mut glyphs = vec![(".notdef".to_string(), 0)];
    glyphs.extend((0..26).map(|i| (((b'A' + i) as char).to_string(), 20 + 20 * i32::from(i))));
    for (name, width) in glyphs {
        let mut code = vec![0, 0, 0, 0];
        number(0, &mut code);
        number(600, &mut code);
        code.push(13); // hsbw
        if width > 0 {
            number(50, &mut code);
            number(0, &mut code);
            code.push(21); // rmoveto
            for (dx, dy) in [(width, 0), (0, 600), (-width, 0)] {
                number(dx, &mut code);
                number(dy, &mut code);
                code.push(5); // rlineto
            }
            code.push(9); // closepath
        }
        code.push(14); // endchar
        let code = encrypt(&code, 4330);
        private.extend_from_slice(format!("/{name} {} RD ", code.len()).as_bytes());
        private.extend_from_slice(&code);
        private.extend_from_slice(b" ND\n");
    }
    private.extend_from_slice(b"end\nend\nmark currentfile closefile\n");
    let mut plain = b"rand".to_vec();
    plain.extend(private);
    let cipher = encrypt(&plain, 55665);
    let clear = b"%!PS-AdobeFont-1.0: Boxes\n/FontName /Boxes def\n\
        /FontMatrix [0.001 0 0 0.001 0 0] readonly def\n/Encoding StandardEncoding def\n\
        currentfile eexec\n"
        .to_vec();
    let mut trailer = b"\n".to_vec();
    for _ in 0..8 {
        trailer.extend_from_slice(&[b'0'; 64]);
        trailer.push(b'\n');
    }
    trailer.extend_from_slice(b"cleartomark\n");
    let lengths = [clear.len(), cipher.len(), trailer.len()];
    ([clear, cipher, trailer].concat(), lengths)
}

#[test]
fn a_type1_font_keeps_the_glyphs_shown() {
    let (font, [l1, l2, l3]) = type1_font();
    let original = file(
        "BT /F1 24 Tf 10 50 Td (ABBA) Tj ET",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Boxes /FontDescriptor 6 0 R >>",
        "/FontName /Boxes /FontFile 7 0 R",
        binary(&format!("/Length1 {l1} /Length2 {l2} /Length3 {l3}"), &font),
        &[],
    );
    let (out, report) = subset(&original);
    assert_eq!(report.fonts, 1);
    assert!(render(&original) == render(&out));
    let after = Type1::parse(&program(&out, "FontFile")).unwrap();
    assert!(after.has_glyph(b"A") && after.has_glyph(b"B") && after.has_glyph(b".notdef"));
    assert!(!after.has_glyph(b"C") && !after.has_glyph(b"Z"));
    assert!(is_tagged(&base_font(&out)));
}

#[test]
fn text_a_form_shows_with_the_font_of_what_draws_it_is_kept() {
    let original = file(
        "BT /F1 24 Tf ET q /Fm Do Q",
        "<< /Type /Font /Subtype /TrueType /BaseFont /OzaruStdSans /Encoding /WinAnsiEncoding \
         /FontDescriptor 6 0 R >>",
        "/FontName /OzaruStdSans /FontFile2 7 0 R",
        binary("", SANS),
        &[
            (
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] /Contents 4 0 R \
                 /Resources << /Font << /F1 5 0 R >> /XObject << /Fm 8 0 R >> >> >>"
                    .to_string(),
            ),
            (
                8,
                stream_object(
                    "/Type /XObject /Subtype /Form /BBox [0 0 300 100]",
                    "BT 10 50 Td (Inherited) Tj ET",
                ),
            ),
        ],
    );
    let out = check(&original, "form");
    let after = TrueType::parse(&program(&out, "FontFile2")).unwrap();
    let before = TrueType::parse(SANS).unwrap();
    let gid = before.map(3, 1).unwrap().glyph('I' as u32).unwrap();
    assert_eq!(after.outline(gid), before.outline(gid));
}

#[test]
fn glyphs_only_an_annotation_shows_are_kept() {
    let original = file(
        "BT /F1 24 Tf 10 50 Td (Page) Tj ET",
        "<< /Type /Font /Subtype /TrueType /BaseFont /OzaruStdSans /Encoding /WinAnsiEncoding \
         /FontDescriptor 6 0 R >>",
        "/FontName /OzaruStdSans /FontFile2 7 0 R",
        binary("", SANS),
        &[
            (
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] /Contents 4 0 R \
                 /Resources << /Font << /F1 5 0 R >> >> /Annots [8 0 R] >>"
                    .to_string(),
            ),
            (
                8,
                "<< /Type /Annot /Subtype /FreeText /Rect [150 10 290 90] /Contents (Note) \
                 /AP << /N 9 0 R >> >>"
                    .to_string(),
            ),
            (
                9,
                stream_object(
                    "/Type /XObject /Subtype /Form /BBox [0 0 140 80] \
                     /Resources << /Font << /F1 5 0 R >> >>",
                    "BT /F1 12 Tf 5 30 Td (Note) Tj ET",
                ),
            ),
        ],
    );
    let (out, report) = subset(&original);
    assert_eq!(report.fonts, 1);
    let after = TrueType::parse(&program(&out, "FontFile2")).unwrap();
    let before = TrueType::parse(SANS).unwrap();
    for c in "PageNot".chars() {
        let gid = before.map(3, 1).unwrap().glyph(c as u32).unwrap();
        assert_eq!(after.outline(gid), before.outline(gid), "{c}");
    }
}

#[test]
fn fonts_of_a_form_and_of_content_with_errors_stay_whole() {
    let form = file(
        "BT /F1 24 Tf 10 50 Td (Hello) Tj ET",
        "<< /Type /Font /Subtype /TrueType /BaseFont /OzaruStdSans /Encoding /WinAnsiEncoding \
         /FontDescriptor 6 0 R >>",
        "/FontName /OzaruStdSans /FontFile2 7 0 R",
        binary("", SANS),
        &[(
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [] /DR << /Font << /Helv 5 0 R >> >> \
             /DA (/Helv 0 Tf 0 g) >> >>"
                .to_string(),
        )],
    );
    assert_eq!(subset(&form).1, FontReport::default());
    let damaged = file(
        "BT /F1 24 Tf 10 50 Td (Hello) Tj ET ) ]",
        "<< /Type /Font /Subtype /TrueType /BaseFont /OzaruStdSans /Encoding /WinAnsiEncoding \
         /FontDescriptor 6 0 R >>",
        "/FontName /OzaruStdSans /FontFile2 7 0 R",
        binary("", SANS),
        &[],
    );
    assert_eq!(subset(&damaged).1, FontReport::default());
    let fixed = String::from_utf8_lossy(&damaged).replace("ET ) ]", "ET    ");
    assert_eq!(subset(fixed.as_bytes()).1.fonts, 1);
}

#[test]
fn a_font_already_subset_keeps_its_name_and_a_second_pass_changes_nothing() {
    let original = file(
        "BT /F1 24 Tf 10 50 Td (Twice) Tj ET",
        "<< /Type /Font /Subtype /TrueType /BaseFont /ABCDEF+OzaruStdSans \
         /Encoding /WinAnsiEncoding /FontDescriptor 6 0 R >>",
        "/FontName /ABCDEF+OzaruStdSans /FontFile2 7 0 R",
        binary("", SANS),
        &[],
    );
    let (once, report) = subset(&original);
    assert_eq!(report.fonts, 1);
    assert_eq!(base_font(&once), "ABCDEF+OzaruStdSans");
    let (_, again) = subset(&once);
    assert_eq!(again, FontReport::default());
}

#[test]
fn nothing_changes_without_embedded_fonts() {
    let data = simple_truetype();
    let without = String::from_utf8_lossy(&data).replace("/FontFile2 7 0 R", "");
    assert_eq!(subset(without.as_bytes()).1, FontReport::default());
}

const TRUETYPE_FONT: &str = "<< /Type /Font /Subtype /TrueType /BaseFont /OzaruStdSans \
     /Encoding /WinAnsiEncoding /FontDescriptor 6 0 R >>";

// Whether the glyphs of `text` are drawn in the TrueType program of `data`
// as in the original font.
fn keeps(data: &[u8], text: &str) -> bool {
    let after = TrueType::parse(&program(data, "FontFile2")).unwrap();
    let before = TrueType::parse(SANS).unwrap();
    text.chars().all(|c| {
        let gid = before.map(3, 1).unwrap().glyph(c as u32).unwrap();
        after.outline(gid) == before.outline(gid)
    })
}

#[test]
fn text_in_patterns_soft_masks_and_type3_glyphs_is_followed() {
    let original = file(
        "/GS1 gs /Pattern cs /P1 scn 0 0 300 100 re f BT /F3 12 Tf 10 10 Td (a) Tj ET",
        TRUETYPE_FONT,
        "/FontName /OzaruStdSans /FontFile2 7 0 R",
        binary("", SANS),
        &[
            (
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] /Contents 4 0 R \
                 /Resources << /Font << /F1 5 0 R /F3 10 0 R >> /Pattern << /P1 8 0 R >> \
                 /ExtGState << /GS1 << /SMask << /S /Luminosity /G 9 0 R >> >> >> >> >>"
                    .to_string(),
            ),
            (
                8,
                stream_object(
                    "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 100 100] /XStep 100 \
                     /YStep 100 /Resources << /Font << /F1 5 0 R >> >>",
                    "BT /F1 20 Tf 5 40 Td (Pat) Tj ET",
                ),
            ),
            (
                9,
                stream_object(
                    "/Type /XObject /Subtype /Form /BBox [0 0 300 100] /Group << /S /Transparency >> \
                     /Resources << /Font << /F1 5 0 R >> >>",
                    "BT /F1 20 Tf 5 40 Td (Mask) Tj ET",
                ),
            ),
            (
                10,
                "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
                 /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /a 11 0 R >> \
                 /Encoding << /Differences [97 /a] >> /FirstChar 97 /LastChar 97 /Widths [1000] \
                 /Resources << /Font << /F1 5 0 R >> >> >>"
                    .to_string(),
            ),
            (
                11,
                stream_object("", "1000 0 d0 BT /F1 500 Tf 0 0 Td (Q) Tj ET"),
            ),
        ],
    );
    let (out, report) = subset(&original);
    assert_eq!(report.fonts, 1);
    assert!(keeps(&out, "PatMskQ"));
    assert!(!keeps(&out, "Z"));
}

#[test]
fn fonts_unreadable_content_could_draw_stay_whole() {
    // Page 1 can't be read and draws a form with font 5; page 2 shows it.
    let objects = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R >>".to_string()),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R 12 0 R] /Count 2 >>".to_string(),
        ),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] /Contents 4 0 R \
             /Resources << /XObject << /Fm 8 0 R >> >> >>"
                .to_string(),
        ),
        (4, stream_object("/Filter /FlateDecode", "not flate at all")),
        (5, TRUETYPE_FONT.to_string()),
        (
            6,
            format!("<< {DESCRIPTOR} /FontName /OzaruStdSans /FontFile2 7 0 R >>"),
        ),
        (7, binary("", SANS)),
        (
            8,
            stream_object(
                "/Type /XObject /Subtype /Form /BBox [0 0 300 100] /Resources << /Font << /F1 5 0 R >> >>",
                "BT /F1 20 Tf 5 40 Td (Form) Tj ET",
            ),
        ),
        (
            12,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] /Contents 13 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>"
                .to_string(),
        ),
        (13, stream_object("", "BT /F1 20 Tf 5 40 Td (Shown) Tj ET")),
    ];
    let data = file_with(&objects);
    assert_eq!(subset(&data).1, FontReport::default());
    // Readable, the same file is subset.
    let mut readable = objects.clone();
    readable[3] = (4, stream_object("", "q /Fm Do Q"));
    assert_eq!(subset(&file_with(&readable)).1.fonts, 1);
}

#[test]
fn a_composite_font_with_its_descendant_held_directly_is_renamed() {
    let font = TrueType::parse(SANS).unwrap();
    let gid = font.map(3, 1).unwrap().glyph('A' as u32).unwrap();
    let original = file(
        &format!("BT /F1 24 Tf 10 50 Td <{gid:04x}> Tj ET"),
        &format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /OzaruStdSans /Encoding /Identity-H \
             /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /OzaruStdSans \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
             /FontDescriptor << {DESCRIPTOR} /FontName /OzaruStdSans /FontFile2 7 0 R \
             /CIDSet 8 0 R >> >>] >>"
        ),
        "",
        binary("", SANS),
        &[(8, stream_object("", "\u{ff}"))],
    );
    let (out, report) = subset(&original);
    assert_eq!(report.fonts, 1);
    let (font, descriptor, _) = font_parts(&out, "");
    assert!(is_tagged(&name_of(&font, "BaseFont")));
    assert!(is_tagged(&name_of(&descriptor, "FontName")));
    assert!(!descriptor.contains_key("CIDSet"));
}
