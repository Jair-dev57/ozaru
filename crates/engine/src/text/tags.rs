//! The text of a tagged document's elements: what the marked content each one
//! owns reads, in the order of the structure tree.

use std::collections::{BTreeSet, HashMap};

use super::extract::page_text;
use crate::base::deadline;
use crate::content::{Interpreter, PageContent};
use crate::document::{Document, TagElement, TagNode, Tags};

/// The text of every piece of marked content that `tags` refers to, by page
/// (counted from 0) and `/MCID`. Hidden layers are left out, as elsewhere.
pub fn tag_texts(document: &mut Document<'_>, tags: &Tags) -> HashMap<(usize, i64), String> {
    let pages: BTreeSet<usize> = tags
        .roots
        .iter()
        .flat_map(TagElement::content)
        .map(|(page, _)| page)
        .collect();
    let mut interpreter = Interpreter::new(document.limits()).following_layers();
    let mut texts = HashMap::new();
    for index in pages {
        deadline::check();
        let Some(page) = document.page(index).cloned() else {
            continue;
        };
        if page.is_damaged() {
            continue;
        }
        let content = interpreter.run_page(document.resolver(), &page);
        // The glyphs of each MCID: of the innermost sequence that has one.
        let mut groups: HashMap<i64, Vec<usize>> = HashMap::new();
        for (at, glyph) in content.glyphs.iter().enumerate() {
            if let Some(mcid) = content.marked_content_of(glyph).find_map(|m| m.mcid) {
                groups.entry(mcid).or_default().push(at);
            }
        }
        for (mcid, glyphs) in groups {
            let part = PageContent {
                glyphs: glyphs
                    .iter()
                    .map(|&at| content.glyphs[at].clone())
                    .collect(),
                images: Vec::new(),
                marked_content: content.marked_content.clone(),
                paths: Vec::new(),
                order: Vec::new(),
                groups: Vec::new(),
                shadings: Vec::new(),
                diagnostics: content.diagnostics.clone(),
            };
            let text = page_text(&part, &page.crop_box());
            texts.insert((index, mcid), text.replace("\n\n", "\n"));
        }
    }
    texts
}

/// The types whose text is a block of its own: a line apart from what is
/// around it.
const BLOCKS: &[&str] = &[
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
    "Aside",
    "Title",
    "FENote",
    "P",
    "Note",
    "Code",
    "H",
    "H1",
    "H2",
    "H3",
    "H4",
    "H5",
    "H6",
    "L",
    "LI",
    "Table",
    "TR",
    "THead",
    "TBody",
    "TFoot",
    "BibEntry",
    "Figure",
    "Formula",
    "Form",
];

/// The text of `element`, in reading order: its `/ActualText` if it has one,
/// else the text of its content and its descendants, blocks on lines of their
/// own (and what follows them), other elements and pieces joined by spaces. Cells of a row are
/// joined by tabs.
pub fn element_text(element: &TagElement, texts: &HashMap<(usize, i64), String>) -> String {
    if let Some(actual) = &element.actual_text {
        return actual.clone();
    }
    let mut out = String::new();
    let mut after_block = false;
    let separator = |out: &mut String, block: bool| {
        if out.is_empty() {
            return;
        }
        let sep = if block {
            "\n"
        } else if element.kind == "TR" {
            "\t"
        } else {
            " "
        };
        if !out.ends_with(['\n', ' ', '\t']) {
            out.push_str(sep);
        }
    };
    for child in &element.children {
        let (text, block) = match child {
            TagNode::Element(child) => (
                element_text(child, texts),
                BLOCKS.contains(&child.kind.as_str()),
            ),
            TagNode::Content {
                page: Some(page),
                mcid,
                stream: None,
            } => (
                texts.get(&(*page, *mcid)).cloned().unwrap_or_default(),
                false,
            ),
            _ => continue,
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        separator(&mut out, block || after_block);
        out.push_str(text);
        after_block = block;
    }
    out
}
