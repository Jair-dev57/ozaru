//! Checking the integrity of a PDF: everything in it is read as a reader
//! would, and every problem found is reported, with how serious it is and
//! where it is.
//!
//! An error is something a reader loses or may fail on: a cross-reference
//! table rebuilt, data that can't be decoded, a page, image or font that
//! can't be read. A warning is something outside the standard that readers
//! work around without loss.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::base::{DiagnosticKind, Diagnostics, ErrorKind};
use crate::content::{ImageSource, Interpreter};
use crate::document::Document;
use crate::filters::{ImageFilter, decode_jpeg};
use crate::fonts::outline::type1_parts::strip_pfb;
use crate::fonts::outline::{Cff, TrueType, Type1};
use crate::fonts::{Font, ProgramKind, read_render_program};
use crate::images::{ColorSpace, read_image_alone};
use crate::syntax::{Dictionary, Object, ObjectId};
use crate::writer::parallel_map;
use crate::xref::{Resolver, XrefEntry};

/// How serious a problem is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Outside the standard, but readers work around it without loss.
    Warning,
    /// Something a reader loses, or may fail on.
    Error,
}

/// A problem found in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    /// What kind of problem: the name of a [`DiagnosticKind`], or one of
    /// `UnreadableObject`, `MissingObject`, `DamagedStream`, `DamagedImage`,
    /// `UnsupportedImage`, `UnreadableFont`, `DamagedFontProgram`,
    /// `LinearizationOutdated`, `BrokenLinearization` and `TooManyProblems`.
    pub code: String,
    pub message: String,
    /// The page it is on, from 0, if it belongs to one.
    pub page: Option<usize>,
    /// The object it is in, if known.
    pub object: Option<u32>,
    /// Where it is, in bytes from the start of the file, if known.
    pub offset: Option<usize>,
}

/// What [`validate`] found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ValidationReport {
    /// The version the file declares: its header's, or the catalog's
    /// `/Version` if later.
    pub version: String,
    pub pages: usize,
    /// Objects in the cross-reference data.
    pub objects: usize,
    pub encrypted: bool,
    /// The file is linearized, and its linearization dictionary matches it.
    pub linearized: bool,
    /// Errors first, then warnings, each in the order found.
    pub issues: Vec<Issue>,
}

impl ValidationReport {
    /// No errors: warnings may remain.
    pub fn is_valid(&self) -> bool {
        self.issues
            .iter()
            .all(|issue| issue.severity != Severity::Error)
    }
}

/// How serious a diagnostic is.
pub fn severity(kind: DiagnosticKind) -> Severity {
    use DiagnosticKind::*;
    match kind {
        XrefRebuilt
        | BrokenXrefSection
        | XrefLoop
        | XrefStreamTooShort
        | XrefSubsectionTooShort
        | ObjectStreamHeaderTooShort
        | DamagedFlateData
        | TruncatedFilterData
        | DamagedEncryptedData
        | DamagedJbig2Data
        | DamagedJpegData
        | CatalogFound
        | PageTreeFound
        | PageTreeRebuilt
        | PageTreeCycle
        | InvalidPageTreeNode
        | DamagedPage
        | DamagedCMap
        | DamagedContent
        | UnterminatedInlineImage
        | MissingFont
        | MissingResource
        | InvalidContents
        | InvalidDescendantFont
        | InvalidForm
        | XObjectCycle => Severity::Error,
        _ => Severity::Warning,
    }
}

/// Reads all of `document` and reports what is wrong with it: the
/// cross-reference data and every object, the data of every stream,
/// references to objects that aren't there, the content of every page,
/// every image and every font with its embedded program, and the
/// linearization dictionary if there is one.
pub fn validate(document: &mut Document<'_>) -> ValidationReport {
    let limits = document.limits();
    let file = document.resolver().file();
    let mut found = Found::new(document);

    // Every object, and the data of every stream.
    let numbers: Vec<(u32, u16)> = found.entries.iter().map(|(&n, &g)| (n, g)).collect();
    let mut missing: HashSet<u32> = HashSet::new();
    let mut fonts: Vec<(u32, Dictionary)> = Vec::new();
    let mut jpegs: Vec<(u32, Vec<u8>)> = Vec::new();
    for (number, generation) in numbers {
        let id = ObjectId::new(number, generation);
        let object = match document.resolver().resolve(id) {
            Ok(object) => object,
            Err(error) => {
                found.object_issue(
                    "UnreadableObject",
                    format!("object {number} can't be read: {error}"),
                    number,
                );
                continue;
            }
        };
        let mut references = Vec::new();
        collect_references(&object, &mut references);
        for target in references {
            if target != 0 && !found.entries.contains_key(&target) && missing.insert(target) {
                found.object_issue(
                    "MissingObject",
                    format!(
                        "object {number} refers to object {target}, which isn't in the file: \
                         it is read as null"
                    ),
                    number,
                );
            }
        }
        match object.as_ref() {
            Object::Stream(stream) if is_name(stream.dictionary(), "Subtype", "Image") => {
                jpegs.extend(check_image(document, &mut found, id, &object, limits));
            }
            Object::Stream(stream) => match document.resolver().stream_data(id) {
                Ok(decoded) => found.diagnostics(&decoded.diagnostics, None),
                Err(error)
                    if error.kind() == ErrorKind::UnsupportedFilter
                        && has_image_filter(stream.dictionary()) => {}
                Err(error) => found.object_issue(
                    "DamagedStream",
                    format!("the data of stream {number} can't be decoded: {error}"),
                    number,
                ),
            },
            Object::Dictionary(dictionary)
                if is_name(dictionary, "Type", "Font")
                    && !is_name(dictionary, "Subtype", "CIDFontType0")
                    && !is_name(dictionary, "Subtype", "CIDFontType2") =>
            {
                fonts.push((number, dictionary.clone()));
            }
            _ => {}
        }
    }

    // JPEG images are decoded on several cores, four at a time so that large
    // ones don't take too much memory together.
    let decoded: Vec<_> = jpegs
        .chunks(4)
        .flat_map(|chunk| {
            parallel_map(chunk, |(_, data)| {
                decode_jpeg(data, None, 0, limits).map(|jpeg| jpeg.diagnostics)
            })
        })
        .collect();
    for ((number, _), result) in jpegs.iter().zip(decoded) {
        match result {
            Ok(diagnostics) => found.diagnostics(&diagnostics, None),
            Err(error) => found.object_issue(
                "DamagedImage",
                format!("the JPEG data of image {number} can't be decoded: {error}"),
                *number,
            ),
        }
    }
    drop(jpegs);

    for (number, dictionary) in fonts {
        check_font(document, &mut found, number, &dictionary);
    }

    // The content of every page.
    let pages = document.pages().to_vec();
    for (index, page) in pages.iter().enumerate() {
        if page.is_damaged() {
            found.push(Issue {
                severity: Severity::Error,
                code: "DamagedPage".to_string(),
                message: format!("page {} can't be read", index + 1),
                page: Some(index),
                object: page.id().map(|id| id.number),
                offset: None,
            });
            continue;
        }
        let content = Interpreter::new(limits).run_page(document.resolver(), page);
        found.diagnostics(&content.diagnostics, Some(index));
    }

    // What reading the file and its objects reported.
    let diagnostics = document.diagnostics();
    found.diagnostics(&diagnostics, None);
    if found.dropped > 0 {
        found.push(Issue {
            severity: Severity::Warning,
            code: "TooManyProblems".to_string(),
            message: format!("{} more problems weren't listed", found.dropped),
            page: None,
            object: None,
            offset: None,
        });
    }

    let linearized = check_linearization(document, &mut found, file);
    let mut issues = found.issues;
    // A damaged page is reported once, with its number.
    let pages_found: HashSet<Option<u32>> = issues
        .iter()
        .filter(|issue| issue.code == "DamagedPage" && issue.page.is_some())
        .map(|issue| issue.object)
        .collect();
    issues.retain(|issue| {
        issue.code != "DamagedPage" || issue.page.is_some() || !pages_found.contains(&issue.object)
    });
    issues.sort_by_key(|issue| std::cmp::Reverse(issue.severity));
    ValidationReport {
        version: version(document, file),
        pages: document.page_count(),
        objects: found.entries.len(),
        encrypted: document.is_encrypted(),
        linearized,
        issues,
    }
}

// The problems found so far, and what tells where they are.
struct Found {
    issues: Vec<Issue>,
    seen: HashSet<(DiagnosticKind, usize)>,
    dropped: usize,
    // The objects in use and their generations.
    entries: HashMap<u32, u16>,
    // Where objects start in the file, in order.
    starts: Vec<(usize, u32)>,
}

impl Found {
    fn new(document: &mut Document<'_>) -> Self {
        let mut entries = HashMap::new();
        let mut starts = Vec::new();
        for (number, entry) in document.resolver().table().iter() {
            match entry {
                XrefEntry::InUse { offset, generation } => {
                    entries.insert(number, generation);
                    starts.push((offset, number));
                }
                XrefEntry::Compressed { .. } => {
                    entries.insert(number, 0);
                }
                XrefEntry::Free { .. } => {}
            }
        }
        starts.sort_unstable();
        Self {
            issues: Vec::new(),
            seen: HashSet::new(),
            dropped: 0,
            entries,
            starts,
        }
    }

    fn push(&mut self, issue: Issue) {
        self.issues.push(issue);
    }

    fn object_issue(&mut self, code: &str, message: String, number: u32) {
        let severity = match code {
            "MissingObject" => Severity::Warning,
            _ => Severity::Error,
        };
        self.push(Issue {
            severity,
            code: code.to_string(),
            message,
            page: None,
            object: Some(number),
            offset: None,
        });
    }

    // The object a position in the file is in: the last one starting before
    // it, unless it is the last object, whose end isn't known.
    fn object_at(&self, offset: usize) -> Option<u32> {
        let index = self.starts.partition_point(|(start, _)| *start <= offset);
        (index > 0 && index < self.starts.len()).then(|| self.starts[index - 1].1)
    }

    fn diagnostics(&mut self, diagnostics: &Diagnostics, page: Option<usize>) {
        self.dropped += diagnostics.dropped();
        for diagnostic in diagnostics.iter() {
            let (kind, offset) = (diagnostic.kind(), diagnostic.offset());
            if !self.seen.insert((kind, offset)) {
                continue;
            }
            self.issues.push(Issue {
                severity: severity(kind),
                code: format!("{kind:?}"),
                message: kind.to_string(),
                page,
                object: self.object_at(offset),
                offset: Some(offset),
            });
        }
    }
}

fn is_name(dictionary: &Dictionary, key: &str, value: &str) -> bool {
    dictionary
        .get(key)
        .and_then(Object::as_name)
        .is_some_and(|name| name.as_bytes() == value.as_bytes())
}

fn has_image_filter(dictionary: &Dictionary) -> bool {
    let image = |name: &Object| {
        name.as_name().is_some_and(|name| {
            matches!(
                name.as_bytes(),
                b"DCTDecode" | b"DCT" | b"JPXDecode" | b"JBIG2Decode" | b"CCITTFaxDecode" | b"CCF"
            )
        })
    };
    match dictionary.get("Filter") {
        Some(Object::Array(filters)) => filters.iter().any(image),
        Some(filter) => image(filter),
        None => false,
    }
}

fn collect_references(object: &Object, found: &mut Vec<u32>) {
    match object {
        Object::Reference(id) => found.push(id.number),
        Object::Array(items) => items
            .iter()
            .for_each(|item| collect_references(item, found)),
        Object::Dictionary(dictionary) => dictionary
            .iter()
            .for_each(|(_, value)| collect_references(value, found)),
        Object::Stream(stream) => stream
            .dictionary()
            .iter()
            .for_each(|(_, value)| collect_references(value, found)),
        _ => {}
    }
}

// An image is read and turned into pixels, as a reader draws it; the data
// of a JPEG image is given back, to decode with the others.
fn check_image(
    document: &mut Document<'_>,
    found: &mut Found,
    id: ObjectId,
    object: &Arc<Object>,
    limits: crate::base::Limits,
) -> Option<(u32, Vec<u8>)> {
    let number = id.number;
    let source = ImageSource::XObject {
        id,
        object: object.clone(),
    };
    let image = match read_image_alone(document.resolver(), &source, limits) {
        Ok(image) => image,
        Err(error) if error.kind() == ErrorKind::UnsupportedFilter => {
            found.push(Issue {
                severity: Severity::Warning,
                code: "UnsupportedImage".to_string(),
                message: format!("image {number} uses a filter ozaru can't decode: {error}"),
                page: None,
                object: Some(number),
                offset: None,
            });
            return None;
        }
        Err(error) => {
            found.object_issue(
                "DamagedImage",
                format!("image {number} can't be read: {error}"),
                number,
            );
            return None;
        }
    };
    found.diagnostics(&image.diagnostics, None);
    if image
        .encoding
        .as_ref()
        .is_some_and(|encoding| encoding.filter == ImageFilter::Dct)
    {
        return Some((number, image.data));
    } else if !image.description.image_mask
        && image
            .colors
            .as_ref()
            .is_none_or(|colors| matches!(colors, ColorSpace::Unsupported))
    {
        found.push(Issue {
            severity: Severity::Warning,
            code: "UnsupportedImage".to_string(),
            message: format!("image {number} has a color space ozaru doesn't read"),
            page: None,
            object: Some(number),
            offset: None,
        });
    }
    None
}

// A font is read, and its embedded program if it has one.
fn check_font(
    document: &mut Document<'_>,
    found: &mut Found,
    number: u32,
    dictionary: &Dictionary,
) {
    let limits = document.limits();
    let name = dictionary
        .get("BaseFont")
        .and_then(Object::as_name)
        .map(|name| String::from_utf8_lossy(name.as_bytes()).into_owned())
        .unwrap_or_default();
    let mut diagnostics = Diagnostics::new(limits.max_diagnostics);
    let resolver = document.resolver();
    let font = Font::read(resolver, dictionary, limits, 0, &mut diagnostics);
    found.diagnostics(&diagnostics, None);
    if font.is_none() {
        found.object_issue(
            "UnreadableFont",
            format!("font {number} ({name}) can't be read"),
            number,
        );
        return;
    }
    if !has_program(resolver, dictionary) {
        return;
    }
    let readable = read_render_program(resolver, dictionary).is_some_and(|program| {
        let data = &program.data;
        match program.kind {
            ProgramKind::TrueType => TrueType::parse(data).is_some(),
            ProgramKind::Type1 => Type1::parse(&strip_pfb(data)).is_some(),
            ProgramKind::Other => Cff::parse(data).is_some() || TrueType::parse(data).is_some(),
        }
    });
    if !readable {
        found.object_issue(
            "DamagedFontProgram",
            format!(
                "the program embedded in font {number} ({name}) can't be read: readers draw \
                 its text with another font"
            ),
            number,
        );
    }
}

fn resolved(resolver: &mut Resolver<'_>, object: &Object) -> Option<Arc<Object>> {
    match object {
        Object::Reference(id) => resolver.resolve(*id).ok(),
        other => Some(Arc::new(other.clone())),
    }
}

// The font, or its descendant, has a descriptor with an embedded program.
fn has_program(resolver: &mut Resolver<'_>, font: &Dictionary) -> bool {
    let mut holder = font.clone();
    if is_name(font, "Subtype", "Type0") {
        let first = font
            .get("DescendantFonts")
            .and_then(|entry| resolved(resolver, entry))
            .and_then(|array| array.as_array()?.first().cloned())
            .and_then(|first| resolved(resolver, &first));
        match first.as_deref() {
            Some(Object::Dictionary(dictionary)) => holder = dictionary.clone(),
            _ => return false,
        }
    }
    let descriptor = holder
        .get("FontDescriptor")
        .and_then(|entry| resolved(resolver, entry));
    match descriptor.as_deref() {
        Some(Object::Dictionary(descriptor)) => ["FontFile", "FontFile2", "FontFile3"]
            .iter()
            .any(|key| descriptor.get(key).is_some()),
        _ => false,
    }
}

// The linearization dictionary, if the file has one, checked against the
// file: whether it is linearized as it says.
fn check_linearization(document: &mut Document<'_>, found: &mut Found, file: &[u8]) -> bool {
    let Some(&(first_offset, first)) = found.starts.first() else {
        return false;
    };
    if first_offset > 1024 {
        return false;
    }
    let Ok(object) = document.resolver().resolve(ObjectId::new(first, 0)) else {
        return false;
    };
    let Object::Dictionary(dictionary) = object.as_ref() else {
        return false;
    };
    if dictionary.get("Linearized").is_none() {
        return false;
    }
    let integer = |key: &str| {
        dictionary
            .get(key)
            .and_then(Object::as_integer)
            .and_then(|value| usize::try_from(value).ok())
    };
    let issue = |found: &mut Found, code: &str, message: String| {
        found.push(Issue {
            severity: Severity::Warning,
            code: code.to_string(),
            message,
            page: None,
            object: Some(first),
            offset: Some(first_offset),
        });
    };
    if integer("L") != Some(file.len()) {
        issue(
            found,
            "LinearizationOutdated",
            format!(
                "the file says it is linearized for {} bytes, but has {}: it was changed after, \
                 and readers load it whole",
                integer("L").unwrap_or(0),
                file.len()
            ),
        );
        return false;
    }
    let mut problems = Vec::new();
    if integer("N") != Some(document.page_count()) {
        problems.push("/N isn't the number of pages");
    }
    let first_page = document
        .page(0)
        .and_then(|page| page.id())
        .map(|id| id.number as usize);
    if integer("O").is_none() || integer("O") != first_page {
        problems.push("/O isn't the first page");
    }
    if integer("E").is_none_or(|end| end > file.len())
        || integer("T").is_none_or(|t| t > file.len())
    {
        problems.push("/E or /T is past the end of the file");
    }
    let hint = dictionary
        .get("H")
        .and_then(Object::as_array)
        .and_then(|hint| {
            let offset = usize::try_from(hint.first()?.as_integer()?).ok()?;
            let length = usize::try_from(hint.get(1)?.as_integer()?).ok()?;
            Some((offset, length))
        });
    let hint_object = hint.and_then(|(offset, length)| {
        let index = found
            .starts
            .iter()
            .position(|(start, _)| *start == offset)?;
        (offset + length <= file.len()).then_some(found.starts[index].1)
    });
    let hint_is_stream = hint_object.is_some_and(|number| {
        let generation = found.entries.get(&number).copied().unwrap_or(0);
        document
            .resolver()
            .resolve(ObjectId::new(number, generation))
            .is_ok_and(|object| object.as_stream().is_some())
    });
    if !hint_is_stream {
        problems.push("/H doesn't give the hint stream");
    }
    if problems.is_empty() {
        return true;
    }
    issue(
        found,
        "BrokenLinearization",
        format!(
            "the linearization dictionary doesn't match the file ({}): readers load it whole",
            problems.join("; ")
        ),
    );
    false
}

// The version the header declares, or the catalog's `/Version` if later.
fn version(document: &mut Document<'_>, file: &[u8]) -> String {
    let head = &file[..file.len().min(1024)];
    let header = head
        .windows(5)
        .position(|window| window == b"%PDF-")
        .map(|at| {
            head[at + 5..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit() || **byte == b'.')
                .map(|&byte| byte as char)
                .collect::<String>()
        })
        .unwrap_or_default();
    let catalog = document
        .catalog()
        .dictionary()
        .get("Version")
        .and_then(Object::as_name)
        .map(|name| String::from_utf8_lossy(name.as_bytes()).into_owned());
    match catalog {
        Some(catalog) if parse_version(&catalog) > parse_version(&header) => catalog,
        _ => header,
    }
}

fn parse_version(text: &str) -> (u32, u32) {
    let mut parts = text.split('.').map(|part| part.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}
