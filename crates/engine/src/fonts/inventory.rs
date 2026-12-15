//! The fonts of a document: which there are, where they are used and, for
//! those that are embedded, the font file itself.

use super::resolved;
use crate::document::Document;
use crate::syntax::{Dictionary, Object, ObjectId};
use crate::xref::Resolver;
use std::collections::{HashMap, HashSet};

/// The kind of file an embedded font program is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontFileKind {
    /// `/FontFile`: Type 1.
    Type1,
    /// `/FontFile2`: TrueType.
    TrueType,
    /// `/FontFile3` with `/Type1C` or `/CIDFontType0C`: bare CFF.
    Cff,
    /// `/FontFile3` with `/OpenType`.
    OpenType,
}

impl FontFileKind {
    /// The extension a file of this kind is saved with.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Type1 => "pfa",
            Self::TrueType => "ttf",
            Self::Cff => "cff",
            Self::OpenType => "otf",
        }
    }
}

/// A font program embedded in the file, decoded.
#[derive(Debug, Clone, PartialEq)]
pub struct FontFile {
    pub kind: FontFileKind,
    pub data: Vec<u8>,
}

/// A font of a document.
#[derive(Debug, Clone, PartialEq)]
pub struct FontEntry {
    /// Its object, or `None` for a font written inside the resources.
    pub id: Option<ObjectId>,
    /// `/Subtype`: `Type1`, `TrueType`, `Type0`, `Type3`, `MMType1`.
    pub subtype: String,
    /// For a `Type0` font, the subtype of its descendant: `CIDFontType0` or
    /// `CIDFontType2`.
    pub descendant: Option<String>,
    /// `/BaseFont`, with the subset tag if it has one.
    pub base_font: Option<String>,
    /// The name of its encoding, such as `WinAnsiEncoding` or `Identity-H`,
    /// or `Custom` for one with `/Differences` and no base.
    pub encoding: Option<String>,
    /// Whether its font program is in the file.
    pub embedded: bool,
    /// Whether the name has a subset tag, `ABCDEF+`.
    pub subset: bool,
    /// The kind of its font program, if it is embedded.
    pub file_kind: Option<FontFileKind>,
    /// The stream of its font program, if it is embedded.
    pub file: Option<ObjectId>,
    /// The pages, from 0, whose resources have it (directly or through a form).
    pub pages: Vec<usize>,
}

const MAX_DEPTH: usize = 12;

fn name_of(object: &Object) -> Option<String> {
    object
        .as_name()
        .map(|n| String::from_utf8_lossy(n.as_bytes()).into_owned())
}

fn has_subset_tag(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() > 7 && b[6] == b'+' && b[..6].iter().all(u8::is_ascii_uppercase)
}

// The descriptor of `font` and the subtype of its descendant, for a
// composite font.
fn descriptor_of(
    resolver: &mut Resolver<'_>,
    font: &Dictionary,
) -> (Option<Dictionary>, Option<String>) {
    let (holder, descendant) = match font.get("DescendantFonts") {
        Some(entry) => {
            let list = resolved(resolver, entry);
            let first = list.as_array().and_then(|a| a.first()).cloned();
            match first {
                Some(first) => {
                    let d = resolved(resolver, &first);
                    match d.as_dictionary() {
                        Some(d) => (d.clone(), d.get("Subtype").and_then(name_of)),
                        None => return (None, None),
                    }
                }
                None => return (None, None),
            }
        }
        None => (font.clone(), None),
    };
    let descriptor = holder.get("FontDescriptor").map(|e| resolved(resolver, e));
    (
        descriptor.and_then(|d| d.as_dictionary().cloned()),
        descendant,
    )
}

// The kind of the font program of `descriptor` and where its stream is.
fn file_kind(
    resolver: &mut Resolver<'_>,
    descriptor: &Dictionary,
) -> Option<(FontFileKind, ObjectId)> {
    for (key, kind) in [
        ("FontFile", FontFileKind::Type1),
        ("FontFile2", FontFileKind::TrueType),
    ] {
        if let Some(entry) = descriptor.get(key) {
            return Some((kind, entry.as_reference()?));
        }
    }
    let entry = descriptor.get("FontFile3")?;
    let id = entry.as_reference()?;
    let stream = resolved(resolver, entry);
    let subtype = stream
        .as_stream()?
        .dictionary()
        .get("Subtype")
        .and_then(name_of);
    Some((
        match subtype.as_deref() {
            Some("OpenType") => FontFileKind::OpenType,
            _ => FontFileKind::Cff,
        },
        id,
    ))
}

fn encoding_of(resolver: &mut Resolver<'_>, font: &Dictionary) -> Option<String> {
    let entry = resolved(resolver, font.get("Encoding")?);
    match &*entry {
        Object::Name(n) => Some(String::from_utf8_lossy(n.as_bytes()).into_owned()),
        Object::Dictionary(d) => Some(
            d.get("BaseEncoding")
                .and_then(name_of)
                .unwrap_or_else(|| "Custom".to_string()),
        ),
        // A stream: the CMap of a composite font, named by its own entry.
        Object::Stream(s) => Some(
            s.dictionary()
                .get("CMapName")
                .and_then(name_of)
                .unwrap_or_else(|| "Custom".to_string()),
        ),
        _ => None,
    }
}

struct Walk<'a, 'f> {
    resolver: &'a mut Resolver<'f>,
    fonts: Vec<FontEntry>,
    // Fonts by object, to find a font that is already listed.
    by_id: HashMap<ObjectId, usize>,
    // Forms and patterns being or already followed on the page.
    seen: HashSet<ObjectId>,
}

impl Walk<'_, '_> {
    fn add(&mut self, id: Option<ObjectId>, dictionary: &Dictionary, page: usize) {
        if let Some(i) = id.and_then(|id| self.by_id.get(&id).copied()) {
            if self.fonts[i].pages.last() != Some(&page) {
                self.fonts[i].pages.push(page);
            }
            return;
        }
        let (descriptor, descendant) = descriptor_of(self.resolver, dictionary);
        let kind = descriptor
            .as_ref()
            .and_then(|d| file_kind(self.resolver, d));
        let base_font = dictionary.get("BaseFont").and_then(name_of);
        let entry = FontEntry {
            id,
            subtype: dictionary
                .get("Subtype")
                .and_then(name_of)
                .unwrap_or_default(),
            descendant,
            subset: base_font.as_deref().is_some_and(has_subset_tag),
            base_font,
            encoding: encoding_of(self.resolver, dictionary),
            embedded: kind.is_some(),
            file_kind: kind.map(|(k, _)| k),
            file: kind.map(|(_, id)| id),
            pages: vec![page],
        };
        if let Some(id) = id {
            self.by_id.insert(id, self.fonts.len());
        }
        self.fonts.push(entry);
    }

    fn resources(&mut self, resources: &Dictionary, page: usize, depth: usize) {
        if let Some(entry) = resources.get("Font") {
            let fonts = resolved(self.resolver, entry);
            if let Some(fonts) = fonts.as_dictionary() {
                for (_, font) in fonts.iter() {
                    let id = font.as_reference();
                    let object = resolved(self.resolver, font);
                    if let Some(dictionary) = object.as_dictionary() {
                        self.add(id, dictionary, page);
                    }
                }
            }
        }
        if depth >= MAX_DEPTH {
            return;
        }
        for category in ["XObject", "Pattern"] {
            let Some(entry) = resources.get(category) else {
                continue;
            };
            let group = resolved(self.resolver, entry);
            let Some(group) = group.as_dictionary() else {
                continue;
            };
            for (_, item) in group.iter() {
                if let Some(id) = item.as_reference()
                    && !self.seen.insert(id)
                {
                    continue;
                }
                let object = resolved(self.resolver, item);
                let Some(stream) = object.as_stream() else {
                    continue;
                };
                if let Some(own) = stream.dictionary().get("Resources") {
                    let own = resolved(self.resolver, own);
                    if let Some(own) = own.as_dictionary() {
                        self.resources(&own.clone(), page, depth + 1);
                    }
                }
            }
        }
    }
}

/// The fonts in the resources of the pages of `document`, and of the forms and
/// patterns they paint, in the order they are found. A font used on several
/// pages is one entry with all its pages.
pub fn document_fonts(document: &mut Document<'_>) -> Vec<FontEntry> {
    let pages = document.pages().to_vec();
    let mut walk = Walk {
        resolver: document.resolver(),
        fonts: Vec::new(),
        by_id: HashMap::new(),
        seen: HashSet::new(),
    };
    for (index, page) in pages.iter().enumerate() {
        if page.is_damaged() {
            continue;
        }
        // Forms shared by pages are walked again for each page.
        walk.seen.clear();
        let resources = page.resources().dictionary().clone();
        walk.resources(&resources, index, 0);
    }
    walk.fonts
}

impl FontEntry {
    /// The embedded font program, decoded. `None` if the font has none, or it
    /// can't be read.
    pub fn read_file(&self, document: &mut Document<'_>) -> Option<FontFile> {
        let id = self.file?;
        let data = document.resolver().stream_data(id).ok()?.data;
        Some(FontFile {
            kind: self.file_kind?,
            data,
        })
    }
}
