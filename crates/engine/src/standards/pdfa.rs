//! PDF/A (ISO 19005): parts 1, 2 and 3, at levels b (the look is kept), u
//! (and the text maps to Unicode) and a (and the file is tagged).
//!
//! The rules are checked on what the file has: the file structure and every
//! object in it, then each page's content as it is drawn, with the fonts,
//! images, colour spaces, graphics states, patterns and forms it uses, and its
//! annotations; then the catalog, its metadata, forms, actions, attached
//! files and layers.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;

use super::{Findings, Report};
use crate::base::{Diagnostics, deadline};
use crate::content::{ContentParser, Operator, page_contents};
use crate::document::{
    Date, Document, TAG_TYPES, TagElement, TagNode, Xmp, parse_date, read_tags, read_xmp,
};
use crate::fonts::Font;
use crate::syntax::{Dictionary, Object, ObjectId};
use crate::xref::{Resolver, XrefEntry};

const PDFA_ID: &str = "http://www.aiim.org/pdfa/ns/id/";
const PDF_NS: &str = "http://ns.adobe.com/pdf/1.3/";

// How deep forms, patterns and glyphs are followed inside each other, and how
// many content streams are read in all.
const MAX_DEPTH: usize = 32;
const MAX_STREAMS: usize = 50_000;
// How deep an object's values are checked against the limits.
const MAX_VALUE_DEPTH: usize = 64;
// The most objects a file may have.
const MAX_OBJECTS: usize = 8_388_607;
// The deepest `q` nesting.
const MAX_SAVES: usize = 28;

pub(super) const RENDERING_INTENTS: &[&[u8]] = &[
    b"Perceptual",
    b"RelativeColorimetric",
    b"AbsoluteColorimetric",
    b"Saturation",
];
pub(super) const BLEND_MODES: &[&[u8]] = &[
    b"Normal",
    b"Compatible",
    b"Multiply",
    b"Screen",
    b"Overlay",
    b"Darken",
    b"Lighten",
    b"ColorDodge",
    b"ColorBurn",
    b"HardLight",
    b"SoftLight",
    b"Difference",
    b"Exclusion",
    b"Hue",
    b"Saturation",
    b"Color",
    b"Luminosity",
];
pub(super) const ANNOTATIONS_1: &[&[u8]] = &[
    b"Text",
    b"Link",
    b"FreeText",
    b"Line",
    b"Square",
    b"Circle",
    b"Highlight",
    b"Underline",
    b"Squiggly",
    b"StrikeOut",
    b"Stamp",
    b"Ink",
    b"Popup",
    b"Widget",
    b"PrinterMark",
    b"TrapNet",
];
pub(super) const ANNOTATIONS_2: &[&[u8]] = &[
    b"Polygon",
    b"PolyLine",
    b"Caret",
    b"FileAttachment",
    b"Redact",
    b"Watermark",
    b"Projection",
];
pub(super) const ACTIONS: &[&[u8]] = &[
    b"GoTo",
    b"GoToR",
    b"GoToE",
    b"Launch",
    b"Thread",
    b"URI",
    b"Sound",
    b"Movie",
    b"Hide",
    b"Named",
    b"SubmitForm",
    b"ResetForm",
    b"ImportData",
    b"JavaScript",
    b"SetOCGState",
    b"Rendition",
    b"Trans",
    b"GoTo3DView",
    b"RichMediaExecute",
];
pub(super) const FORBIDDEN_ACTIONS_1: &[&[u8]] = &[
    b"Launch",
    b"Sound",
    b"Movie",
    b"ResetForm",
    b"ImportData",
    b"JavaScript",
];
pub(super) const FORBIDDEN_ACTIONS_2: &[&[u8]] = &[
    b"Hide",
    b"SetOCGState",
    b"Rendition",
    b"Trans",
    b"GoTo3DView",
    b"RichMediaExecute",
];
pub(super) const NAMED_ACTIONS: &[&[u8]] = &[b"NextPage", b"PrevPage", b"FirstPage", b"LastPage"];
// The orderings of the character collections whose CIDs map to Unicode by
// Adobe's tables.
const ORDERINGS: &[&[u8]] = &[b"GB1", b"CNS1", b"Japan1", b"Korea1"];
// The CMaps every reader has (ISO 32000-1, 9.7.5.2, Table 118).
const PREDEFINED_CMAPS: &[&[u8]] = &[
    b"Identity-H",
    b"Identity-V",
    b"GB-EUC-H",
    b"GB-EUC-V",
    b"GBpc-EUC-H",
    b"GBpc-EUC-V",
    b"GBK-EUC-H",
    b"GBK-EUC-V",
    b"GBKp-EUC-H",
    b"GBKp-EUC-V",
    b"GBK2K-H",
    b"GBK2K-V",
    b"UniGB-UCS2-H",
    b"UniGB-UCS2-V",
    b"UniGB-UTF16-H",
    b"UniGB-UTF16-V",
    b"B5pc-H",
    b"B5pc-V",
    b"HKscs-B5-H",
    b"HKscs-B5-V",
    b"ETen-B5-H",
    b"ETen-B5-V",
    b"ETenms-B5-H",
    b"ETenms-B5-V",
    b"CNS-EUC-H",
    b"CNS-EUC-V",
    b"UniCNS-UCS2-H",
    b"UniCNS-UCS2-V",
    b"UniCNS-UTF16-H",
    b"UniCNS-UTF16-V",
    b"83pv-RKSJ-H",
    b"90ms-RKSJ-H",
    b"90ms-RKSJ-V",
    b"90msp-RKSJ-H",
    b"90msp-RKSJ-V",
    b"90pv-RKSJ-H",
    b"Add-RKSJ-H",
    b"Add-RKSJ-V",
    b"EUC-H",
    b"EUC-V",
    b"Ext-RKSJ-H",
    b"Ext-RKSJ-V",
    b"H",
    b"V",
    b"UniJIS-UCS2-H",
    b"UniJIS-UCS2-V",
    b"UniJIS-UCS2-HW-H",
    b"UniJIS-UCS2-HW-V",
    b"UniJIS-UTF16-H",
    b"UniJIS-UTF16-V",
    b"KSC-EUC-H",
    b"KSC-EUC-V",
    b"KSCms-UHC-H",
    b"KSCms-UHC-V",
    b"KSCms-UHC-HW-H",
    b"KSCms-UHC-HW-V",
    b"KSCpc-EUC-H",
    b"UniKS-UCS2-H",
    b"UniKS-UCS2-V",
    b"UniKS-UTF16-H",
    b"UniKS-UTF16-V",
];

/// A part of PDF/A and a level of conformance: `PDF/A-2b`, say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PdfaLevel {
    /// 1, 2 or 3.
    pub part: u8,
    /// `'a'`, `'b'` or `'u'` (`'u'` only in parts 2 and 3).
    pub conformance: char,
}

impl PdfaLevel {
    /// Reads a level written as `2b`, `PDF/A-2b`, `pdfa-2B` and the like.
    /// `None` if it isn't one of the levels checked.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_ascii_lowercase();
        let text = text
            .strip_prefix("pdf/a-")
            .or_else(|| text.strip_prefix("pdfa-"))
            .or_else(|| text.strip_prefix("pdf/a"))
            .or_else(|| text.strip_prefix("pdfa"))
            .unwrap_or(&text);
        let mut chars = text.chars();
        let part = chars.next()?.to_digit(10)? as u8;
        let conformance = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        Self::new(part, conformance)
    }

    /// The level of `part` and `conformance`, if it is one checked.
    pub fn new(part: u8, conformance: char) -> Option<Self> {
        let conformance = conformance.to_ascii_lowercase();
        let known = match part {
            1 => matches!(conformance, 'a' | 'b'),
            2 | 3 => matches!(conformance, 'a' | 'b' | 'u'),
            _ => false,
        };
        known.then_some(Self { part, conformance })
    }

    // Whether the text must map to Unicode.
    fn unicode(self) -> bool {
        self.conformance != 'b'
    }

    fn tagged(self) -> bool {
        self.conformance == 'a'
    }

    // How strict a conformance is: a file at `a` also meets `u` and `b`.
    fn rank(conformance: char) -> u8 {
        match conformance {
            'a' => 3,
            'u' => 2,
            _ => 1,
        }
    }
}

impl fmt::Display for PdfaLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PDF/A-{}{}", self.part, self.conformance)
    }
}

/// Checks `document` against `level` of PDF/A, or, without one, against the
/// level its metadata claims, or else PDF/A-2b.
pub fn check_pdfa(document: &mut Document<'_>, level: Option<PdfaLevel>) -> Report {
    let catalog = document.catalog().dictionary().clone();
    let info = document.info().cloned();
    let xmp = read_xmp(document.resolver(), &catalog);
    let claimed = xmp.as_ref().and_then(claimed_level);
    let level = level
        .or_else(|| claimed.and_then(|(part, c)| PdfaLevel::new(part, c)))
        .unwrap_or(PdfaLevel {
            part: 2,
            conformance: 'b',
        });
    let tags = if level.tagged() {
        read_tags(document)
    } else {
        None
    };
    let pages: Vec<_> = document.pages().to_vec();
    let encrypted = document.is_encrypted();
    let mut checker = Checker {
        resolver: document.resolver(),
        level,
        found: Findings::default(),
        page: None,
        scanned: HashSet::new(),
        fonts: HashSet::new(),
        states: HashSet::new(),
        spaces: HashSet::new(),
        streams: 0,
        shown: HashMap::new(),
        device: [None; 3],
        intent: None,
        forms: HashSet::new(),
        transparent: HashSet::new(),
        page_transparent: false,
        used_resources: false,
    };
    checker.file(encrypted);
    checker.objects();
    checker.output_intents(&catalog);
    for (index, page) in pages.iter().enumerate() {
        deadline::check();
        checker.page = Some(index);
        checker.page_transparent = false;
        checker.page_rules(page.dictionary());
        let resources = page
            .attribute("Resources")
            .map(|r| checker.dictionary(r))
            .unwrap_or_default();
        let mut diagnostics = Diagnostics::new(0);
        let (data, _) = page_contents(checker.resolver, page, &mut diagnostics);
        let used = checker.scan(&data, &resources, 0, Paint::DEFAULT);
        if used && !page.dictionary().contains_key("Resources") {
            checker.no_resources("A page", None);
        }
        checker.annotations(page.dictionary());
        checker.blending_space(page.dictionary());
    }
    checker.page = None;
    if level.unicode() {
        checker.shown_text();
    }
    checker.device_colours();
    checker.catalog(&catalog);
    checker.metadata(
        &catalog,
        xmp.as_ref(),
        claimed,
        info.as_ref().map(|i| i.dictionary()),
    );
    if level.tagged() {
        checker.tags(&catalog, tags.as_ref());
    }
    let claimed = claimed.map(|(part, conformance)| format!("PDF/A-{part}{conformance}"));
    let part = level.part;
    checker
        .found
        .report(level.to_string(), claimed, |rule| clause(rule, part))
}

// The clause of ISO 19005 a rule comes from, in part 1 or in parts 2 and 3
// (which number their clauses alike).
fn clause(rule: &str, part: u8) -> &'static str {
    let (one, two) = match rule {
        "header" => ("6.1.2", "6.1.2"),
        "trailer-id" | "encrypted" | "after-end" => ("6.1.3", "6.1.3"),
        "external-stream" | "stream-length" => ("6.1.7", "6.1.7.1"),
        "object-header" => ("6.1.8", "6.1.9"),
        "lzw" | "crypt-filter" | "jpeg2000" | "filter" => ("6.1.10", "6.1.7.2"),
        "limits" => ("6.1.12", "6.1.13"),
        "permissions" => ("", "6.1.12"),
        "signature" => ("", "6.4.3"),
        "output-intent" => ("6.2.2", "6.2.3"),
        "icc-profile" => ("6.2.3.2", "6.2.4.2"),
        "device-colour" => ("6.2.3.3", "6.2.4.3"),
        "undefined-operator" => ("6.2.10", "6.2.2"),
        "resources" => ("", "6.2.2"),
        "transfer-function" | "halftone" => ("6.2.8", "6.2.5"),
        "rendering-intent" => ("6.2.9", "6.2.6"),
        "image" | "opi" => ("6.2.4", "6.2.8"),
        "reference-xobject" => ("6.2.6", "6.2.9"),
        "postscript" => ("6.2.7", "6.2.9"),
        "transparency" | "blend-mode" => ("6.4", "6.2.10"),
        "font" => ("6.3", "6.2.11"),
        "font-not-embedded" => ("6.3.4", "6.2.11.4.1"),
        "font-unicode" => ("6.3.8", "6.2.11.7"),
        "annotation-type" => ("6.5.2", "6.3.1"),
        "annotation-print" => ("6.5.3", "6.3.2"),
        "annotation-appearance" => ("6.5.3", "6.3.3"),
        "need-appearances" => ("6.9", "6.4.1"),
        "form-action" => ("", "6.4.1"),
        "xfa" | "needs-rendering" => ("", "6.4.2"),
        "action" => ("6.6.1", "6.5.1"),
        "additional-actions" => ("6.6.2", "6.5.2"),
        "metadata" => ("6.7.2", "6.6.2.1"),
        "info-xmp" => ("6.7.3", ""),
        "pdfa-identification" => ("6.7.11", "6.6.4"),
        "embedded-file" => ("6.1.11", "6.8"),
        "optional-content" => ("6.1.13", "6.9"),
        "alternate-presentation" => ("", "6.10"),
        "not-tagged" => ("6.8.2.2", "6.7.2.2"),
        "structure-type" => ("6.8.3.4", "6.7.3.4"),
        "language" => ("6.8.4", "6.7.4"),
        _ => ("", ""),
    };
    if part == 1 { one } else { two }
}

// The part and conformance the XMP claims, as written, the conformance in
// lowercase.
fn claimed_level(xmp: &Xmp) -> Option<(u8, char)> {
    let part = xmp.value(PDFA_ID, "part")?.trim().parse::<u8>().ok()?;
    let conformance = xmp
        .value(PDFA_ID, "conformance")
        .and_then(|c| c.trim().chars().next())
        .map_or('b', |c| c.to_ascii_lowercase());
    Some((part, conformance))
}

#[derive(Clone, Copy)]
enum Device {
    Gray = 0,
    Rgb = 1,
    Cmyk = 2,
}

struct Checker<'r, 'a> {
    resolver: &'r mut Resolver<'a>,
    level: PdfaLevel,
    found: Findings,
    page: Option<usize>,
    // Forms, patterns, glyphs and appearances read already, fonts, graphics
    // states and colour spaces checked already.
    scanned: HashSet<ObjectId>,
    fonts: HashSet<ObjectId>,
    states: HashSet<ObjectId>,
    spaces: HashSet<ObjectId>,
    streams: usize,
    // The codes shown in each font, and the first page showing them.
    shown: HashMap<ObjectId, (Option<usize>, BTreeSet<u8>)>,
    // Where each device colour space is first used without a default colour
    // space in its place.
    device: [Option<(Option<usize>, Option<ObjectId>)>; 3],
    // The colour space of the PDF/A output intent's profile.
    intent: Option<[u8; 4]>,
    // Forms read already, with the colours they were drawn with set or not.
    forms: HashSet<(ObjectId, Paint)>,
    // Graphics states, images and forms that are transparent, and whether the
    // page being read has transparency.
    transparent: HashSet<ObjectId>,
    page_transparent: bool,
    // Whether the content stream being read looked up a resource.
    used_resources: bool,
}

// Whether the fill and stroke colours were set, rather than left at their
// default of DeviceGray black.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Paint {
    fill: bool,
    stroke: bool,
}

impl Paint {
    fn set(&mut self, fill: bool) {
        if fill {
            self.fill = true;
        } else {
            self.stroke = true;
        }
    }

    const DEFAULT: Paint = Paint {
        fill: false,
        stroke: false,
    };
    const SET: Paint = Paint {
        fill: true,
        stroke: true,
    };
}

impl Checker<'_, '_> {
    fn fail(&mut self, rule: &'static str, message: impl Into<String>, object: Option<ObjectId>) {
        let page = self.page;
        self.found.add(rule, message, page, object);
    }

    fn resolve(&mut self, value: &Object) -> Object {
        match value {
            Object::Reference(id) => match self.resolver.resolve(*id) {
                Ok(object) => object.as_ref().clone(),
                Err(_) => Object::Null,
            },
            other => other.clone(),
        }
    }

    fn dictionary(&mut self, value: &Object) -> Dictionary {
        match self.resolve(value) {
            Object::Dictionary(dictionary) => dictionary,
            Object::Stream(stream) => stream.dictionary().clone(),
            _ => Dictionary::new(),
        }
    }

    fn get(&mut self, dictionary: &Dictionary, key: &str) -> Object {
        match dictionary.get(key) {
            Some(value) => self.resolve(value),
            None => Object::Null,
        }
    }

    // The file's header, trailer and end.
    fn file(&mut self, encrypted: bool) {
        let file = self.resolver.file();
        // PDF/A-1 takes any version m.n, as veraPDF does; PDF/A-2 and 3 a
        // version 1.0 to 1.7 and an end of line after it.
        let header_ok = file.len() > 8
            && file.starts_with(b"%PDF-")
            && file[5].is_ascii_digit()
            && file[6] == b'.'
            && file[7].is_ascii_digit()
            && (self.level.part == 1
                || (file[5] == b'1' && file[7] <= b'7' && matches!(file[8], b'\r' | b'\n')));
        if !header_ok {
            self.fail(
                "header",
                "The file doesn't start with a %PDF-1.n header",
                None,
            );
        }
        // A comment of four bytes of 128 or more on the line after it.
        let after = file
            .iter()
            .position(|&b| b == b'\n' || b == b'\r')
            .map(|end| {
                let mut start = end + 1;
                if file.get(end) == Some(&b'\r') && file.get(start) == Some(&b'\n') {
                    start += 1;
                }
                start
            });
        let binary = after.is_some_and(|start| {
            file.get(start) == Some(&b'%')
                && file
                    .get(start + 1..start + 5)
                    .is_some_and(|bytes| bytes.iter().all(|&b| b >= 128))
        });
        if !binary {
            self.fail(
                "header",
                "The header isn't followed by a comment of four bytes of 128 or more",
                None,
            );
        }
        let trailer = self.resolver.trailer().clone();
        let id_ok = trailer
            .get("ID")
            .and_then(Object::as_array)
            .is_some_and(|id| id.len() == 2 && id.iter().all(|part| part.as_string().is_some()));
        if !id_ok {
            self.fail("trailer-id", "The trailer has no file identifier /ID", None);
        }
        if encrypted || trailer.contains_key("Encrypt") {
            self.fail("encrypted", "The file is encrypted", None);
        }
        let file = self.resolver.file();
        match find_last(file, b"%%EOF") {
            Some(at) => {
                let rest = &file[at + 5..];
                if !matches!(rest, b"" | b"\n" | b"\r" | b"\r\n") {
                    self.fail("after-end", "There is data after the last %%EOF", None);
                }
            }
            None => self.fail("after-end", "The file has no %%EOF at its end", None),
        }
    }

    // Every object of the file: the limits, streams, actions and attached
    // files.
    fn objects(&mut self) {
        let entries: Vec<(u32, XrefEntry)> = self.resolver.table().iter().collect();
        let count = entries
            .iter()
            .filter(|(_, entry)| !matches!(entry, XrefEntry::Free { .. }))
            .count();
        if count > MAX_OBJECTS {
            self.fail(
                "limits",
                format!("The file has {count} objects, more than {MAX_OBJECTS}"),
                None,
            );
        }
        // Where each `endobj` is, found once.
        let file = self.resolver.file();
        let ends: Vec<usize> = file
            .windows(6)
            .enumerate()
            .filter(|(_, window)| *window == b"endobj")
            .map(|(at, _)| at)
            .collect();
        for (number, entry) in entries {
            deadline::check();
            let (generation, offset) = match entry {
                XrefEntry::InUse { generation, offset } => (generation, Some(offset)),
                XrefEntry::Compressed { .. } => (0, None),
                XrefEntry::Free { .. } => continue,
            };
            let id = ObjectId::new(number, generation);
            let Ok(object) = self.resolver.resolve(id) else {
                continue;
            };
            let object = object.as_ref().clone();
            if let Some(offset) = offset {
                let data_end = match &object {
                    Object::Stream(stream) => stream.data_range().end,
                    _ => offset,
                };
                self.object_header(id, offset, data_end, &ends);
            }
            self.limits(&object, Some(id), 0);
            let dictionary = match &object {
                Object::Stream(stream) => {
                    self.stream(id, stream.dictionary(), stream.data_range());
                    stream.dictionary().clone()
                }
                Object::Dictionary(dictionary) => dictionary.clone(),
                _ => continue,
            };
            self.dictionary_rules(id, &dictionary);
        }
    }

    // How an object starts and ends: `N G obj` on a line of its own, with
    // one white-space character between the parts, and `endobj` on a line of
    // its own (the first after `from`).
    fn object_header(&mut self, id: ObjectId, start: usize, from: usize, ends: &[usize]) {
        let file = self.resolver.file();
        // An offset at the end of line before the object, as some writers
        // give, is taken as the object's (veraPDF does).
        let start = start
            + file
                .get(start..)
                .unwrap_or_default()
                .iter()
                .take(2)
                .take_while(|b| matches!(b, b'\r' | b'\n'))
                .count();
        let Some(rest) = file.get(start..) else {
            return;
        };
        let space = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | b'\0');
        let digits = |bytes: &[u8]| bytes.iter().take_while(|b| b.is_ascii_digit()).count();
        let after_line = start == 0 || matches!(file[start - 1], b'\r' | b'\n');
        let first = digits(rest);
        let ok = after_line
            && first > 0
            && rest.get(first).is_some_and(space)
            && rest.get(first + 1).is_some_and(|b| b.is_ascii_digit())
            && {
                let second = first + 1 + digits(&rest[first + 1..]);
                rest.get(second).is_some_and(space)
                    && rest.get(second + 1..second + 4) == Some(b"obj")
                    && rest
                        .get(second + 4)
                        .is_some_and(|b| matches!(b, b'\r' | b'\n'))
            };
        let from = from.max(start);
        let end = ends.get(ends.partition_point(|&at| at < from)).copied();
        let ok = ok
            && end.is_some_and(|at| {
                at > 0
                    && matches!(file[at - 1], b'\r' | b'\n')
                    && file.get(at + 6).is_none_or(|b| matches!(b, b'\r' | b'\n'))
            });
        if !ok {
            self.fail(
                "object-header",
                "An object doesn't start with N G obj on a line of its own",
                Some(id),
            );
        }
    }

    // The limits of the values of `object`.
    fn limits(&mut self, object: &Object, id: Option<ObjectId>, depth: usize) {
        if depth > MAX_VALUE_DEPTH {
            return;
        }
        let part1 = self.level.part == 1;
        match object {
            Object::Integer(value) => {
                if *value > i64::from(i32::MAX) || *value < i64::from(i32::MIN) {
                    self.fail("limits", "An integer is out of the 32-bit range", id);
                }
            }
            Object::Real(value) => {
                let limit = if part1 { 32_767.0 } else { 3.403e38 };
                if value.abs() > limit {
                    self.fail("limits", format!("A real number is past {limit}"), id);
                }
            }
            Object::String(string) => {
                let limit = if part1 { 65_535 } else { 32_767 };
                if string.as_bytes().len() > limit {
                    self.fail(
                        "limits",
                        format!("A string is longer than {limit} bytes"),
                        id,
                    );
                }
            }
            Object::Name(name) => {
                if name.as_bytes().len() > 127 {
                    self.fail("limits", "A name is longer than 127 bytes", id);
                }
            }
            Object::Array(items) => {
                if part1 && items.len() > 8_191 {
                    self.fail("limits", "An array has more than 8,191 elements", id);
                }
                for item in items {
                    self.limits(item, id, depth + 1);
                }
            }
            Object::Dictionary(dictionary) => self.dictionary_limits(dictionary, id, depth),
            Object::Stream(stream) => self.dictionary_limits(stream.dictionary(), id, depth),
            _ => {}
        }
    }

    fn dictionary_limits(&mut self, dictionary: &Dictionary, id: Option<ObjectId>, depth: usize) {
        if self.level.part == 1 && dictionary.len() > 4_095 {
            self.fail("limits", "A dictionary has more than 4,095 entries", id);
        }
        for (key, value) in dictionary.iter() {
            if key.as_bytes().len() > 127 {
                self.fail("limits", "A name is longer than 127 bytes", id);
            }
            self.limits(value, id, depth + 1);
        }
    }

    // A stream's dictionary: its data must be in the file, with filters
    // every reader has, and its length right.
    fn stream(&mut self, id: ObjectId, dictionary: &Dictionary, range: std::ops::Range<usize>) {
        let length = range.len();
        // `stream` followed by CR LF or LF; the data followed by a line break
        // and `endstream`.
        let file = self.resolver.file();
        let before = file.get(..range.start).unwrap_or_default();
        let keyword = before.ends_with(b"stream\r\n") || before.ends_with(b"stream\n");
        let after = file.get(range.end..).unwrap_or_default();
        let end = after
            .strip_prefix(b"\r\n")
            .or_else(|| after.strip_prefix(b"\n"))
            .or_else(|| after.strip_prefix(b"\r"))
            .is_some_and(|rest| rest.starts_with(b"endstream"));
        if !keyword || !end {
            self.fail(
                "stream-length",
                "A stream's data isn't between stream and endstream on lines of their own",
                Some(id),
            );
        }
        for key in ["F", "FFilter", "FDecodeParms"] {
            if dictionary.contains_key(key) {
                self.fail(
                    "external-stream",
                    format!("A stream refers to data outside the file (/{key})"),
                    Some(id),
                );
            }
        }
        let filters = match self.get(dictionary, "Filter") {
            Object::Name(name) => vec![name.as_bytes().to_vec()],
            Object::Array(items) => items
                .iter()
                .filter_map(|item| item.as_name().map(|n| n.as_bytes().to_vec()))
                .collect(),
            _ => Vec::new(),
        };
        for filter in filters {
            match filter.as_slice() {
                b"LZWDecode" => self.fail("lzw", "A stream is compressed with LZW", Some(id)),
                b"Crypt" => self.fail("crypt-filter", "A stream has a Crypt filter", Some(id)),
                b"JPXDecode" if self.level.part == 1 => self.fail(
                    "jpeg2000",
                    "A stream is compressed with JPEG 2000, which PDF/A-1 doesn't allow",
                    Some(id),
                ),
                b"FlateDecode" | b"RunLengthDecode" | b"ASCIIHexDecode" | b"ASCII85Decode"
                | b"CCITTFaxDecode" | b"JBIG2Decode" | b"DCTDecode" | b"JPXDecode" => {}
                other => self.fail(
                    "filter",
                    format!(
                        "A stream has the filter {}, which PDF doesn't define",
                        String::from_utf8_lossy(other)
                    ),
                    Some(id),
                ),
            }
        }
        let declared = self.get(dictionary, "Length").as_integer();
        if declared.is_some_and(|declared| usize::try_from(declared).ok() != Some(length)) {
            self.fail(
                "stream-length",
                "A stream's /Length isn't the length of its data",
                Some(id),
            );
        }
    }

    // Rules on any dictionary: additional actions, actions and attached
    // files.
    fn dictionary_rules(&mut self, id: ObjectId, dictionary: &Dictionary) {
        if dictionary.contains_key("AA") {
            self.fail(
                "additional-actions",
                "A dictionary has additional actions (/AA)",
                Some(id),
            );
        }
        let kind = dictionary.get("Type").and_then(Object::as_name);
        let is_element =
            kind.is_some_and(|k| k.as_bytes() == b"StructElem") || dictionary.contains_key("K");
        if let Some(action) = dictionary.get("S").and_then(Object::as_name)
            && ACTIONS.contains(&action.as_bytes())
            && !is_element
            && (kind.is_none_or(|k| k.as_bytes() == b"Action"))
        {
            self.action(Some(id), action.as_bytes(), dictionary);
        }
        // Actions written inside the dictionary rather than as objects.
        for key in ["A", "OpenAction", "Next"] {
            let inner: Vec<Dictionary> = match dictionary.get(key) {
                Some(Object::Dictionary(inner)) => vec![inner.clone()],
                Some(Object::Array(items)) => items
                    .iter()
                    .filter_map(|item| item.as_dictionary().cloned())
                    .collect(),
                _ => Vec::new(),
            };
            for inner in inner {
                if let Some(action) = inner.get("S").and_then(Object::as_name) {
                    let action = action.as_bytes().to_vec();
                    self.action(Some(id), &action, &inner);
                }
            }
        }
        if dictionary.contains_key("EF") {
            self.file_specification(id, dictionary);
        }
    }

    // A signature: what it signs is the whole file but the signature itself
    // (PDF/A-2 and 3).
    fn signature(&mut self, id: Option<ObjectId>, dictionary: &Dictionary) {
        let range: Vec<i64> = match self.get(dictionary, "ByteRange") {
            Object::Array(items) => items.iter().filter_map(Object::as_integer).collect(),
            _ => Vec::new(),
        };
        let file = self.resolver.file();
        let covers = match range.as_slice() {
            &[0, length, start, rest] => {
                let (Ok(length), Ok(start), Ok(rest)) = (
                    usize::try_from(length),
                    usize::try_from(start),
                    usize::try_from(rest),
                ) else {
                    return self.fail(
                        "signature",
                        "A signature's /ByteRange isn't the whole file but its signature",
                        id,
                    );
                };
                start.checked_add(rest) == Some(file.len())
                    && start > length
                    && file.get(length) == Some(&b'<')
                    && file.get(start - 1) == Some(&b'>')
            }
            _ => false,
        };
        if !covers {
            self.fail(
                "signature",
                "A signature's /ByteRange isn't the whole file but its signature",
                id,
            );
        }
    }

    fn action(&mut self, id: Option<ObjectId>, kind: &[u8], dictionary: &Dictionary) {
        let forbidden = FORBIDDEN_ACTIONS_1.contains(&kind)
            || (self.level.part >= 2 && FORBIDDEN_ACTIONS_2.contains(&kind));
        let name = String::from_utf8_lossy(kind);
        if forbidden {
            self.fail("action", format!("A {name} action isn't allowed"), id);
        }
        if kind == b"Named" {
            let named = dictionary
                .get("N")
                .and_then(Object::as_name)
                .map(|n| n.as_bytes().to_vec())
                .unwrap_or_default();
            if !NAMED_ACTIONS.contains(&named.as_slice()) {
                self.fail(
                    "action",
                    format!(
                        "A named action {} isn't one of NextPage, PrevPage, FirstPage and LastPage",
                        String::from_utf8_lossy(&named)
                    ),
                    id,
                );
            }
        }
    }

    // An attached file: not allowed in part 1, a PDF/A file in part 2, and
    // with its relationship and type in part 3.
    fn file_specification(&mut self, id: ObjectId, dictionary: &Dictionary) {
        if self.level.part >= 2
            && dictionary.contains_key("EF")
            && !(dictionary.contains_key("F") && dictionary.contains_key("UF"))
        {
            self.fail(
                "embedded-file",
                "An attached file's specification doesn't have both /F and /UF",
                Some(id),
            );
        }
        match self.level.part {
            1 => self.fail(
                "embedded-file",
                "PDF/A-1 doesn't allow attached files",
                Some(id),
            ),
            2 => {
                let files = self.dictionary(dictionary.get("EF").unwrap_or(&Object::Null));
                let Some(stream) = files
                    .get("F")
                    .or_else(|| files.get("UF"))
                    .and_then(Object::as_reference)
                else {
                    return;
                };
                let is_pdfa = match self.resolver.stream_data(stream) {
                    Ok(decoded) => embedded_is_pdfa(&decoded.data),
                    Err(_) => false,
                };
                if !is_pdfa {
                    self.fail(
                        "embedded-file",
                        "An attached file isn't a PDF/A file, which PDF/A-2 asks for",
                        Some(id),
                    );
                }
            }
            _ => {
                if !dictionary.contains_key("AFRelationship") {
                    self.fail(
                        "embedded-file",
                        "An attached file doesn't say how it relates to the document (/AFRelationship)",
                        Some(id),
                    );
                }
                let files = self.dictionary(dictionary.get("EF").unwrap_or(&Object::Null));
                if let Some(stream) = files.get("F").or_else(|| files.get("UF")) {
                    let stream = self.dictionary(stream);
                    if stream.get("Subtype").and_then(Object::as_name).is_none() {
                        self.fail(
                            "embedded-file",
                            "An attached file has no media type (/Subtype)",
                            Some(id),
                        );
                    }
                }
            }
        }
    }

    // The output intents: the colour space of the PDF/A one's profile.
    fn output_intents(&mut self, catalog: &Dictionary) {
        let intents = match self.get(catalog, "OutputIntents") {
            Object::Array(items) => items,
            _ => return,
        };
        let mut profiles = HashSet::new();
        for intent in &intents {
            let intent = self.dictionary(intent);
            let profile = intent.get("DestOutputProfile").cloned();
            if let Some(profile) = &profile {
                profiles.insert(format!("{profile:?}"));
            }
            let is_pdfa = intent
                .get("S")
                .and_then(Object::as_name)
                .is_some_and(|s| s.as_bytes() == b"GTS_PDFA1");
            if !is_pdfa {
                continue;
            }
            let Some(id) = profile.as_ref().and_then(Object::as_reference) else {
                self.fail(
                    "output-intent",
                    "The PDF/A output intent has no profile (/DestOutputProfile)",
                    None,
                );
                continue;
            };
            match self.profile(id) {
                Some(header) => {
                    if !matches!(&header.class, b"prtr" | b"mntr") {
                        self.fail(
                            "output-intent",
                            "The output intent's profile isn't one of an output or display device",
                            Some(id),
                        );
                    }
                    self.intent = Some(header.space);
                }
                None => self.fail(
                    "output-intent",
                    "The output intent's profile can't be read",
                    Some(id),
                ),
            }
        }
        if self.level.part >= 2 && profiles.len() > 1 {
            self.fail(
                "output-intent",
                "The output intents have different profiles",
                None,
            );
        }
    }

    // The header of the ICC profile in stream `id`, checked for its version.
    fn profile(&mut self, id: ObjectId) -> Option<ProfileHeader> {
        let data = self.resolver.stream_data(id).ok()?.data;
        if data.len() < 128 || &data[36..40] != b"acsp" {
            return None;
        }
        let major = data[8];
        let limit = if self.level.part == 1 { 2 } else { 4 };
        if major > limit {
            self.fail(
                "icc-profile",
                format!("An ICC profile is of version {major}, past {limit}"),
                Some(id),
            );
        }
        Some(ProfileHeader {
            class: data[12..16].try_into().ok()?,
            space: data[16..20].try_into().ok()?,
        })
    }

    // A page's own rules.
    fn page_rules(&mut self, page: &Dictionary) {
        let group = self.dictionary(page.get("Group").unwrap_or(&Object::Null));
        self.group(&group, &Dictionary::new());
        if self.level.part >= 2 {
            for key in ["MediaBox", "CropBox", "BleedBox", "TrimBox", "ArtBox"] {
                let corners: Vec<f64> = match self.get(page, key) {
                    Object::Array(items) => items.iter().filter_map(Object::as_number).collect(),
                    _ => continue,
                };
                if let [x0, y0, x1, y1] = corners[..] {
                    let fits = |size: f64| (3.0..=14_400.0).contains(&size.abs());
                    if !fits(x1 - x0) || !fits(y1 - y0) {
                        self.fail(
                            "limits",
                            format!(
                                "A page's /{key} is smaller than 3 or larger than 14,400 units"
                            ),
                            None,
                        );
                    }
                }
            }
        }
        if self.level.part >= 2 && page.contains_key("PresSteps") {
            self.fail(
                "alternate-presentation",
                "A page has presentation steps (/PresSteps)",
                None,
            );
        }
    }

    // A transparency group: not allowed in part 1; its colour space checked.
    fn group(&mut self, group: &Dictionary, resources: &Dictionary) {
        if !is_transparency_group(group) {
            return;
        }
        if self.level.part == 1 {
            self.fail(
                "transparency",
                "A transparency group isn't allowed in PDF/A-1",
                None,
            );
        }
        if let Some(space) = group.get("CS").cloned() {
            self.colour_space(&space, resources, 0);
        }
    }

    // The operations of a content stream, with the resources it draws with.
    //
    // `paint` says whether the colours were set when the stream starts.
    // Returns whether the stream looks up any resource.
    fn scan(&mut self, data: &[u8], resources: &Dictionary, depth: usize, paint: Paint) -> bool {
        if depth > MAX_DEPTH || self.streams >= MAX_STREAMS {
            return false;
        }
        self.streams += 1;
        let outer = std::mem::replace(&mut self.used_resources, false);
        let mut parser = ContentParser::new(data, self.resolver.limits());
        let mut saves = 0usize;
        // The colours set or not, and the text rendering mode, saved by q.
        let mut paint = paint;
        let mut render = 0i64;
        let mut stack: Vec<(Paint, i64)> = Vec::new();
        // The font set by Tf, while this stream draws.
        let mut current: Option<Object> = None;
        let mut reported_saves = false;
        while let Some(operation) = parser.next_operation() {
            let operator = operation.operator;
            let operands: Vec<Object> = operation.operands.to_vec();
            let inline = operation.inline_image.map(|image| image.dictionary.clone());
            for operand in &operands {
                self.limits(operand, None, 0);
            }
            match operator {
                Operator::Save => {
                    stack.push((paint, render));
                    saves += 1;
                    if saves > MAX_SAVES && !reported_saves {
                        reported_saves = true;
                        self.fail(
                            "limits",
                            format!("Graphics states are saved (q) more than {MAX_SAVES} deep"),
                            None,
                        );
                    }
                }
                Operator::Restore => {
                    if let Some((saved, mode)) = stack.pop() {
                        paint = saved;
                        render = mode;
                    }
                    saves = saves.saturating_sub(1);
                }
                Operator::Unknown(b"PS") => self.fail(
                    "postscript",
                    "A content stream has PostScript (the PS operator)",
                    None,
                ),
                // Not allowed even between BX and EX.
                Operator::Unknown(keyword) => self.fail(
                    "undefined-operator",
                    format!(
                        "A content stream has the operator {}, which PDF doesn't define",
                        String::from_utf8_lossy(keyword)
                    ),
                    None,
                ),
                Operator::SetFillRgb | Operator::SetStrokeRgb => {
                    paint.set(operator == Operator::SetFillRgb);
                    self.use_device(Device::Rgb, resources)
                }
                Operator::SetFillCmyk | Operator::SetStrokeCmyk => {
                    paint.set(operator == Operator::SetFillCmyk);
                    self.use_device(Device::Cmyk, resources)
                }
                Operator::SetFillGray | Operator::SetStrokeGray => {
                    paint.set(operator == Operator::SetFillGray);
                    self.use_device(Device::Gray, resources)
                }
                Operator::SetFillColorSpace | Operator::SetStrokeColorSpace => {
                    paint.set(operator == Operator::SetFillColorSpace);
                    if let Some(space) = operands.first() {
                        self.colour_space(space, resources, depth);
                    }
                }
                // Painting with a colour never set paints in DeviceGray.
                Operator::Fill | Operator::FillObsolete | Operator::FillEvenOdd => {
                    self.default_gray(paint.fill, resources)
                }
                Operator::Stroke | Operator::CloseAndStroke => {
                    self.default_gray(paint.stroke, resources)
                }
                Operator::FillAndStroke
                | Operator::FillEvenOddAndStroke
                | Operator::CloseFillAndStroke
                | Operator::CloseFillEvenOddAndStroke => {
                    self.default_gray(paint.fill && paint.stroke, resources)
                }
                Operator::SetTextRenderingMode => {
                    render = operands.first().and_then(Object::as_integer).unwrap_or(0);
                }
                Operator::SetFillColorExtended | Operator::SetStrokeColorExtended => {
                    if let Some(Object::Name(name)) = operands.last() {
                        let name = String::from_utf8_lossy(name.as_bytes()).into_owned();
                        if let Some(pattern) = self.resource(resources, "Pattern", &name) {
                            self.pattern(&pattern, resources, depth);
                        }
                    }
                }
                Operator::PaintShading => {
                    if let Some(Object::Name(name)) = operands.first() {
                        let name = String::from_utf8_lossy(name.as_bytes()).into_owned();
                        if let Some(shading) = self.resource(resources, "Shading", &name) {
                            let shading = self.dictionary(&shading);
                            if let Some(space) = shading.get("ColorSpace").cloned() {
                                self.colour_space(&space, resources, depth);
                            }
                        }
                    }
                }
                Operator::SetRenderingIntent => {
                    if let Some(intent) = operands.first() {
                        self.rendering_intent(intent);
                    }
                }
                Operator::SetExtGState => {
                    if let Some(Object::Name(name)) = operands.first() {
                        let name = String::from_utf8_lossy(name.as_bytes()).into_owned();
                        if let Some(state) = self.resource(resources, "ExtGState", &name) {
                            self.graphics_state(&state, resources, depth);
                        }
                    }
                }
                Operator::SetFont => {
                    current = None;
                    if let Some(Object::Name(name)) = operands.first() {
                        let name = String::from_utf8_lossy(name.as_bytes()).into_owned();
                        current = self.resource(resources, "Font", &name);
                    }
                }
                Operator::ShowText
                | Operator::ShowTextAdjusted
                | Operator::NextLineShowText
                | Operator::NextLineShowTextSpaced => {
                    let fills = matches!(render, 0 | 2 | 4 | 6);
                    let strokes = matches!(render, 1 | 2 | 5 | 6);
                    self.default_gray(
                        (!fills || paint.fill) && (!strokes || paint.stroke),
                        resources,
                    );
                    // Only fonts that draw are checked: text in mode 3 is
                    // invisible.
                    if render != 3
                        && let Some(font) = &current
                    {
                        self.font(font, depth);
                    }
                    let font = current.as_ref().and_then(Object::as_reference);
                    if let (true, Some(font)) = (self.level.unicode(), font) {
                        let page = self.page;
                        let codes = &mut self
                            .shown
                            .entry(font)
                            .or_insert_with(|| (page, BTreeSet::new()))
                            .1;
                        for operand in &operands {
                            let strings: Vec<&Object> = match operand {
                                Object::Array(items) => items.iter().collect(),
                                other => vec![other],
                            };
                            for string in strings {
                                if let Some(string) = string.as_string() {
                                    codes.extend(string.as_bytes());
                                }
                            }
                        }
                    }
                }
                Operator::PaintXObject => {
                    if let Some(Object::Name(name)) = operands.first() {
                        let name = String::from_utf8_lossy(name.as_bytes()).into_owned();
                        if let Some(object) = self.resource(resources, "XObject", &name) {
                            self.xobject(&object, resources, depth, paint);
                        }
                    }
                }
                Operator::InlineImage => {
                    if let Some(image) = inline {
                        self.inline_image(&image, resources, depth);
                    }
                }
                _ => {}
            }
        }
        let used = self.used_resources;
        self.used_resources = outer || used;
        used
    }

    // Painting with DeviceGray, the default colour space, unless the colour
    // was `set`.
    fn default_gray(&mut self, set: bool, resources: &Dictionary) {
        if !set {
            self.use_device(Device::Gray, resources);
        }
    }

    // A content stream that looks up resources without its own /Resources.
    fn no_resources(&mut self, what: &str, id: Option<ObjectId>) {
        if self.level.part >= 2 {
            self.fail(
                "resources",
                format!("{what} uses resources without a /Resources of its own"),
                id,
            );
        }
    }

    // Without a PDF/A output intent, a page with transparency gives the
    // colour space to blend in: /Group with /CS.
    fn blending_space(&mut self, page: &Dictionary) {
        if self.level.part < 2 || !self.page_transparent || self.intent.is_some() {
            return;
        }
        let group = self.dictionary(page.get("Group").unwrap_or(&Object::Null));
        if !group.contains_key("CS") {
            self.fail(
                "transparency",
                "A page with transparency doesn't give a colour space to blend in (/Group /CS), and the file has no output intent",
                None,
            );
        }
    }

    // The resource `name` of `category`, as written (a reference or a value).
    fn resource(&mut self, resources: &Dictionary, category: &str, name: &str) -> Option<Object> {
        self.used_resources = true;
        let entries = self.dictionary(resources.get(category)?);
        entries.get(name).cloned()
    }

    fn use_device(&mut self, device: Device, resources: &Dictionary) {
        let default = match device {
            Device::Gray => "DefaultGray",
            Device::Rgb => "DefaultRGB",
            Device::Cmyk => "DefaultCMYK",
        };
        let spaces = self.dictionary(resources.get("ColorSpace").unwrap_or(&Object::Null));
        if spaces.contains_key(default) {
            return;
        }
        let slot = &mut self.device[device as usize];
        if slot.is_none() {
            *slot = Some((self.page, None));
        }
    }

    // A colour space, as written in a content stream or a dictionary.
    fn colour_space(&mut self, space: &Object, resources: &Dictionary, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        match space {
            Object::Name(name) => match name.as_bytes() {
                b"DeviceRGB" | b"RGB" => self.use_device(Device::Rgb, resources),
                b"DeviceCMYK" | b"CMYK" => self.use_device(Device::Cmyk, resources),
                b"DeviceGray" | b"G" => self.use_device(Device::Gray, resources),
                b"Pattern" => {}
                other => {
                    let other = String::from_utf8_lossy(other).into_owned();
                    if let Some(named) = self.resource(resources, "ColorSpace", &other) {
                        self.colour_space(&named, resources, depth + 1);
                    }
                }
            },
            Object::Reference(id) => {
                if !self.spaces.insert(*id) {
                    return;
                }
                let resolved = self.resolve(space);
                self.colour_space(&resolved, resources, depth + 1);
            }
            Object::Array(items) => {
                let family = items
                    .first()
                    .and_then(Object::as_name)
                    .map(|n| n.as_bytes().to_vec());
                match family.as_deref() {
                    Some(b"ICCBased") => {
                        if let Some(id) = items.get(1).and_then(Object::as_reference) {
                            self.icc_space(id);
                        }
                    }
                    Some(b"Indexed") | Some(b"I") | Some(b"Pattern") => {
                        if let Some(base) = items.get(1) {
                            self.colour_space(base, resources, depth + 1);
                        }
                    }
                    Some(b"Separation") => {
                        if let Some(alternate) = items.get(2) {
                            self.colour_space(alternate, resources, depth + 1);
                        }
                    }
                    Some(b"DeviceN") => {
                        let names = self.resolve(items.get(1).unwrap_or(&Object::Null));
                        let count = names.as_array().map_or(0, <[Object]>::len);
                        let limit = if self.level.part == 1 { 8 } else { 32 };
                        if count > limit {
                            self.fail(
                                "limits",
                                format!("A DeviceN colour space has more than {limit} colourants"),
                                None,
                            );
                        }
                        if let Some(alternate) = items.get(2) {
                            self.colour_space(alternate, resources, depth + 1);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    // An ICC-based colour space: its profile must be readable, of a version
    // the part allows, with as many components as it says.
    fn icc_space(&mut self, id: ObjectId) {
        if !self.spaces.insert(id) {
            return;
        }
        let stream = self.dictionary(&Object::Reference(id));
        let Some(header) = self.profile(id) else {
            self.fail("icc-profile", "An ICC profile can't be read", Some(id));
            return;
        };
        let channels = match &header.space {
            b"GRAY" => Some(1),
            b"RGB " => Some(3),
            b"CMYK" => Some(4),
            _ => None,
        };
        let n = self.get(&stream, "N").as_integer();
        if let (Some(channels), Some(n)) = (channels, n)
            && channels != n
        {
            self.fail(
                "icc-profile",
                format!(
                    "An ICC colour space says /N {n}, but its profile has {channels} components"
                ),
                Some(id),
            );
        }
    }

    fn rendering_intent(&mut self, intent: &Object) {
        if let Some(name) = intent.as_name()
            && !RENDERING_INTENTS.contains(&name.as_bytes())
        {
            self.fail(
                "rendering-intent",
                format!(
                    "The rendering intent {} isn't a standard one",
                    String::from_utf8_lossy(name.as_bytes())
                ),
                None,
            );
        }
    }

    fn graphics_state(&mut self, state: &Object, resources: &Dictionary, depth: usize) {
        let id = state.as_reference();
        if let Some(id) = id
            && !self.states.insert(id)
        {
            if self.transparent.contains(&id) {
                self.page_transparent = true;
            }
            return;
        }
        let state = self.dictionary(state);
        let soft_mask = state
            .get("SMask")
            .is_some_and(|mask| mask.as_name().is_none_or(|n| n.as_bytes() != b"None"));
        let alpha = ["CA", "ca"].iter().any(|key| {
            self.get(&state, key)
                .as_number()
                .is_some_and(|a| !is_one(a))
        });
        let blend = state.get("BM").is_some_and(|mode| {
            mode.as_name()
                .is_none_or(|n| !matches!(n.as_bytes(), b"Normal" | b"Compatible"))
        });
        if soft_mask || alpha || blend {
            self.page_transparent = true;
            if let Some(id) = id {
                self.transparent.insert(id);
            }
        }
        if state.contains_key("TR") {
            self.fail(
                "transfer-function",
                "A graphics state has a transfer function (/TR)",
                id,
            );
        }
        if let Some(tr2) = state.get("TR2")
            && tr2.as_name().is_none_or(|n| n.as_bytes() != b"Default")
        {
            self.fail(
                "transfer-function",
                "A graphics state has a transfer function (/TR2)",
                id,
            );
        }
        if let Some(intent) = state.get("RI").cloned() {
            self.rendering_intent(&intent);
        }
        if self.level.part >= 2 && state.contains_key("HTP") {
            self.fail("halftone", "A graphics state has /HTP", id);
        }
        if self.level.part == 1 {
            if let Some(mask) = state.get("SMask")
                && mask.as_name().is_none_or(|n| n.as_bytes() != b"None")
            {
                self.fail("transparency", "A graphics state has a soft mask", id);
            }
            for key in ["CA", "ca"] {
                if let Some(alpha) = self.get(&state, key).as_number()
                    && !is_one(alpha)
                {
                    self.fail(
                        "transparency",
                        format!("A graphics state has /{key} {alpha}"),
                        id,
                    );
                }
            }
        }
        if let Some(mode) = state.get("BM") {
            let modes: Vec<Vec<u8>> = match mode {
                Object::Name(name) => vec![name.as_bytes().to_vec()],
                Object::Array(items) => items
                    .iter()
                    .filter_map(|i| i.as_name().map(|n| n.as_bytes().to_vec()))
                    .collect(),
                _ => Vec::new(),
            };
            for mode in modes {
                let allowed = if self.level.part == 1 {
                    matches!(mode.as_slice(), b"Normal" | b"Compatible")
                } else {
                    BLEND_MODES.contains(&mode.as_slice())
                };
                if !allowed {
                    self.fail(
                        "blend-mode",
                        format!(
                            "The blend mode {} isn't allowed",
                            String::from_utf8_lossy(&mode)
                        ),
                        id,
                    );
                }
            }
        }
        if self.level.part >= 2 {
            let halftone = self.get(&state, "HT");
            let halftone = match &halftone {
                Object::Dictionary(d) => Some(d.clone()),
                Object::Stream(s) => Some(s.dictionary().clone()),
                _ => None,
            };
            if let Some(halftone) = halftone {
                let kind = halftone.get("HalftoneType").and_then(Object::as_integer);
                if !matches!(kind, Some(1) | Some(5)) {
                    self.fail("halftone", "A halftone isn't of type 1 or 5", id);
                }
                if halftone.contains_key("HalftoneName") {
                    self.fail("halftone", "A halftone has /HalftoneName", id);
                }
            }
            if let Some(mask) = state.get("SMask") {
                let mask = self.dictionary(mask);
                if let Some(group) = mask.get("G").and_then(Object::as_reference) {
                    self.form(group, resources, depth + 1, Paint::DEFAULT);
                }
            }
        }
        if let Some(Object::Array(font)) = state.get("Font").cloned()
            && let Some(font) = font.first()
        {
            self.font(font, depth);
        }
    }

    fn pattern(&mut self, pattern: &Object, resources: &Dictionary, depth: usize) {
        let Some(id) = pattern.as_reference() else {
            return;
        };
        let dictionary = self.dictionary(pattern);
        match dictionary.get("PatternType").and_then(Object::as_integer) {
            Some(1) => self.form(id, resources, depth + 1, Paint::DEFAULT),
            Some(2) => {
                if !self.scanned.insert(id) {
                    return;
                }
                let shading = self.dictionary(dictionary.get("Shading").unwrap_or(&Object::Null));
                if let Some(space) = shading.get("ColorSpace").cloned() {
                    self.colour_space(&space, resources, depth);
                }
                if let Some(state) = dictionary.get("ExtGState").cloned() {
                    self.graphics_state(&state, resources, depth);
                }
            }
            _ => {}
        }
    }

    fn xobject(&mut self, object: &Object, resources: &Dictionary, depth: usize, paint: Paint) {
        let Some(id) = object.as_reference() else {
            return;
        };
        let dictionary = self.dictionary(object);
        match dictionary
            .get("Subtype")
            .and_then(Object::as_name)
            .map(|n| n.as_bytes())
        {
            Some(b"Image") => self.image(id, &dictionary, resources, depth),
            Some(b"Form") => self.form(id, resources, depth + 1, paint),
            Some(b"PS") => self.fail("postscript", "A PostScript XObject isn't allowed", Some(id)),
            _ => {}
        }
    }

    fn image(&mut self, id: ObjectId, image: &Dictionary, resources: &Dictionary, depth: usize) {
        if !self.scanned.insert(id) {
            if self.transparent.contains(&id) {
                self.page_transparent = true;
            }
            return;
        }
        if image.contains_key("SMask")
            || self
                .get(image, "SMaskInData")
                .as_integer()
                .is_some_and(|v| v > 0)
        {
            self.page_transparent = true;
            self.transparent.insert(id);
        }
        if self.get(image, "Interpolate").as_bool() == Some(true) {
            self.fail(
                "image",
                "An image asks to be interpolated (/Interpolate true)",
                Some(id),
            );
        }
        if image.contains_key("Alternates") {
            self.fail("image", "An image has alternates (/Alternates)", Some(id));
        }
        if image.contains_key("OPI") {
            self.fail("opi", "An image has OPI information", Some(id));
        }
        if self.level.part == 1 && image.contains_key("SMask") {
            self.fail(
                "transparency",
                "An image has a soft mask (/SMask)",
                Some(id),
            );
        }
        let is_mask = self.get(image, "ImageMask").as_bool() == Some(true);
        if !is_mask && let Some(space) = image.get("ColorSpace").cloned() {
            self.colour_space(&space, resources, depth);
        }
        if let Some(intent) = image.get("Intent").cloned() {
            self.rendering_intent(&intent);
        }
        if self.level.part >= 2
            && let Some(mask) = image.get("SMask").and_then(Object::as_reference)
        {
            let mask = self.dictionary(&Object::Reference(mask));
            if let Some(space) = mask.get("ColorSpace").cloned() {
                self.colour_space(&space, resources, depth);
            }
        }
    }

    fn inline_image(&mut self, image: &Dictionary, resources: &Dictionary, depth: usize) {
        let interpolate = image.get("I").or_else(|| image.get("Interpolate"));
        if interpolate.and_then(Object::as_bool) == Some(true) {
            self.fail(
                "image",
                "An image asks to be interpolated (/Interpolate true)",
                None,
            );
        }
        let filters = match image.get("F").or_else(|| image.get("Filter")) {
            Some(Object::Name(name)) => vec![name.as_bytes().to_vec()],
            Some(Object::Array(items)) => items
                .iter()
                .filter_map(|i| i.as_name().map(|n| n.as_bytes().to_vec()))
                .collect(),
            _ => Vec::new(),
        };
        if filters.iter().any(|f| f == b"LZW" || f == b"LZWDecode") {
            self.fail("lzw", "An inline image is compressed with LZW", None);
        }
        let is_mask = image
            .get("IM")
            .or_else(|| image.get("ImageMask"))
            .and_then(Object::as_bool)
            == Some(true);
        if !is_mask
            && let Some(space) = image.get("CS").or_else(|| image.get("ColorSpace")).cloned()
        {
            self.colour_space(&space, resources, depth);
        }
        if let Some(intent) = image.get("Intent").cloned() {
            self.rendering_intent(&intent);
        }
    }

    // A form, a tiling pattern or a glyph: its rules, then its content with
    // its own resources or else `inherited`.
    fn form(&mut self, id: ObjectId, inherited: &Dictionary, depth: usize, paint: Paint) {
        if depth > MAX_DEPTH || !self.forms.insert((id, paint)) {
            if self.transparent.contains(&id) {
                self.page_transparent = true;
            }
            return;
        }
        if !self.scanned.insert(id) {
            // Read once already with the colours set otherwise: only its
            // painting is read again.
            let dictionary = self.dictionary(&Object::Reference(id));
            let resources = match dictionary.get("Resources") {
                Some(value) => self.dictionary(value),
                None => inherited.clone(),
            };
            if let Ok(decoded) = self.resolver.stream_data(id) {
                self.scan(&decoded.data, &resources, depth, paint);
            }
            if self.transparent.contains(&id) {
                self.page_transparent = true;
            }
            return;
        }
        let dictionary = self.dictionary(&Object::Reference(id));
        if dictionary.contains_key("OPI") {
            self.fail("opi", "A form has OPI information", Some(id));
        }
        if dictionary.contains_key("Ref") {
            self.fail(
                "reference-xobject",
                "A form refers to a page of another file (/Ref)",
                Some(id),
            );
        }
        if dictionary
            .get("Subtype2")
            .and_then(Object::as_name)
            .is_some_and(|s| s.as_bytes() == b"PS")
            || dictionary.contains_key("PS")
        {
            self.fail("postscript", "A form has PostScript", Some(id));
        }
        let resources = match dictionary.get("Resources") {
            Some(value) => self.dictionary(value),
            None => inherited.clone(),
        };
        let group = self.dictionary(dictionary.get("Group").unwrap_or(&Object::Null));
        self.group(&group, &resources);
        let outer = std::mem::replace(&mut self.page_transparent, false);
        if is_transparency_group(&group) {
            self.page_transparent = true;
        }
        if let Ok(decoded) = self.resolver.stream_data(id) {
            let used = self.scan(&decoded.data, &resources, depth, paint);
            // Type 3 glyphs take the font's resources.
            let is_form = dictionary
                .get("Subtype")
                .and_then(Object::as_name)
                .is_some_and(|n| n.as_bytes() == b"Form");
            if used && is_form && !dictionary.contains_key("Resources") {
                self.no_resources("A form", Some(id));
            }
        }
        if self.page_transparent {
            self.transparent.insert(id);
        }
        self.page_transparent |= outer;
    }

    // A font: embedded, with encodings PDF/A allows, and for levels u and a
    // its text mapping to Unicode.
    fn font(&mut self, font: &Object, depth: usize) {
        // A font written in place, not as an object of its own, is checked
        // where it is used.
        let id = font.as_reference();
        if let Some(id) = id
            && !self.fonts.insert(id)
        {
            return;
        }
        let dictionary = self.dictionary(font);
        let subtype = dictionary
            .get("Subtype")
            .and_then(Object::as_name)
            .map(|n| n.as_bytes().to_vec())
            .unwrap_or_default();
        let name = dictionary
            .get("BaseFont")
            .and_then(Object::as_name)
            .map(|n| String::from_utf8_lossy(n.as_bytes()).into_owned())
            .unwrap_or_else(|| "with no name".to_string());
        let has_unicode = dictionary.contains_key("ToUnicode");
        match subtype.as_slice() {
            b"Type3" => {
                let resources = match dictionary.get("Resources") {
                    Some(value) => self.dictionary(value),
                    None => Dictionary::new(),
                };
                let glyphs = self.dictionary(dictionary.get("CharProcs").unwrap_or(&Object::Null));
                let glyphs: Vec<ObjectId> = glyphs
                    .iter()
                    .filter_map(|(_, g)| g.as_reference())
                    .collect();
                for glyph in glyphs {
                    self.form(glyph, &resources, depth + 1, Paint::SET);
                }
            }
            b"Type0" => {
                let descendants = self.get(&dictionary, "DescendantFonts");
                let descendant = descendants
                    .as_array()
                    .and_then(|d| d.first())
                    .map(|d| self.dictionary(d))
                    .unwrap_or_default();
                let descriptor =
                    self.dictionary(descendant.get("FontDescriptor").unwrap_or(&Object::Null));
                let embedded = ["FontFile", "FontFile2", "FontFile3"]
                    .iter()
                    .any(|key| descriptor.contains_key(key));
                if !embedded {
                    self.not_embedded(&name, id);
                }
                let truetype = descendant
                    .get("Subtype")
                    .and_then(Object::as_name)
                    .is_some_and(|s| s.as_bytes() == b"CIDFontType2");
                let map = self.get(&descendant, "CIDToGIDMap");
                let mapped = matches!(map, Object::Stream(_))
                    || map.as_name().is_some_and(|n| n.as_bytes() == b"Identity");
                if truetype && embedded && !mapped {
                    self.fail(
                        "font",
                        format!("The font {name} has no /CIDToGIDMap (a stream or /Identity)"),
                        id,
                    );
                }
                self.cmap(&dictionary, &descendant, &name, id);
                if self.level.unicode() && !has_unicode {
                    let encoding = dictionary
                        .get("Encoding")
                        .and_then(Object::as_name)
                        .map(|n| n.as_bytes().to_vec());
                    let info =
                        self.dictionary(descendant.get("CIDSystemInfo").unwrap_or(&Object::Null));
                    let adobe = info
                        .get("Registry")
                        .and_then(Object::as_string)
                        .is_some_and(|r| r.as_bytes() == b"Adobe");
                    let ordering = info
                        .get("Ordering")
                        .and_then(Object::as_string)
                        .map(|o| o.as_bytes().to_vec());
                    let known = adobe
                        && ordering.is_some_and(|o| ORDERINGS.contains(&o.as_slice()))
                        && encoding.is_some();
                    if !known {
                        self.no_unicode(&name, id);
                    }
                }
            }
            _ => {
                let descriptor =
                    self.dictionary(dictionary.get("FontDescriptor").unwrap_or(&Object::Null));
                let embedded = ["FontFile", "FontFile2", "FontFile3"]
                    .iter()
                    .any(|key| descriptor.contains_key(key));
                if !embedded {
                    self.not_embedded(&name, id);
                }
                let flags = self.get(&descriptor, "Flags").as_integer().unwrap_or(0);
                let symbolic = flags & 4 != 0;
                if subtype == b"TrueType" {
                    self.truetype_encoding(&dictionary, symbolic, &name, id);
                }
            }
        }
    }

    // Level u and a: each code shown in a simple font without a /ToUnicode
    // gives text, from its glyph name or its font program.
    fn shown_text(&mut self) {
        let shown = std::mem::take(&mut self.shown);
        let mut fonts: Vec<_> = shown.into_iter().collect();
        fonts.sort_unstable_by_key(|(id, _)| (id.number, id.generation));
        for (id, (page, codes)) in fonts {
            deadline::check();
            let dictionary = self.dictionary(&Object::Reference(id));
            let simple = !dictionary
                .get("Subtype")
                .and_then(Object::as_name)
                .is_some_and(|s| s.as_bytes() == b"Type0");
            if !simple {
                continue;
            }
            let mapped = dictionary.contains_key("ToUnicode");
            let limits = self.resolver.limits();
            let mut diagnostics = Diagnostics::new(0);
            let Some(Font::Simple(font)) =
                Font::read(self.resolver, &dictionary, limits, 0, &mut diagnostics)
            else {
                continue;
            };
            let name = dictionary
                .get("BaseFont")
                .and_then(Object::as_name)
                .map(|n| String::from_utf8_lossy(n.as_bytes()).into_owned())
                .unwrap_or_else(|| "with no name".to_string());
            // A /ToUnicode may not give U+0000, U+FEFF or U+FFFE.
            let wrong = mapped
                && codes.iter().any(|&code| {
                    font.text(code)
                        .is_some_and(|text| text.contains(['\0', '\u{feff}', '\u{fffe}']))
                });
            if wrong {
                self.found.add(
                    "font-unicode",
                    format!("The font {name} maps characters to U+0000, U+FEFF or U+FFFE"),
                    page,
                    Some(id),
                );
            }
            let missing = codes
                .iter()
                .filter(|&&code| {
                    font.text(code)
                        .is_none_or(|text| text.is_empty() || text == "\u{fffd}")
                })
                .count();
            if missing > 0 && !mapped {
                self.found.add(
                    "font-unicode",
                    format!("Characters of the font {name} don't map to Unicode"),
                    page,
                    Some(id),
                );
            }
        }
    }

    // The CMap of a composite font: embedded unless predefined, of the
    // character collection of the CIDFont, written as vertical or horizontal
    // as its dictionary says, and using no CMap that isn't predefined.
    fn cmap(
        &mut self,
        font: &Dictionary,
        descendant: &Dictionary,
        name: &str,
        id: Option<ObjectId>,
    ) {
        let info = self.dictionary(descendant.get("CIDSystemInfo").unwrap_or(&Object::Null));
        let collection = |checker: &mut Self, info: &Dictionary| {
            let text = |checker: &mut Self, key: &str| {
                checker
                    .get(info, key)
                    .as_string()
                    .map(|s| s.as_bytes().to_vec())
            };
            let registry = text(checker, "Registry");
            let ordering = text(checker, "Ordering");
            let supplement = checker.get(info, "Supplement").as_integer();
            (registry, ordering, supplement)
        };
        let (registry, ordering, supplement) = collection(self, &info);
        let different = || {
            format!(
                "The CMap and the CIDFont of the font {name} are of different character collections"
            )
        };
        match self.get(font, "Encoding") {
            Object::Name(cmap) => {
                let cmap = cmap.as_bytes();
                if cmap == b"Identity-H" || cmap == b"Identity-V" {
                    return;
                }
                if !PREDEFINED_CMAPS.contains(&cmap) {
                    self.fail(
                        "font",
                        format!(
                            "The CMap {} of the font {name} isn't embedded",
                            String::from_utf8_lossy(cmap)
                        ),
                        id,
                    );
                    return;
                }
                let theirs = predefined_ordering(cmap);
                if registry.as_deref() != Some(b"Adobe") || ordering.as_deref() != Some(theirs) {
                    self.fail("font", different(), id);
                }
            }
            Object::Stream(stream) => {
                let cmap = stream.dictionary().clone();
                let theirs = self.dictionary(cmap.get("CIDSystemInfo").unwrap_or(&Object::Null));
                let (their_registry, their_ordering, their_supplement) = collection(self, &theirs);
                let named = cmap
                    .get("CMapName")
                    .and_then(Object::as_name)
                    .map(|n| n.as_bytes().to_vec());
                let identity = matches!(named.as_deref(), Some(b"Identity-H" | b"Identity-V"));
                let compatible = registry.is_some()
                    && registry == their_registry
                    && ordering.is_some()
                    && ordering == their_ordering
                    && matches!((supplement, their_supplement), (Some(a), Some(b)) if a <= b);
                if !identity && !compatible {
                    self.fail("font", different(), id);
                }
                if let Some(used) = cmap.get("UseCMap").and_then(Object::as_name)
                    && !PREDEFINED_CMAPS.contains(&used.as_bytes())
                {
                    self.fail(
                        "font",
                        format!("The CMap of the font {name} uses a CMap that isn't predefined"),
                        id,
                    );
                }
                let declared = self.get(&cmap, "WMode").as_integer().unwrap_or(0);
                let program = font
                    .get("Encoding")
                    .and_then(Object::as_reference)
                    .and_then(|cmap| self.resolver.stream_data(cmap).ok())
                    .map(|decoded| written_wmode(&decoded.data).unwrap_or(0));
                if program.is_some_and(|program| program != declared) {
                    self.fail(
                        "font",
                        format!(
                            "The CMap of the font {name} and its dictionary disagree on /WMode"
                        ),
                        id,
                    );
                }
            }
            _ => {}
        }
    }

    fn not_embedded(&mut self, name: &str, id: Option<ObjectId>) {
        self.fail(
            "font-not-embedded",
            format!("The font {name} isn't embedded"),
            id,
        );
    }

    fn no_unicode(&mut self, name: &str, id: Option<ObjectId>) {
        self.fail(
            "font-unicode",
            format!("Characters of the font {name} don't map to Unicode"),
            id,
        );
    }

    // A TrueType font: a non-symbolic one is encoded by MacRoman or WinAnsi;
    // in PDF/A-1 a symbolic one has no encoding.
    fn truetype_encoding(
        &mut self,
        font: &Dictionary,
        symbolic: bool,
        name: &str,
        id: Option<ObjectId>,
    ) {
        let encoding = self.get(font, "Encoding");
        if symbolic {
            if !encoding.is_null() {
                self.fail(
                    "font",
                    format!("The symbolic TrueType font {name} has an /Encoding"),
                    id,
                );
            }
            return;
        }
        let base = match &encoding {
            Object::Name(name) => Some(name.as_bytes().to_vec()),
            Object::Dictionary(encoding) => encoding
                .get("BaseEncoding")
                .and_then(Object::as_name)
                .map(|n| n.as_bytes().to_vec()),
            _ => None,
        };
        if !matches!(
            base.as_deref(),
            Some(b"MacRomanEncoding") | Some(b"WinAnsiEncoding")
        ) {
            self.fail(
                "font",
                format!(
                    "The TrueType font {name} isn't encoded by MacRomanEncoding or WinAnsiEncoding"
                ),
                id,
            );
        }
    }

    // A page's annotations: of types PDF/A allows, printed, with appearances.
    fn annotations(&mut self, page: &Dictionary) {
        let annotations = self.get(page, "Annots");
        let annotations = annotations.as_array().unwrap_or_default().to_vec();
        for annotation in annotations {
            deadline::check();
            let id = annotation.as_reference();
            let dictionary = self.dictionary(&annotation);
            let subtype = dictionary
                .get("Subtype")
                .and_then(Object::as_name)
                .map(|n| n.as_bytes().to_vec())
                .unwrap_or_default();
            let kind = String::from_utf8_lossy(&subtype).into_owned();
            let allowed = ANNOTATIONS_1.contains(&subtype.as_slice())
                || (self.level.part >= 2 && ANNOTATIONS_2.contains(&subtype.as_slice()));
            if !allowed {
                self.fail(
                    "annotation-type",
                    format!("A {kind} annotation isn't allowed"),
                    id,
                );
                continue;
            }
            let popup = subtype == b"Popup";
            if self.level.part >= 2 && subtype == b"Widget" && dictionary.contains_key("A") {
                self.fail(
                    "form-action",
                    "A form field's widget has an action (/A)",
                    id,
                );
            }
            // A button's normal appearance is a dictionary of its states.
            let parent = self.dictionary(dictionary.get("Parent").unwrap_or(&Object::Null));
            let button = subtype == b"Widget"
                && dictionary
                    .get("FT")
                    .or_else(|| parent.get("FT"))
                    .and_then(Object::as_name)
                    .is_some_and(|t| t.as_bytes() == b"Btn");
            if button {
                let appearance = self.dictionary(dictionary.get("AP").unwrap_or(&Object::Null));
                if let Some(normal) = appearance.get("N") {
                    let states = match self.resolve(normal) {
                        Object::Dictionary(states) => !states.is_empty(),
                        _ => false,
                    };
                    if !states {
                        self.fail(
                            "annotation-appearance",
                            "A button's normal appearance isn't a dictionary of its states",
                            id,
                        );
                    }
                }
            }
            let flags = self.get(&dictionary, "F").as_integer().unwrap_or(0);
            if !popup {
                let mut hidden = flags & (1 | 2 | 32) != 0;
                if self.level.part >= 2 {
                    hidden |= flags & 256 != 0;
                }
                if flags & 4 == 0 || hidden {
                    self.fail(
                        "annotation-print",
                        format!("A {kind} annotation isn't set to print, or is set to hide"),
                        id,
                    );
                }
            }
            if self.level.part >= 2 && subtype == b"Text" && flags & (8 | 16) != 8 | 16 {
                self.fail(
                    "annotation-print",
                    "A Text annotation isn't set not to zoom and not to rotate",
                    id,
                );
            }
            if self.level.part == 1
                && let Some(alpha) = self.get(&dictionary, "CA").as_number()
                && !is_one(alpha)
            {
                self.fail(
                    "transparency",
                    format!("A {kind} annotation has /CA {alpha}"),
                    id,
                );
            }
            let rect = self.get(&dictionary, "Rect");
            let empty = rect.as_array().is_some_and(|r| {
                let n: Vec<f64> = r.iter().filter_map(Object::as_number).collect();
                n.len() == 4
                    && ((n[2] - n[0]).abs() < f64::EPSILON || (n[3] - n[1]).abs() < f64::EPSILON)
            });
            let appearance = self.get(&dictionary, "AP");
            let appearance = appearance.as_dictionary().cloned();
            let needs = !popup && subtype != b"Link" && !empty;
            match appearance {
                None if needs => self.fail(
                    "annotation-appearance",
                    format!("A {kind} annotation has no appearance (/AP)"),
                    id,
                ),
                None => {}
                Some(appearance) => {
                    if appearance.contains_key("D") || appearance.contains_key("R") {
                        self.fail(
                            "annotation-appearance",
                            format!("A {kind} annotation has appearances other than /N"),
                            id,
                        );
                    }
                    let normal = appearance.get("N").cloned();
                    match normal {
                        Some(Object::Reference(form)) => {
                            match self.resolve(&Object::Reference(form)) {
                                Object::Stream(_) => {
                                    self.form(form, &Dictionary::new(), 1, Paint::DEFAULT)
                                }
                                Object::Dictionary(states) => {
                                    let forms: Vec<ObjectId> = states
                                        .iter()
                                        .filter_map(|(_, f)| f.as_reference())
                                        .collect();
                                    for form in forms {
                                        self.form(form, &Dictionary::new(), 1, Paint::DEFAULT);
                                    }
                                }
                                _ => {}
                            }
                        }
                        Some(Object::Dictionary(states)) => {
                            let forms: Vec<ObjectId> = states
                                .iter()
                                .filter_map(|(_, f)| f.as_reference())
                                .collect();
                            for form in forms {
                                self.form(form, &Dictionary::new(), 1, Paint::DEFAULT);
                            }
                        }
                        None if needs => self.fail(
                            "annotation-appearance",
                            format!("A {kind} annotation has no normal appearance (/N)"),
                            id,
                        ),
                        _ => {}
                    }
                }
            }
        }
    }

    // The device colour spaces used: each needs an output intent of its
    // kind, or a default colour space in its place.
    fn device_colours(&mut self) {
        let intent = self.intent;
        let checks: [(Device, &'static str, Option<&[u8; 4]>); 3] = [
            (Device::Gray, "DeviceGray", None),
            (Device::Rgb, "DeviceRGB", Some(b"RGB ")),
            (Device::Cmyk, "DeviceCMYK", Some(b"CMYK")),
        ];
        for (device, name, wanted) in checks {
            let Some((page, object)) = self.device[device as usize] else {
                continue;
            };
            let met = match (intent, wanted) {
                (None, _) => false,
                (Some(_), None) => true,
                (Some(space), Some(wanted)) => &space == wanted,
            };
            if !met {
                let message = match wanted {
                    None => {
                        format!("{name} is used without an output intent or a default colour space")
                    }
                    Some(_) => format!(
                        "{name} is used without an output intent of its kind or a default colour space"
                    ),
                };
                self.found.add("device-colour", message, page, object);
            }
        }
    }

    // The catalog's rules: forms, actions, layers, presentations.
    fn catalog(&mut self, catalog: &Dictionary) {
        let names = self.dictionary(catalog.get("Names").unwrap_or(&Object::Null));
        if names.contains_key("JavaScript") {
            self.fail(
                "action",
                "The document has JavaScript (/Names /JavaScript)",
                None,
            );
        }
        if self.level.part == 1 && names.contains_key("EmbeddedFiles") {
            self.fail(
                "embedded-file",
                "PDF/A-1 doesn't allow attached files",
                None,
            );
        }
        if self.level.part >= 2 {
            if names.contains_key("AlternatePresentations") {
                self.fail(
                    "alternate-presentation",
                    "The document has alternate presentations",
                    None,
                );
            }
            if self.get(catalog, "NeedsRendering").as_bool() == Some(true) {
                self.fail(
                    "needs-rendering",
                    "The catalog has /NeedsRendering true",
                    None,
                );
            }
            let permissions = self.dictionary(catalog.get("Perms").unwrap_or(&Object::Null));
            if permissions
                .iter()
                .any(|(key, _)| !matches!(key.as_bytes(), b"UR3" | b"DocMDP"))
            {
                self.fail(
                    "permissions",
                    "The permissions (/Perms) have entries other than /UR3 and /DocMDP",
                    None,
                );
            }
        }
        let form = self.dictionary(catalog.get("AcroForm").unwrap_or(&Object::Null));
        if self.get(&form, "NeedAppearances").as_bool() == Some(true) {
            self.fail(
                "need-appearances",
                "The form asks readers to draw its fields (/NeedAppearances true)",
                None,
            );
        }
        if self.level.part >= 2 && form.contains_key("XFA") {
            self.fail("xfa", "The form has XFA", None);
        }
        if self.level.part >= 2 {
            self.signature_fields(&form);
        }
        if let Some(properties) = catalog.get("OCProperties") {
            if self.level.part == 1 {
                self.fail("optional-content", "PDF/A-1 doesn't allow layers", None);
            } else {
                let properties = self.dictionary(properties);
                let mut configurations = vec![properties.get("D").cloned().unwrap_or(Object::Null)];
                if let Object::Array(others) = self.get(&properties, "Configs") {
                    configurations.extend(others);
                }
                for configuration in configurations {
                    let configuration = self.dictionary(&configuration);
                    if !configuration.contains_key("Name") {
                        self.fail(
                            "optional-content",
                            "A configuration of layers has no /Name",
                            None,
                        );
                    }
                    if configuration.contains_key("AS") {
                        self.fail(
                            "optional-content",
                            "A configuration of layers has automatic states (/AS)",
                            None,
                        );
                    }
                }
            }
        }
    }

    // The signatures of the form's signature fields.
    fn signature_fields(&mut self, form: &Dictionary) {
        let mut stack = match self.get(form, "Fields") {
            Object::Array(fields) => fields,
            _ => return,
        };
        let mut seen = HashSet::new();
        while let Some(field) = stack.pop() {
            if let Some(id) = field.as_reference()
                && !seen.insert(id)
            {
                continue;
            }
            if seen.len() > 100_000 {
                break;
            }
            let field = self.dictionary(&field);
            if let Object::Array(kids) = self.get(&field, "Kids") {
                stack.extend(kids);
            }
            let is_signature = field
                .get("FT")
                .and_then(Object::as_name)
                .is_some_and(|t| t.as_bytes() == b"Sig");
            if let Some(value) = field.get("V").filter(|_| is_signature) {
                let signature = self.dictionary(value);
                if signature.contains_key("ByteRange") {
                    self.signature(value.as_reference(), &signature);
                }
            }
        }
    }

    // The metadata: an XMP packet that says the part and conformance, and
    // agrees with the document information.
    fn metadata(
        &mut self,
        catalog: &Dictionary,
        xmp: Option<&Xmp>,
        claimed: Option<(u8, char)>,
        info: Option<&Dictionary>,
    ) {
        let Some(entry) = catalog.get("Metadata") else {
            self.fail(
                "metadata",
                "The catalog has no XMP metadata (/Metadata)",
                None,
            );
            return;
        };
        if self.level.part == 1 {
            let stream = self.dictionary(entry);
            if stream.contains_key("Filter") {
                self.fail(
                    "metadata",
                    "The XMP metadata is compressed, which PDF/A-1 doesn't allow",
                    entry.as_reference(),
                );
            }
        }
        let Some(xmp) = xmp else {
            self.fail(
                "metadata",
                "The XMP metadata can't be read",
                entry.as_reference(),
            );
            self.fail(
                "pdfa-identification",
                "The XMP metadata doesn't say the PDF/A part and conformance (pdfaid)",
                None,
            );
            return;
        };
        match claimed {
            None => self.fail(
                "pdfa-identification",
                "The XMP metadata doesn't say the PDF/A part and conformance (pdfaid)",
                None,
            ),
            Some((part, conformance)) => {
                if part != self.level.part
                    || PdfaLevel::rank(conformance) < PdfaLevel::rank(self.level.conformance)
                {
                    self.fail(
                        "pdfa-identification",
                        format!(
                            "The XMP metadata says PDF/A-{part}{conformance}, not {}",
                            self.level
                        ),
                        None,
                    );
                }
            }
        }
        // PDF/A-2 and 3 drop this rule.
        let Some(info) = info.filter(|_| self.level.part == 1) else {
            return;
        };
        let text = |key: &str| {
            info.get(key)
                .and_then(Object::as_string)
                .map(|s| crate::document::decode_text_string(s.as_bytes()))
                .filter(|s| !s.trim().is_empty())
        };
        let pairs: [(&str, Option<String>); 6] = [
            ("Title", xmp.title()),
            ("Author", xmp.author()),
            ("Subject", xmp.subject()),
            ("Keywords", xmp.value(PDF_NS, "Keywords")),
            ("Creator", xmp.creator()),
            ("Producer", xmp.producer()),
        ];
        for (key, theirs) in pairs {
            if let Some(ours) = text(key)
                && theirs.as_deref().map(str::trim) != Some(ours.trim())
            {
                self.fail(
                    "info-xmp",
                    format!("The document information's /{key} isn't the same in the XMP metadata"),
                    None,
                );
            }
        }
        let dates: [(&str, Option<Date>); 2] = [
            ("CreationDate", xmp.creation_date()),
            ("ModDate", xmp.modification_date()),
        ];
        for (key, theirs) in dates {
            let Some(ours) = info
                .get(key)
                .and_then(Object::as_string)
                .and_then(|s| parse_date(&crate::document::decode_text_string(s.as_bytes())))
            else {
                continue;
            };
            if theirs.map(instant) != Some(instant(ours)) {
                self.fail(
                    "info-xmp",
                    format!("The document information's /{key} isn't the same in the XMP metadata"),
                    None,
                );
            }
        }
    }

    // Level a: the file is tagged, says its language, and its tags are of
    // standard types or map to them.
    fn tags(&mut self, catalog: &Dictionary, tags: Option<&crate::document::Tags>) {
        let marked = self
            .dictionary(catalog.get("MarkInfo").unwrap_or(&Object::Null))
            .get("Marked")
            .and_then(Object::as_bool)
            == Some(true);
        let Some(tags) = tags.filter(|_| marked) else {
            self.fail(
                "not-tagged",
                "The file isn't tagged (a structure tree and /MarkInfo /Marked true)",
                None,
            );
            return;
        };
        if tags.language.is_none() {
            self.fail(
                "language",
                "The catalog doesn't say the document's language (/Lang)",
                None,
            );
        }
        let mut pending: Vec<&TagElement> = tags.roots.iter().collect();
        while let Some(element) = pending.pop() {
            if !TAG_TYPES.contains(&element.kind.as_str()) {
                self.fail(
                    "structure-type",
                    format!(
                        "The tag type {} isn't standard and maps to no standard type",
                        element.kind
                    ),
                    element.id,
                );
            }
            for child in &element.children {
                if let TagNode::Element(child) = child {
                    pending.push(child);
                }
            }
        }
    }
}

struct ProfileHeader {
    class: [u8; 4],
    space: [u8; 4],
}

// The character collection (ordering) of the predefined CMap `name`: the
// Adobe one it maps to.
fn predefined_ordering(name: &[u8]) -> &'static [u8] {
    let text = String::from_utf8_lossy(name);
    if text.contains("GB") {
        b"GB1"
    } else if text.contains("CNS") || text.contains("B5") {
        b"CNS1"
    } else if text.contains("KS") {
        b"Korea1"
    } else {
        b"Japan1"
    }
}

// The `/WMode n def` of a CMap program, if it says.
fn written_wmode(program: &[u8]) -> Option<i64> {
    let text = String::from_utf8_lossy(program);
    let at = text.find("/WMode")?;
    text[at + 6..]
        .split_whitespace()
        .next()
        .and_then(|value| value.parse().ok())
}

// Whether `group` is a transparency group.
fn is_transparency_group(group: &Dictionary) -> bool {
    group
        .get("S")
        .and_then(Object::as_name)
        .is_some_and(|s| s.as_bytes() == b"Transparency")
}

// Whether `data` is a PDF that says it is PDF/A-1 or PDF/A-2.
// Whether an opacity is 1, as single-precision numbers have it: 0.9999999
// and 1.0000001 are.
fn is_one(alpha: f64) -> bool {
    (alpha - 1.0).abs() < 1e-6
}

pub(super) fn embedded_is_pdfa(data: &[u8]) -> bool {
    if !data.starts_with(b"%PDF") {
        return false;
    }
    let Ok(mut document) = Document::open(data) else {
        return false;
    };
    let catalog = document.catalog().dictionary().clone();
    read_xmp(document.resolver(), &catalog)
        .and_then(|xmp| claimed_level(&xmp))
        .is_some_and(|(part, _)| matches!(part, 1 | 2))
}

fn find_last(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .rposition(|window| window == needle)
}

// A date as minutes since 1 January 1970 in UTC, its time zone applied.
fn instant(date: Date) -> i64 {
    let (year, month, day) = (
        i64::from(date.year),
        i64::from(date.month),
        i64::from(date.day),
    );
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 1_440 + i64::from(date.hour) * 60 + i64::from(date.minute)
        - i64::from(date.utc_offset.unwrap_or(0))
}
