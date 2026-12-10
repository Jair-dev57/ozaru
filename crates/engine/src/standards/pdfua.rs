//! PDF/UA-1 (ISO 14289-1): a PDF a screen reader can read. The file is
//! tagged, all of its content is either in the tags or marked as an artifact,
//! the tags nest as PDF says (tables, lists, headings), figures and links
//! describe themselves, the language of each text is known, and the fonts
//! are embedded and map to Unicode.
//!
//! The rules on fonts are those of PDF/A-2u, so they are found by the PDF/A
//! checker and kept here with the clauses of PDF/UA.

use std::collections::{HashMap, HashSet};

use super::pdfa::{PdfaLevel, check_pdfa};
use super::{Findings, Report};
use crate::base::{Diagnostics, deadline};
use crate::content::{ContentParser, Operator, page_contents};
use crate::document::{Document, TagElement, TagNode, Tags, Xmp, read_tags, read_xmp};
use crate::syntax::{Dictionary, Object, ObjectId};
use crate::xref::{Resolver, XrefEntry};

const PDFUA_ID: &str = "http://www.aiim.org/pdfua/ns/id/";
const DC: &str = "http://purl.org/dc/elements/1.1/";

const MAX_DEPTH: usize = 32;
const MAX_STREAMS: usize = 50_000;
const MAX_ROLE_STEPS: usize = 16;
// The most cells of a table laid out on a grid.
const MAX_CELLS: usize = 100_000;

/// The standard structure types of PDF 1.7 (ISO 32000-1, 14.8.4), the ones
/// PDF/UA-1 knows.
const STANDARD: &[&str] = &[
    "Document",
    "Part",
    "Art",
    "Sect",
    "Div",
    "BlockQuote",
    "Caption",
    "TOC",
    "TOCI",
    "Index",
    "NonStruct",
    "Private",
    "P",
    "H",
    "H1",
    "H2",
    "H3",
    "H4",
    "H5",
    "H6",
    "L",
    "LI",
    "Lbl",
    "LBody",
    "Table",
    "TR",
    "TH",
    "TD",
    "THead",
    "TBody",
    "TFoot",
    "Span",
    "Quote",
    "Note",
    "Reference",
    "BibEntry",
    "Code",
    "Link",
    "Annot",
    "Ruby",
    "RB",
    "RT",
    "RP",
    "Warichu",
    "WT",
    "WP",
    "Figure",
    "Formula",
    "Form",
];

// The rules taken from the PDF/A-2u check.
const FROM_PDFA: &[&str] = &[
    "font",
    "font-not-embedded",
    "font-unicode",
    "reference-xobject",
];

/// Checks `document` against PDF/UA-1.
pub fn check_pdfua(document: &mut Document<'_>) -> Report {
    let mut found = Findings::default();
    let shared = check_pdfa(document, PdfaLevel::new(2, 'u'));
    for failure in shared.failures {
        if FROM_PDFA.contains(&failure.rule) {
            found.absorb(failure);
        }
    }
    let catalog = document.catalog().dictionary().clone();
    let xmp = read_xmp(document.resolver(), &catalog);
    let tags = read_tags(document);
    let pages: Vec<_> = document.pages().to_vec();
    let claimed = xmp
        .as_ref()
        .and_then(|xmp| xmp.value(PDFUA_ID, "part"))
        .map(|part| format!("PDF/UA-{}", part.trim()));
    let mut checker = Checker {
        resolver: document.resolver(),
        found,
        page: None,
        roles: Dictionary::new(),
        language: None,
        tagged_content: HashMap::new(),
        annotations: HashMap::new(),
        forms: HashSet::new(),
        streams: 0,
        element_ids: HashSet::new(),
        header_references: Vec::new(),
    };
    checker.file();
    checker.metadata(&catalog, xmp.as_ref());
    checker.structure(&catalog, tags.as_ref());
    for (index, page) in pages.iter().enumerate() {
        deadline::check();
        checker.page = Some(index);
        let resources = page
            .attribute("Resources")
            .map(|r| checker.dictionary(r))
            .unwrap_or_default();
        let mut diagnostics = Diagnostics::new(0);
        let (data, _) = page_contents(checker.resolver, page, &mut diagnostics);
        checker.scan(&data, &resources, Stream::Page(index), Mark::None, false, 0);
        let crop = page
            .attribute("CropBox")
            .or_else(|| page.attribute("MediaBox"))
            .cloned()
            .map(|b| checker.resolve(&b))
            .and_then(|b| rectangle(&b));
        checker.annotations(page.dictionary(), crop);
    }
    checker.page = None;
    checker.outlines(&catalog);
    checker.catalog(&catalog);
    checker.objects();
    checker
        .found
        .report("PDF/UA-1".to_string(), claimed, clause)
}

// The clause of ISO 14289-1 a rule comes from.
fn clause(rule: &str) -> &'static str {
    match rule {
        "pdfua-identification" => "5",
        "header" => "6.1",
        "not-tagged" => "6.2",
        "suspects" | "untagged-content" | "artifact-in-tags" | "tags-in-artifact" | "role-map"
        | "structure-type" | "structure-parent" | "structure-tree" | "metadata" | "title"
        | "display-title" => "7.1",
        "language" | "table-structure" | "table-regular" | "list-structure" | "toc-structure" => {
            "7.2"
        }
        "figure-alt" => "7.3",
        "headings" => "7.4",
        "table-headers" => "7.5",
        "formula-alt" => "7.7",
        "note-id" => "7.9",
        "optional-content" => "7.10",
        "embedded-file" => "7.11",
        "xfa" => "7.15",
        "permissions" => "7.16",
        "annotation-tag" | "annotation-alt" => "7.18.1",
        "form-field" => "7.18.4",
        "link" => "7.18.5",
        "media" => "7.18.6",
        "printer-mark" => "7.18.8",
        "annotation-type" => "7.18.2",
        "tab-order" => "7.18.3",
        "reference-xobject" => "7.20",
        "font" => "7.21",
        "font-not-embedded" => "7.21.4.1",
        "font-unicode" => "7.21.7",
        _ => "",
    }
}

// Where a marked-content identifier is: a page's own content, or a form's.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Stream {
    Page(usize),
    Form(ObjectId),
}

// What the content being read is inside of.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Mark {
    None,
    Tagged,
    Artifact,
}

struct Checker<'r, 'a> {
    resolver: &'r mut Resolver<'a>,
    found: Findings,
    page: Option<usize>,
    // The role map of the structure tree.
    roles: Dictionary,
    // The document's language (/Lang of the catalog), if it says.
    language: Option<String>,
    // The marked content the tags own.
    // and whether the language of each is known from the tags.
    tagged_content: HashMap<(Stream, i64), bool>,
    // Each annotation in the tags: the standard type of its element and
    // whether the element has an alternate description.
    // and whether its language is known.
    annotations: HashMap<ObjectId, (String, bool, bool)>,
    // Forms read already, with what they were drawn inside of.
    forms: HashSet<(ObjectId, Mark, bool)>,
    streams: usize,
    // The /ID of each element, and the /Headers of cells that name them.
    element_ids: HashSet<Vec<u8>>,
    header_references: Vec<(Vec<u8>, Option<ObjectId>)>,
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

    fn text(&mut self, dictionary: &Dictionary, key: &str) -> Option<String> {
        self.get(dictionary, key)
            .as_string()
            .map(|s| crate::document::decode_text_string(s.as_bytes()))
    }

    // The header: `%PDF-1.n` and a line break.
    fn file(&mut self) {
        let file = self.resolver.file();
        let ok = file.len() > 8
            && file.starts_with(b"%PDF-1.")
            && file[7].is_ascii_digit()
            && matches!(file[8], b'\r' | b'\n');
        if !ok {
            self.fail(
                "header",
                "The file doesn't start with a %PDF-1.n header on a line of its own",
                None,
            );
        }
        let encrypt = self.resolver.trailer().get("Encrypt").cloned();
        if let Some(encrypt) = encrypt {
            let encrypt = self.dictionary(&encrypt);
            let allowed = self
                .get(&encrypt, "P")
                .as_integer()
                .is_some_and(|p| p & 512 != 0);
            if !allowed {
                self.fail(
                    "permissions",
                    "The file is protected so that assistive technology can't read its text (bit 10 of /P)",
                    None,
                );
            }
        }
    }

    // The XMP metadata: it says PDF/UA-1 and the title, and the title is
    // what viewers show.
    fn metadata(&mut self, catalog: &Dictionary, xmp: Option<&Xmp>) {
        match xmp {
            None => {
                if catalog.contains_key("Metadata") {
                    self.fail("metadata", "The XMP metadata can't be read", None);
                    self.fail(
                        "pdfua-identification",
                        "The XMP metadata doesn't say PDF/UA-1 (pdfuaid:part)",
                        None,
                    );
                } else {
                    self.fail(
                        "metadata",
                        "The catalog has no XMP metadata (/Metadata)",
                        None,
                    );
                }
            }
            Some(xmp) => {
                match xmp.value(PDFUA_ID, "part") {
                    None => self.fail(
                        "pdfua-identification",
                        "The XMP metadata doesn't say PDF/UA-1 (pdfuaid:part)",
                        None,
                    ),
                    Some(part) if part.trim() != "1" => self.fail(
                        "pdfua-identification",
                        format!("The XMP metadata says PDF/UA-{}, not PDF/UA-1", part.trim()),
                        None,
                    ),
                    Some(_) => {}
                }
                let declared = format!("=\"{PDFUA_ID}\"");
                let declared_single = format!("='{PDFUA_ID}'");
                let xml = xmp.xml();
                let wrong_prefix = xml.match_indices("xmlns:").any(|(at, _)| {
                    let rest = &xml[at + 6..];
                    let prefix_end = rest.find('=').unwrap_or(0);
                    let value = &rest[prefix_end..];
                    (value.starts_with(&declared) || value.starts_with(&declared_single))
                        && rest[..prefix_end].trim() != "pdfuaid"
                });
                if wrong_prefix {
                    self.fail(
                        "pdfua-identification",
                        "The PDF/UA identification isn't written with the prefix pdfuaid",
                        None,
                    );
                }
                if xmp.value(DC, "title").is_none() {
                    self.fail("title", "The XMP metadata has no title (dc:title)", None);
                }
            }
        }
        let preferences =
            self.dictionary(catalog.get("ViewerPreferences").unwrap_or(&Object::Null));
        if self.get(&preferences, "DisplayDocTitle").as_bool() != Some(true) {
            self.fail(
                "display-title",
                "Viewers aren't asked to show the title rather than the file name (/DisplayDocTitle)",
                None,
            );
        }
    }

    // The structure tree: marked, its types standard or mapped to them, and
    // each element where PDF/UA puts it.
    fn structure(&mut self, catalog: &Dictionary, tags: Option<&Tags>) {
        let info = self.dictionary(catalog.get("MarkInfo").unwrap_or(&Object::Null));
        if self.get(&info, "Marked").as_bool() != Some(true) {
            self.fail(
                "not-tagged",
                "The catalog doesn't say the file is tagged (/MarkInfo /Marked true)",
                None,
            );
        }
        if self.get(&info, "Suspects").as_bool() == Some(true) {
            self.fail(
                "suspects",
                "The catalog says the tags may be wrong (/MarkInfo /Suspects true)",
                None,
            );
        }
        self.language = self.text(catalog, "Lang").filter(|l| !l.is_empty());
        if let Some(language) = self.language.clone() {
            self.language_value(&language, None);
        }
        let Some(tags) = tags else {
            self.fail(
                "structure-tree",
                "The file has no structure tree (/StructTreeRoot)",
                None,
            );
            return;
        };
        let root = self.dictionary(catalog.get("StructTreeRoot").unwrap_or(&Object::Null));
        self.roles = self.dictionary(root.get("RoleMap").unwrap_or(&Object::Null));
        self.role_map();
        let tree = root.get("IDTree").cloned().unwrap_or(Object::Null);
        self.id_tree(&tree, 0);
        let mut walk = Walk::default();
        let language = self.language.clone();
        for element in &tags.roots {
            self.element(element, None, language.as_deref(), &mut walk, 0);
        }
        let references = std::mem::take(&mut self.header_references);
        for (name, cell) in references {
            if !self.element_ids.contains(&name) {
                self.fail(
                    "table-headers",
                    format!(
                        "A table cell names a header {} that no element has as /ID",
                        String::from_utf8_lossy(&name)
                    ),
                    cell,
                );
            }
        }
        if walk.uses_h && walk.uses_hn {
            self.fail(
                "headings",
                "The headings are both H and H1 to H6; a document uses one kind",
                None,
            );
        }
    }

    // The names of the /IDTree, as element identifiers.
    fn id_tree(&mut self, node: &Object, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let node = self.dictionary(node);
        if let Object::Array(names) = self.get(&node, "Names") {
            for name in names.iter().step_by(2) {
                if let Some(name) = name.as_string() {
                    self.element_ids.insert(name.as_bytes().to_vec());
                }
            }
        }
        if let Object::Array(kids) = self.get(&node, "Kids") {
            for kid in kids {
                self.id_tree(&kid, depth + 1);
            }
        }
    }

    // The role map: no standard type mapped to another, and no cycles.
    fn role_map(&mut self) {
        let roles: Vec<(Vec<u8>, Object)> = self
            .roles
            .iter()
            .map(|(key, value)| (key.as_bytes().to_vec(), value.clone()))
            .collect();
        for (key, value) in roles {
            let name = String::from_utf8_lossy(&key).into_owned();
            let target = value.as_name().map(|n| n.as_bytes().to_vec());
            if target.as_deref() == Some(key.as_slice()) {
                self.fail(
                    "role-map",
                    format!("The role map maps {name} to itself, a circle"),
                    None,
                );
                continue;
            }
            if STANDARD.contains(&name.as_str()) {
                self.fail(
                    "role-map",
                    format!("The role map maps the standard type {name} to another"),
                    None,
                );
                continue;
            }
            let mut seen = HashSet::from([key.clone()]);
            let mut current = target;
            for _ in 0..MAX_ROLE_STEPS {
                let Some(next) = current.take() else {
                    break;
                };
                if STANDARD.contains(&String::from_utf8_lossy(&next).as_ref()) {
                    break;
                }
                if !seen.insert(next.clone()) {
                    self.fail(
                        "role-map",
                        format!("The role map goes round in a circle from {name}"),
                        None,
                    );
                    break;
                }
                current = self
                    .roles
                    .get(next.as_slice())
                    .and_then(Object::as_name)
                    .map(|n| n.as_bytes().to_vec());
            }
        }
    }

    // The standard type of PDF 1.7 `tag` stands for, through the role map.
    fn kind(&self, tag: &str) -> Option<String> {
        let mut current = tag.to_string();
        for _ in 0..MAX_ROLE_STEPS {
            if STANDARD.contains(&current.as_str()) {
                return Some(current);
            }
            current = self
                .roles
                .get(current.as_bytes())
                .and_then(Object::as_name)
                .map(|n| String::from_utf8_lossy(n.as_bytes()).into_owned())?;
        }
        None
    }

    // An element and those inside it.
    fn element(
        &mut self,
        element: &TagElement,
        parent: Option<&str>,
        language: Option<&str>,
        walk: &mut Walk,
        depth: usize,
    ) {
        if depth > 200 {
            return;
        }
        deadline::check();
        let id = element.id;
        let raw = match id {
            Some(id) => self.dictionary(&Object::Reference(id)),
            None => Dictionary::new(),
        };
        if let Some(own) = raw.get("ID").and_then(Object::as_string) {
            self.element_ids.insert(own.as_bytes().to_vec());
        }
        if !raw.contains_key("P") {
            self.fail(
                "structure-parent",
                "A structure element doesn't name its parent (/P)",
                id,
            );
        }
        let kind = match self.kind(&element.tag) {
            Some(kind) => kind,
            None => {
                self.fail(
                    "structure-type",
                    format!(
                        "The tag type {} isn't a standard type of PDF 1.7 and maps to none",
                        element.tag
                    ),
                    id,
                );
                element.tag.clone()
            }
        };
        if let Some(own) = element.language.as_deref().filter(|l| !l.is_empty()) {
            self.language_value(own, id);
        }
        let language = element
            .language
            .as_deref()
            .filter(|l| !l.is_empty())
            .or(language);
        if language.is_none() {
            for (what, value) in [
                ("alternate description (/Alt)", &element.alt),
                ("actual text (/ActualText)", &element.actual_text),
                ("expansion (/E)", &element.expansion),
            ] {
                if value.is_some() {
                    self.fail(
                        "language",
                        format!("The language of an element's {what} isn't known"),
                        id,
                    );
                }
            }
        }
        let described =
            |text: &Option<String>| text.as_deref().is_some_and(|t| !t.trim().is_empty());
        // A non-empty /Alt, or an /ActualText even empty (it says the
        // element stands for no text).
        let has_alt = described(&element.alt) || raw.contains_key("ActualText");
        match kind.as_str() {
            "Figure" if !has_alt => self.fail(
                "figure-alt",
                "A figure has no alternate description (/Alt) or actual text",
                id,
            ),
            "Formula" if !has_alt => self.fail(
                "formula-alt",
                "A formula has no alternate description (/Alt) or actual text",
                id,
            ),
            "Note" => match self.text(&raw, "ID").or_else(|| {
                raw.get("ID")
                    .and_then(Object::as_string)
                    .map(|s| String::from_utf8_lossy(s.as_bytes()).into_owned())
            }) {
                None => self.fail("note-id", "A note has no /ID", id),
                Some(note) if note.is_empty() => self.fail("note-id", "A note's /ID is empty", id),
                Some(note) => {
                    if !walk.notes.insert(note.clone()) {
                        self.fail("note-id", format!("Two notes have the /ID {note}"), id);
                    }
                }
            },
            "H" => walk.uses_h = true,
            _ => {}
        }
        if let Some(level) = heading_level(&kind) {
            walk.uses_hn = true;
            let ok = match walk.last_heading {
                None => level == 1,
                Some(last) => level <= last + 1,
            };
            if !ok {
                let message = if walk.last_heading.is_none() {
                    format!("The first heading is H{level}, not H1")
                } else {
                    format!(
                        "A heading H{level} follows an H{}, skipping a level",
                        walk.last_heading.unwrap_or(0)
                    )
                };
                self.fail("headings", message, id);
            }
            walk.last_heading = Some(level);
        }
        // What is inside.
        let mut kinds: Vec<String> = Vec::new();
        let mut headings = 0;
        for child in &element.children {
            match child {
                TagNode::Element(child) => {
                    let child_kind = self.kind(&child.tag).unwrap_or_else(|| child.tag.clone());
                    if child_kind == "H" {
                        headings += 1;
                    }
                    kinds.push(child_kind);
                }
                TagNode::Content { page, mcid, stream } => {
                    let key = match (stream, page) {
                        (Some(form), _) => Some(Stream::Form(*form)),
                        (None, Some(page)) => Some(Stream::Page(*page)),
                        (None, None) => element.page.map(Stream::Page),
                    };
                    if let Some(key) = key {
                        self.tagged_content.insert((key, *mcid), language.is_some());
                    }
                }
                TagNode::Object { id: object, .. } => {
                    self.annotations.insert(
                        *object,
                        (kind.clone(), described(&element.alt), language.is_some()),
                    );
                }
            }
        }
        if headings > 1 {
            self.fail(
                "headings",
                "An element has more than one H heading inside it",
                id,
            );
        }
        self.nesting(&kind, parent, &kinds, id);
        if kind == "Table" {
            self.table(element, id);
        }
        for child in &element.children {
            if let TagNode::Element(child) = child {
                self.element(child, Some(&kind), language, walk, depth + 1);
            }
        }
    }

    // A language tag as BCP 47 writes them: `es`, `es-CO`, `zh-Hant-TW`.
    fn language_value(&mut self, language: &str, id: Option<ObjectId>) {
        let mut parts = language.split('-');
        let first = parts.next().unwrap_or_default();
        let ok = (1..=8).contains(&first.len())
            && first.chars().all(|c| c.is_ascii_alphabetic())
            && parts.all(|p| {
                (1..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric())
            });
        if !ok {
            self.fail(
                "language",
                format!("{language} isn't a language tag (such as en or es-CO)"),
                id,
            );
        }
    }

    // Where tables, lists and tables of contents go, and what they hold.
    fn nesting(&mut self, kind: &str, parent: Option<&str>, kids: &[String], id: Option<ObjectId>) {
        let parent = parent.unwrap_or("");
        let inside = |allowed: &[&str]| allowed.contains(&parent);
        let (rule, ok_parent): (&'static str, bool) = match kind {
            "TR" => (
                "table-structure",
                inside(&["Table", "THead", "TBody", "TFoot"]),
            ),
            "THead" | "TBody" | "TFoot" => ("table-structure", inside(&["Table"])),
            "TH" | "TD" => ("table-structure", inside(&["TR"])),
            "LI" => ("list-structure", inside(&["L"])),
            "LBody" => ("list-structure", inside(&["LI"])),
            "TOCI" => ("toc-structure", inside(&["TOC"])),
            _ => ("", true),
        };
        if !ok_parent {
            let place = if parent.is_empty() { "the top" } else { parent };
            self.fail(rule, format!("A {kind} element is inside {place}"), id);
        }
        let holds = |allowed: &[&str]| kids.iter().all(|k| allowed.contains(&k.as_str()));
        let caption_at = |first_only: bool| {
            kids.iter()
                .enumerate()
                .all(|(at, k)| k != "Caption" || at == 0 || (!first_only && at + 1 == kids.len()))
        };
        let count = |name: &str| kids.iter().filter(|k| k.as_str() == name).count();
        let mut wrong = |rule: &'static str, message: String| {
            self.found.add(rule, message, self.page, id);
        };
        match kind {
            "Table" => {
                if !holds(&["TR", "THead", "TBody", "TFoot", "Caption"]) {
                    wrong(
                        "table-structure",
                        "A Table holds elements other than TR, THead, TBody, TFoot and Caption"
                            .into(),
                    );
                }
                if count("THead") > 1 || count("TFoot") > 1 || count("Caption") > 1 {
                    wrong(
                        "table-structure",
                        "A Table has more than one THead, TFoot or Caption".into(),
                    );
                }
                if (count("THead") > 0 || count("TFoot") > 0) && count("TBody") == 0 {
                    wrong(
                        "table-structure",
                        "A Table with a THead or TFoot has no TBody".into(),
                    );
                }
                if !caption_at(false) {
                    wrong(
                        "table-structure",
                        "A Table's Caption isn't its first or last element".into(),
                    );
                }
            }
            "TR" if !holds(&["TH", "TD"]) => wrong(
                "table-structure",
                "A TR holds elements other than TH and TD".into(),
            ),
            "THead" | "TBody" | "TFoot" if !holds(&["TR"]) => wrong(
                "table-structure",
                format!("A {kind} holds elements other than TR"),
            ),
            "L" => {
                if !holds(&["L", "LI", "Caption"]) {
                    wrong(
                        "list-structure",
                        "An L holds elements other than L, LI and Caption".into(),
                    );
                }
                if !caption_at(true) {
                    wrong(
                        "list-structure",
                        "An L's Caption isn't its first element".into(),
                    );
                }
            }
            "LI" if !holds(&["Lbl", "LBody"]) => wrong(
                "list-structure",
                "An LI holds elements other than Lbl and LBody".into(),
            ),
            "TOC" => {
                if !holds(&["TOC", "TOCI", "Caption"]) {
                    wrong(
                        "toc-structure",
                        "A TOC holds elements other than TOC, TOCI and Caption".into(),
                    );
                }
                if !caption_at(true) {
                    wrong(
                        "toc-structure",
                        "A TOC's Caption isn't its first element".into(),
                    );
                }
            }
            _ => {}
        }
    }

    // A table laid on a grid: every row as wide, and each data cell with a
    // header it belongs to, by /Headers or by the /Scope of a TH.
    fn table(&mut self, table: &TagElement, id: Option<ObjectId>) {
        let mut rows: Vec<&TagElement> = Vec::new();
        for child in elements(table) {
            match self.kind(&child.tag).as_deref() {
                Some("TR") => rows.push(child),
                Some("THead" | "TBody" | "TFoot") => rows
                    .extend(elements(child).filter(|r| self.kind(&r.tag).as_deref() == Some("TR"))),
                _ => {}
            }
        }
        // Each slot of the grid: the cell in it.
        let mut grid: Vec<Vec<Option<usize>>> = vec![Vec::new(); rows.len()];
        let mut cells: Vec<Cell> = Vec::new();
        let mut regular = true;
        for (r, row) in rows.iter().enumerate() {
            for cell in elements(row) {
                let kind = self.kind(&cell.tag).unwrap_or_default();
                if kind != "TH" && kind != "TD" {
                    continue;
                }
                if cells.len() >= MAX_CELLS {
                    return;
                }
                let raw = match cell.id {
                    Some(cell) => self.dictionary(&Object::Reference(cell)),
                    None => Dictionary::new(),
                };
                let span = |checker: &mut Self, key: &str| {
                    checker
                        .attribute(&raw, key)
                        .and_then(|v| v.as_integer())
                        .and_then(|v| usize::try_from(v).ok())
                        .filter(|&v| v >= 1)
                        .unwrap_or(1)
                        .min(1000)
                };
                let columns = span(self, "ColSpan");
                let row_span = span(self, "RowSpan");
                let scope = self
                    .attribute(&raw, "Scope")
                    .and_then(|v| v.as_name().map(|n| n.as_bytes().to_vec()));
                let headers = match self.attribute(&raw, "Headers") {
                    Some(Object::Array(names)) => {
                        for name in names {
                            if let Some(name) = self.resolve(&name).as_string() {
                                self.header_references
                                    .push((name.as_bytes().to_vec(), cell.id));
                            }
                        }
                        true
                    }
                    Some(_) => true,
                    None => false,
                };
                let mut column = grid[r]
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or(grid[r].len());
                while grid[r].get(column).is_some_and(Option::is_some) {
                    column += 1;
                }
                let index = cells.len();
                cells.push(Cell {
                    header: kind == "TH",
                    scope,
                    headers,
                    row: r,
                    column,
                    columns,
                    rows: row_span,
                    id: cell.id,
                    empty: cell.children.is_empty(),
                });
                for slot_row in r..r + row_span {
                    if slot_row >= grid.len() {
                        regular = false;
                        break;
                    }
                    let line = &mut grid[slot_row];
                    if line.len() < column + columns {
                        line.resize(column + columns, None);
                    }
                    for slot in &mut line[column..column + columns] {
                        if slot.is_some() {
                            regular = false;
                        }
                        *slot = Some(index);
                    }
                }
            }
        }
        let widths: Vec<usize> = grid
            .iter()
            .map(|row| row.iter().filter(|slot| slot.is_some()).count())
            .collect();
        if !regular || widths.windows(2).any(|w| w[0] != w[1]) {
            self.fail(
                "table-regular",
                "A table's rows aren't all as wide, or its cells overlap (with their spans)",
                id,
            );
        }
        // Headers: a TD belongs to a TH of its row (scope Row or Both) or
        // column (Column or Both), unless it names its headers.
        let any_header = cells.iter().any(|c| c.header);
        let scoped = |cell: &Cell, kind: &[u8]| {
            cell.scope
                .as_deref()
                .is_some_and(|s| s == kind || s == b"Both")
        };
        for cell in cells.iter().filter(|c| !c.header && !c.headers && !c.empty) {
            let connected = any_header
                && cells.iter().any(|h| {
                    h.header
                        && (scoped(h, b"Row") && overlap(h.row, h.rows, cell.row, cell.rows)
                            || scoped(h, b"Column")
                                && overlap(h.column, h.columns, cell.column, cell.columns))
                });
            if !connected {
                self.fail(
                    "table-headers",
                    "A table cell has no header: no TH of its row or column with /Scope, and no /Headers",
                    cell.id.or(id),
                );
            }
        }
    }

    // The value of the attribute `key` of a structure element: in its /A,
    // or in a class of its /C.
    fn attribute(&mut self, element: &Dictionary, key: &str) -> Option<Object> {
        let mut owners: Vec<Object> = Vec::new();
        match self.get(element, "A") {
            Object::Array(items) => owners.extend(
                items
                    .into_iter()
                    .filter(|i| !matches!(i, Object::Integer(_))),
            ),
            Object::Null => {}
            other => owners.push(other),
        }
        for owner in owners {
            let owner = self.dictionary(&owner);
            if let Some(value) = owner.get(key) {
                return Some(self.resolve(value));
            }
        }
        None
    }

    // The operations of a content stream: what it paints is in the tags or
    // marked as an artifact.
    fn scan(
        &mut self,
        data: &[u8],
        resources: &Dictionary,
        stream: Stream,
        outer: Mark,
        outer_language: bool,
        depth: usize,
    ) {
        if depth > MAX_DEPTH || self.streams >= MAX_STREAMS {
            return;
        }
        self.streams += 1;
        let mut parser = ContentParser::new(data, self.resolver.limits());
        let mut marks: Vec<Mark> = Vec::new();
        // Whether each marked sequence makes the language known.
        let mut languages: Vec<bool> = Vec::new();
        let mut untagged = 0usize;
        let mut unknown_language = 0usize;
        while let Some(operation) = parser.next_operation() {
            let operator = operation.operator;
            let operands: Vec<Object> = operation.operands.to_vec();
            let current = marks
                .iter()
                .rev()
                .copied()
                .find(|m| *m != Mark::None)
                .unwrap_or(outer);
            let language = outer_language || languages.iter().any(|known| *known);
            match operator {
                Operator::BeginMarkedContent | Operator::BeginMarkedContentWithProperties => {
                    let tag = operands
                        .first()
                        .and_then(Object::as_name)
                        .map(|n| n.as_bytes().to_vec())
                        .unwrap_or_default();
                    let properties = match operands.get(1) {
                        Some(Object::Name(name)) => {
                            let name = String::from_utf8_lossy(name.as_bytes()).into_owned();
                            let all = self
                                .dictionary(resources.get("Properties").unwrap_or(&Object::Null));
                            self.dictionary(all.get(name.as_str()).unwrap_or(&Object::Null))
                        }
                        Some(other) => self.dictionary(other),
                        None => Dictionary::new(),
                    };
                    let mut own_language = properties
                        .get("Lang")
                        .and_then(Object::as_string)
                        .is_some_and(|l| !l.as_bytes().is_empty());
                    let mark = if tag == b"Artifact" {
                        if current == Mark::Tagged {
                            self.fail(
                                "artifact-in-tags",
                                "Content marked as an artifact is inside tagged content",
                                None,
                            );
                        }
                        Mark::Artifact
                    } else if let Some(mcid) = properties.get("MCID").and_then(Object::as_integer) {
                        if current == Mark::Artifact {
                            self.fail(
                                "tags-in-artifact",
                                "Tagged content is inside content marked as an artifact",
                                None,
                            );
                        }
                        match self.tagged_content.get(&(stream, mcid)) {
                            Some(known) => {
                                own_language |= *known;
                                Mark::Tagged
                            }
                            None => Mark::None,
                        }
                    } else {
                        Mark::None
                    };
                    marks.push(mark);
                    languages.push(own_language);
                }
                Operator::EndMarkedContent => {
                    marks.pop();
                    languages.pop();
                }
                Operator::ShowText
                | Operator::ShowTextAdjusted
                | Operator::NextLineShowText
                | Operator::NextLineShowTextSpaced
                    if current == Mark::Tagged && !language && self.language.is_none() =>
                {
                    unknown_language += 1;
                }
                Operator::ShowText
                | Operator::ShowTextAdjusted
                | Operator::NextLineShowText
                | Operator::NextLineShowTextSpaced
                | Operator::Stroke
                | Operator::CloseAndStroke
                | Operator::Fill
                | Operator::FillObsolete
                | Operator::FillEvenOdd
                | Operator::FillAndStroke
                | Operator::FillEvenOddAndStroke
                | Operator::CloseFillAndStroke
                | Operator::CloseFillEvenOddAndStroke
                | Operator::PaintShading
                | Operator::InlineImage => {
                    if current == Mark::None {
                        untagged += 1;
                    }
                }
                Operator::PaintXObject => {
                    let Some(Object::Name(name)) = operands.first() else {
                        continue;
                    };
                    let name = String::from_utf8_lossy(name.as_bytes()).into_owned();
                    let all = self.dictionary(resources.get("XObject").unwrap_or(&Object::Null));
                    let Some(object) = all.get(name.as_str()).cloned() else {
                        continue;
                    };
                    let dictionary = self.dictionary(&object);
                    let subtype = dictionary
                        .get("Subtype")
                        .and_then(Object::as_name)
                        .map(|n| n.as_bytes().to_vec());
                    match (subtype.as_deref(), object.as_reference()) {
                        (Some(b"Form"), Some(form)) => {
                            if self.forms.insert((form, current, language)) {
                                let inner = match dictionary.get("Resources") {
                                    Some(value) => self.dictionary(value),
                                    None => resources.clone(),
                                };
                                if let Ok(decoded) = self.resolver.stream_data(form) {
                                    // Marked content of a form with its own
                                    // /StructParents is looked up in it.
                                    let key = if dictionary.contains_key("StructParents") {
                                        Stream::Form(form)
                                    } else {
                                        stream
                                    };
                                    self.scan(
                                        &decoded.data,
                                        &inner,
                                        key,
                                        current,
                                        language,
                                        depth + 1,
                                    );
                                }
                            }
                        }
                        _ => {
                            if current == Mark::None {
                                untagged += 1;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if unknown_language > 0 {
            self.fail(
                "language",
                "The language of text isn't known: no /Lang in the catalog, the tags or the marked content",
                None,
            );
        }
        if untagged > 0 {
            self.fail(
                "untagged-content",
                "Content is neither in the tags nor marked as an artifact",
                None,
            );
        }
    }

    // A page's annotations: in the tags, described, in a tab order that
    // follows the structure.
    fn annotations(&mut self, page: &Dictionary, crop: Option<[f64; 4]>) {
        let annotations = self.get(page, "Annots");
        let annotations = annotations.as_array().unwrap_or_default().to_vec();
        if annotations.is_empty() {
            return;
        }
        if self
            .get(page, "Tabs")
            .as_name()
            .map(|n| n.as_bytes().to_vec())
            != Some(b"S".to_vec())
        {
            self.fail(
                "tab-order",
                "A page with annotations doesn't move between them in the order of the tags (/Tabs /S)",
                None,
            );
        }
        for annotation in annotations {
            deadline::check();
            let id = annotation.as_reference();
            let dictionary = self.dictionary(&annotation);
            let subtype = dictionary
                .get("Subtype")
                .and_then(Object::as_name)
                .map(|n| String::from_utf8_lossy(n.as_bytes()).into_owned())
                .unwrap_or_default();
            if subtype == "TrapNet" {
                self.fail("annotation-type", "A TrapNet annotation isn't allowed", id);
                continue;
            }
            let flags = self.get(&dictionary, "F").as_integer().unwrap_or(0);
            let tagged = id.and_then(|id| self.annotations.get(&id).cloned());
            let rect = rectangle(&self.get(&dictionary, "Rect"));
            let outside = match (rect, crop) {
                (Some(r), Some(c)) => r[2] <= c[0] || r[0] >= c[2] || r[3] <= c[1] || r[1] >= c[3],
                _ => false,
            };
            if flags & 2 != 0 || subtype == "Popup" || outside {
                continue;
            }
            if subtype == "PrinterMark" {
                if tagged.is_some() {
                    self.fail(
                        "printer-mark",
                        "A PrinterMark annotation is in the tags; it is an artifact",
                        id,
                    );
                }
                continue;
            }
            let (wanted, rule) = match subtype.as_str() {
                "Link" => ("Link", "link"),
                "Widget" => ("Form", "form-field"),
                _ => ("Annot", "annotation-tag"),
            };
            if tagged.as_ref().is_none_or(|(kind, _, _)| kind != wanted) {
                self.fail(
                    rule,
                    format!("A {subtype} annotation isn't inside a {wanted} tag"),
                    id,
                );
            }
            let alt = tagged.as_ref().is_some_and(|(_, alt, _)| *alt);
            let element_language = tagged.as_ref().is_some_and(|(_, _, language)| *language);
            let contents = self
                .text(&dictionary, "Contents")
                .filter(|c| !c.trim().is_empty());
            if subtype == "Widget" {
                if !alt && !self.field_has_name(&dictionary) {
                    self.fail(
                        "annotation-alt",
                        "A form field has no name for people (/TU), and its widget no /Alt",
                        id,
                    );
                }
            } else if contents.is_none() && !alt {
                let message =
                    format!("A {subtype} annotation has no description (/Contents or /Alt)");
                self.fail("annotation-alt", message.clone(), id);
                if subtype == "Link" {
                    self.fail("link", message, id);
                }
            }
            if contents.is_some()
                && self.language.is_none()
                && !element_language
                && !dictionary.contains_key("Lang")
            {
                self.fail(
                    "language",
                    "The language of an annotation's /Contents isn't known",
                    id,
                );
            }
        }
    }

    // Whether the field of a widget has /TU: the widget itself when it is
    // the field too (it has /T), or else its /Parent.
    fn field_has_name(&mut self, widget: &Dictionary) -> bool {
        let field = if widget.contains_key("T") {
            widget.clone()
        } else {
            match widget.get("Parent").cloned() {
                Some(parent) => self.dictionary(&parent),
                None => widget.clone(),
            }
        };
        self.text(&field, "TU")
            .is_some_and(|t| !t.trim().is_empty())
    }

    // Bookmarks are text too: without the document's language, theirs isn't
    // known.
    fn outlines(&mut self, catalog: &Dictionary) {
        if self.language.is_some() {
            return;
        }
        let outlines = self.dictionary(catalog.get("Outlines").unwrap_or(&Object::Null));
        if outlines.contains_key("First") {
            self.fail(
                "language",
                "The language of the bookmarks isn't known (no /Lang in the catalog)",
                None,
            );
        }
    }

    // Layers and forms.
    fn catalog(&mut self, catalog: &Dictionary) {
        let properties = self.dictionary(catalog.get("OCProperties").unwrap_or(&Object::Null));
        let mut configurations: Vec<Object> = properties.get("D").cloned().into_iter().collect();
        if let Object::Array(more) = self.get(&properties, "Configs") {
            configurations.extend(more);
        }
        for configuration in configurations {
            let id = configuration.as_reference();
            let configuration = self.dictionary(&configuration);
            if self
                .text(&configuration, "Name")
                .is_none_or(|n| n.is_empty())
            {
                self.fail("optional-content", "A layer configuration has no /Name", id);
            }
            if configuration.contains_key("AS") {
                self.fail(
                    "optional-content",
                    "A layer configuration sets layers automatically (/AS)",
                    id,
                );
            }
        }
        let form = self.dictionary(catalog.get("AcroForm").unwrap_or(&Object::Null));
        let parts: Vec<Object> = match self.get(&form, "XFA") {
            Object::Array(items) => items.into_iter().skip(1).step_by(2).collect(),
            Object::Null => Vec::new(),
            _ => form.get("XFA").cloned().into_iter().collect(),
        };
        for part in parts {
            let Some(id) = part.as_reference() else {
                continue;
            };
            let Ok(decoded) = self.resolver.stream_data(id) else {
                continue;
            };
            let text: String = String::from_utf8_lossy(&decoded.data)
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if text.contains("<dynamicRender>required</dynamicRender>") {
                self.fail("xfa", "The form is a dynamic XFA form", Some(id));
                break;
            }
        }
    }

    // Every object: the attached files' specifications.
    fn objects(&mut self) {
        let entries: Vec<(u32, XrefEntry)> = self.resolver.table().iter().collect();
        for (number, entry) in entries {
            deadline::check();
            let generation = match entry {
                XrefEntry::InUse { generation, .. } => generation,
                XrefEntry::Compressed { .. } => 0,
                XrefEntry::Free { .. } => continue,
            };
            let id = ObjectId::new(number, generation);
            let Ok(object) = self.resolver.resolve(id) else {
                continue;
            };
            // The object's dictionary, and those written inside it.
            let mut found = Vec::new();
            nested_dictionaries(object.as_ref(), &mut found, 0);
            for dictionary in found {
                self.dictionary_rules(id, &dictionary);
            }
        }
    }

    // Media clips and attached files, wherever they are written.
    fn dictionary_rules(&mut self, id: ObjectId, dictionary: &Dictionary) {
        let media_clip = dictionary
            .get("S")
            .and_then(Object::as_name)
            .is_some_and(|n| n.as_bytes() == b"MCD");
        if media_clip {
            if !dictionary.contains_key("CT") {
                self.fail("media", "A media clip doesn't say its type (/CT)", Some(id));
            }
            let alt = self.get(dictionary, "Alt");
            let described = alt.as_array().is_some_and(|items| {
                items.len() >= 2
                    && items.len() % 2 == 0
                    && items
                        .iter()
                        .skip(1)
                        .step_by(2)
                        .any(|text| text.as_string().is_some_and(|t| !t.as_bytes().is_empty()))
            });
            if !described {
                self.fail(
                    "media",
                    "A media clip has no alternate description (/Alt)",
                    Some(id),
                );
            }
        }
        if !dictionary.contains_key("EF") {
            return;
        }
        let named = |key: &str, checker: &mut Self| {
            checker.text(dictionary, key).is_some_and(|n| !n.is_empty())
        };
        if !named("F", self) || !named("UF", self) {
            self.fail(
                "embedded-file",
                "An attached file's specification doesn't have both /F and /UF",
                Some(id),
            );
        }
    }
}

// What the walk of the tags keeps: the kinds of headings, the last level,
// the notes' identifiers and the elements seen.
#[derive(Default)]
struct Walk {
    uses_h: bool,
    uses_hn: bool,
    last_heading: Option<u8>,
    notes: HashSet<String>,
}

struct Cell {
    header: bool,
    scope: Option<Vec<u8>>,
    headers: bool,
    row: usize,
    column: usize,
    columns: usize,
    rows: usize,
    id: Option<ObjectId>,
    // Whether it holds nothing.
    empty: bool,
}

fn elements(element: &TagElement) -> impl Iterator<Item = &TagElement> {
    element.children.iter().filter_map(|child| match child {
        TagNode::Element(child) => Some(child),
        _ => None,
    })
}

fn heading_level(kind: &str) -> Option<u8> {
    match kind.as_bytes() {
        [b'H', level @ b'1'..=b'6'] => Some(level - b'0'),
        _ => None,
    }
}

// The dictionaries of `object`, its own and those written in it (not those
// it refers to).
fn nested_dictionaries(object: &Object, found: &mut Vec<Dictionary>, depth: usize) {
    if depth > 16 {
        return;
    }
    let dictionary = match object {
        Object::Dictionary(dictionary) => dictionary,
        Object::Stream(stream) => stream.dictionary(),
        Object::Array(items) => {
            for item in items.iter() {
                nested_dictionaries(item, found, depth + 1);
            }
            return;
        }
        _ => return,
    };
    found.push(dictionary.clone());
    for (_, value) in dictionary.iter() {
        if matches!(value, Object::Dictionary(_) | Object::Array(_)) {
            nested_dictionaries(value, found, depth + 1);
        }
    }
}

fn rectangle(value: &Object) -> Option<[f64; 4]> {
    let numbers: Vec<f64> = value
        .as_array()?
        .iter()
        .filter_map(Object::as_number)
        .collect();
    let [a, b, c, d] = numbers.as_slice() else {
        return None;
    };
    Some([a.min(*c), b.min(*d), a.max(*c), b.max(*d)])
}

fn overlap(a: usize, a_length: usize, b: usize, b_length: usize) -> bool {
    a < b + b_length && b < a + a_length
}
