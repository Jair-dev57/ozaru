//! The structure tree of a tagged PDF (ISO 32000-2, section 14.7): the
//! elements a document is made of (headings, paragraphs, tables, figures...),
//! in reading order, and the pieces of page content each one owns.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::Document;
use super::text::decode_text_string;
use crate::base::deadline;
use crate::syntax::{Dictionary, Object, ObjectId};
use crate::xref::Resolver;

// The most elements read, the deepest they nest, and the most steps of the
// role map followed for one type.
const MAX_ELEMENTS: usize = 200_000;
const MAX_DEPTH: usize = 100;
const MAX_ROLE_STEPS: usize = 16;

/// The standard structure types of PDF 1.7 and PDF 2.0 (ISO 32000-1 section
/// 14.8.4, ISO 32000-2 section 14.8.4). A type the role map leads to one of
/// these is that one.
pub(crate) const STANDARD: &[&str] = &[
    "Document",
    "DocumentFragment",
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
    "Aside",
    "Title",
    "FENote",
    "Sub",
    "P",
    "Note",
    "Code",
    "Lbl",
    "Em",
    "Strong",
    "H",
    "H1",
    "H2",
    "H3",
    "H4",
    "H5",
    "H6",
    "L",
    "LI",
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
    "Reference",
    "BibEntry",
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
    "Artifact",
];

/// The structure tree of a document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tags {
    /// Whether the catalog says the document is tagged (`/MarkInfo
    /// /Marked`).
    pub marked: bool,
    /// The language of the document (`/Lang` of the catalog), such as `es-CO`.
    pub language: Option<String>,
    /// The elements at the top of the tree, usually one `Document`.
    pub roots: Vec<TagElement>,
    /// Whether the tree had more than could be read: elements past the limits,
    /// cycles, or kids that aren't elements or content.
    pub truncated: bool,
}

/// An element of the structure tree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TagElement {
    pub id: Option<ObjectId>,
    /// The standard type, after the role map: `H1`, `P`, `Table`... The type
    /// as written if it leads to no standard one.
    pub kind: String,
    /// The type as the document writes it, which may be its own, such as
    /// `Heading1`.
    pub tag: String,
    pub title: Option<String>,
    pub language: Option<String>,
    /// The alternate description, for a figure or a formula.
    pub alt: Option<String>,
    /// The text it stands for, when the content's own text isn't it.
    pub actual_text: Option<String>,
    /// The expansion of an abbreviation.
    pub expansion: Option<String>,
    /// The page it is on, counted from 0, if it says so.
    pub page: Option<usize>,
    pub children: Vec<TagNode>,
}

/// What an element is made of, in reading order.
#[derive(Debug, Clone, PartialEq)]
pub enum TagNode {
    Element(TagElement),
    /// A marked-content sequence of a page's content, by its `/MCID`; in the
    /// content of the form `stream` if it isn't the page's own.
    Content {
        page: Option<usize>,
        mcid: i64,
        stream: Option<ObjectId>,
    },
    /// An annotation or another object, such as a link.
    Object {
        page: Option<usize>,
        id: ObjectId,
    },
}

impl TagElement {
    /// The marked content it owns, with that of its descendants, in reading
    /// order: `(page, mcid)` of the pages' own content.
    pub fn content(&self) -> Vec<(usize, i64)> {
        let mut found = Vec::new();
        let mut stack: Vec<&TagNode> = self.children.iter().rev().collect();
        while let Some(node) = stack.pop() {
            match node {
                TagNode::Element(element) => stack.extend(element.children.iter().rev()),
                TagNode::Content {
                    page: Some(page),
                    mcid,
                    stream: None,
                } => found.push((*page, *mcid)),
                _ => {}
            }
        }
        found
    }
}

/// The structure tree of `document`, or `None` if it has none.
pub fn read_tags(document: &mut Document<'_>) -> Option<Tags> {
    let pages: HashMap<ObjectId, usize> = document
        .pages()
        .iter()
        .enumerate()
        .filter_map(|(index, page)| Some((page.id()?, index)))
        .collect();
    let catalog = document.catalog().dictionary().clone();
    let resolver = document.resolver();
    let root = follow(resolver, catalog.get("StructTreeRoot")?);
    let root = root.as_dictionary()?.clone();
    let marked = follow_optional(resolver, catalog.get("MarkInfo"))
        .as_dictionary()
        .and_then(|info| info.get("Marked").map(|m| follow(resolver, m)))
        .and_then(|m| m.as_bool())
        .unwrap_or(false);
    let language = text_of(resolver, &catalog, "Lang");
    let roles = follow_optional(resolver, root.get("RoleMap"))
        .as_dictionary()
        .cloned()
        .unwrap_or_default();
    let mut reader = Reader {
        resolver,
        pages,
        roles,
        seen: HashSet::new(),
        count: 0,
        truncated: false,
    };
    let roots = reader.kids(root.get("K"), None, 0);
    let roots = roots
        .into_iter()
        .filter_map(|node| match node {
            TagNode::Element(element) => Some(element),
            _ => None,
        })
        .collect();
    Some(Tags {
        marked,
        language,
        roots,
        truncated: reader.truncated,
    })
}

struct Reader<'r, 'a> {
    resolver: &'r mut Resolver<'a>,
    pages: HashMap<ObjectId, usize>,
    roles: Dictionary,
    seen: HashSet<ObjectId>,
    count: usize,
    truncated: bool,
}

impl Reader<'_, '_> {
    // The kids `/K` of an element on `page`: one kid or an array of them.
    fn kids(&mut self, value: Option<&Object>, page: Option<usize>, depth: usize) -> Vec<TagNode> {
        let Some(value) = value else {
            return Vec::new();
        };
        // An array, given or referred to, is a list of kids; anything else one.
        let items: Vec<Object> = match value {
            Object::Array(items) => items.clone(),
            Object::Reference(id) => match self.resolver.resolve(*id) {
                Ok(object) if object.as_array().is_some() => {
                    object.as_array().unwrap_or_default().to_vec()
                }
                _ => vec![value.clone()],
            },
            other => vec![other.clone()],
        };
        let mut nodes = Vec::new();
        for item in items {
            deadline::check();
            if let Some(node) = self.kid(&item, page, depth) {
                nodes.push(node);
            }
        }
        nodes
    }

    fn kid(&mut self, item: &Object, page: Option<usize>, depth: usize) -> Option<TagNode> {
        if let Some(mcid) = item.as_integer() {
            return Some(TagNode::Content {
                page,
                mcid,
                stream: None,
            });
        }
        let id = item.as_reference();
        let object = follow(self.resolver, item);
        let Some(dictionary) = object.as_dictionary() else {
            self.truncated = true;
            return None;
        };
        let kind = name(dictionary, "Type");
        let page_of = |reader: &mut Self, d: &Dictionary| {
            d.get("Pg")
                .and_then(Object::as_reference)
                .and_then(|pg| reader.pages.get(&pg).copied())
        };
        match kind.as_deref() {
            Some("MCR") => {
                let mcid = follow_optional(self.resolver, dictionary.get("MCID")).as_integer()?;
                Some(TagNode::Content {
                    page: page_of(self, dictionary).or(page),
                    mcid,
                    stream: dictionary.get("Stm").and_then(Object::as_reference),
                })
            }
            Some("OBJR") => Some(TagNode::Object {
                page: page_of(self, dictionary).or(page),
                id: dictionary.get("Obj").and_then(Object::as_reference)?,
            }),
            _ if dictionary.get("S").is_some() => {
                if depth >= MAX_DEPTH || self.count >= MAX_ELEMENTS {
                    self.truncated = true;
                    return None;
                }
                if let Some(id) = id
                    && !self.seen.insert(id)
                {
                    self.truncated = true;
                    return None;
                }
                self.count += 1;
                let dictionary = dictionary.clone();
                let page = page_of(self, &dictionary).or(page);
                let tag = name(&dictionary, "S").unwrap_or_default();
                let kind = self.standard(&tag);
                let children = self.kids(dictionary.get("K"), page, depth + 1);
                Some(TagNode::Element(TagElement {
                    id,
                    kind,
                    tag,
                    title: text_of(self.resolver, &dictionary, "T"),
                    language: text_of(self.resolver, &dictionary, "Lang"),
                    alt: text_of(self.resolver, &dictionary, "Alt"),
                    actual_text: text_of(self.resolver, &dictionary, "ActualText"),
                    expansion: text_of(self.resolver, &dictionary, "E"),
                    page,
                    children,
                }))
            }
            _ => {
                self.truncated = true;
                None
            }
        }
    }

    // The standard type `tag` stands for, through the role map; `tag` itself
    // if it is standard or leads to none.
    fn standard(&mut self, tag: &str) -> String {
        let mut current = tag.to_string();
        for _ in 0..MAX_ROLE_STEPS {
            if STANDARD.contains(&current.as_str()) {
                return current;
            }
            let next = self
                .roles
                .get(current.as_bytes())
                .and_then(Object::as_name)
                .map(|n| String::from_utf8_lossy(n.as_bytes()).into_owned());
            match next {
                Some(next) if next != current => current = next,
                _ => break,
            }
        }
        if STANDARD.contains(&current.as_str()) {
            current
        } else {
            tag.to_string()
        }
    }
}

fn name(dictionary: &Dictionary, key: &str) -> Option<String> {
    dictionary
        .get(key)
        .and_then(Object::as_name)
        .map(|n| String::from_utf8_lossy(n.as_bytes()).into_owned())
}

fn text_of(resolver: &mut Resolver<'_>, dictionary: &Dictionary, key: &str) -> Option<String> {
    let value = follow_optional(resolver, dictionary.get(key));
    let text = decode_text_string(value.as_string()?.as_bytes());
    (!text.is_empty()).then_some(text)
}

fn follow(resolver: &mut Resolver<'_>, value: &Object) -> Arc<Object> {
    match value {
        Object::Reference(id) => resolver
            .resolve(*id)
            .unwrap_or_else(|_| Arc::new(Object::Null)),
        other => Arc::new(other.clone()),
    }
}

fn follow_optional(resolver: &mut Resolver<'_>, value: Option<&Object>) -> Arc<Object> {
    value.map_or_else(|| Arc::new(Object::Null), |v| follow(resolver, v))
}
