//! The structure of a page: its lines with their fonts, its headings with
//! their levels, and its regions (headings, paragraphs, lists, tables and
//! images) with where they are.

use super::analysis::{is_bold_name, page_spans};
use super::extract::{PageProblem, TextBlock, each_page_with, page_blocks};
use super::line::TextLine;
use super::markdown::{MarkdownStyle, block_size, is_numbered, is_short, join, list_item};
use super::tables::{Table, TableStrategy, page_tables};
use super::word::line_text;
use crate::content::{Interpreter, PlacedImage};
use crate::document::{Document, Rectangle};

/// A line of text of a page.
#[derive(Debug, Clone, PartialEq)]
pub struct PageLine {
    /// The block of the page it is in, from 0.
    pub block: usize,
    pub text: String,
    /// The box around it, in the default user space of the page.
    pub bbox: Rectangle,
    /// The size of its largest character, in points.
    pub size: f64,
    /// The font of its first piece of text, as the PDF names it.
    pub font: Option<String>,
    /// Whether all its text is in a bold font.
    pub bold: bool,
    /// Whether all its text is in an italic font.
    pub italic: bool,
}

/// What a region of a page is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionKind {
    Heading,
    Paragraph,
    List,
    Table,
    Image,
}

/// A part of a page that stands on its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub kind: RegionKind,
    /// The level of a heading, from 1; `None` for the rest.
    pub level: Option<usize>,
    /// Its text: the lines of a paragraph joined, an item of a list on each
    /// line without its marker, a table as Markdown, and nothing for an image.
    pub text: String,
    pub bbox: Rectangle,
}

/// A heading of a page.
#[derive(Debug, Clone, PartialEq)]
pub struct Heading {
    /// From 1, the largest.
    pub level: usize,
    pub text: String,
    pub bbox: Rectangle,
    pub size: f64,
}

/// The structure of a page.
#[derive(Debug, Clone, PartialEq)]
pub struct PageStructure {
    pub lines: Vec<PageLine>,
    pub regions: Vec<Region>,
    /// What kept some or all of its content from being read, if anything.
    pub problem: Option<PageProblem>,
}

impl PageStructure {
    /// The headings of the page, in order.
    pub fn headings(&self) -> Vec<Heading> {
        self.regions
            .iter()
            .filter(|region| region.kind == RegionKind::Heading)
            .map(|region| Heading {
                level: region.level.unwrap_or(1),
                text: region.text.clone(),
                bbox: region.bbox,
                size: self
                    .lines
                    .iter()
                    .filter(|line| inside(&region.bbox, &line.bbox))
                    .map(|line| line.size)
                    .fold(0.0, f64::max),
            })
            .collect()
    }
}

fn center(area: &Rectangle) -> (f64, f64) {
    (
        (area.left + area.right) / 2.0,
        (area.bottom + area.top) / 2.0,
    )
}

// Whether the center of `inner` is in `outer`.
fn inside(outer: &Rectangle, inner: &Rectangle) -> bool {
    let (x, y) = center(inner);
    x >= outer.left && x <= outer.right && y >= outer.bottom && y <= outer.top
}

/// The lines of a page, block by block, with the font of each.
pub fn page_lines(blocks: &[TextBlock]) -> Vec<PageLine> {
    let spans = page_spans(blocks);
    let mut result = Vec::new();
    for (block_index, block) in blocks.iter().enumerate() {
        for (line_index, line) in block.lines.iter().enumerate() {
            let text = line_text(line).trim().to_string();
            if text.is_empty() {
                continue;
            }
            let own: Vec<_> = spans
                .iter()
                .filter(|span| span.block == block_index && span.line == line_index)
                .filter(|span| !span.text.trim().is_empty())
                .collect();
            result.push(PageLine {
                block: block_index,
                text,
                bbox: line.bbox(),
                size: line.size(),
                font: own.first().and_then(|span| span.font.clone()),
                bold: !own.is_empty() && own.iter().all(|span| span.bold),
                italic: !own.is_empty() && own.iter().all(|span| span.italic),
            });
        }
    }
    result
}

// The regions of text a block is: a heading, or paragraphs and lists as its
// lines go.
fn block_regions(block: &TextBlock, style: &MarkdownStyle, bold: Option<usize>) -> Vec<Region> {
    let lines: Vec<(String, Rectangle)> = block
        .lines
        .iter()
        .map(|line| (line_text(line).trim().to_string(), line.bbox()))
        .filter(|(text, _)| !text.is_empty())
        .collect();
    let Some((_, first)) = lines.first() else {
        return Vec::new();
    };
    // A title in bold that starts a block of text in the regular font.
    if bold.is_some() && block.lines.len() > 1 {
        let in_bold = |line: &TextLine| {
            line.chars
                .iter()
                .filter(|c| !c.text.trim().is_empty())
                .all(|c| c.font_name().as_deref().is_some_and(is_bold_name))
        };
        let titled = block.lines.iter().take_while(|line| in_bold(line)).count();
        if (1..=2).contains(&titled) && titled < block.lines.len() {
            let piece = |lines: &[TextLine]| TextBlock {
                lines: lines.to_vec(),
                bbox: lines
                    .iter()
                    .skip(1)
                    .fold(lines[0].bbox(), |bbox, line| bbox.union(&line.bbox())),
            };
            let title = piece(&block.lines[..titled]);
            if is_bold_heading(&title, style) {
                let mut regions = block_regions(&title, style, bold);
                regions.extend(block_regions(&piece(&block.lines[titled..]), style, bold));
                return regions;
            }
        }
    }
    // A heading by its size, or, if `bold` gives the level of such headings, a
    // short block all in bold that is not larger than the body text.
    let sized = style.level(block_size(block)).filter(|_| is_short(block));
    let level = sized.or_else(|| bold.filter(|_| is_bold_heading(block, style)));
    if let Some(level) = level {
        let mut text = String::new();
        let mut bbox = *first;
        for (line, area) in &lines {
            join(&mut text, line);
            bbox = bbox.union(area);
        }
        return vec![Region {
            kind: RegionKind::Heading,
            level: Some(level),
            text,
            bbox,
        }];
    }
    let mut regions: Vec<Region> = Vec::new();
    for (text, area) in lines {
        let item = list_item(&text).map(|(_, rest)| rest.to_string());
        let kind = if item.is_some() {
            RegionKind::List
        } else {
            // A line that goes on goes on the region before it.
            regions
                .last()
                .map_or(RegionKind::Paragraph, |last| last.kind)
        };
        match (regions.last_mut(), item) {
            (Some(last), None) if last.kind == kind => {
                // Continues the paragraph, or the last item of the list.
                match last.kind {
                    RegionKind::List => {
                        let start = last.text.rfind('\n').map_or(0, |at| at + 1);
                        let mut item = last.text.split_off(start);
                        join(&mut item, &text);
                        last.text.push_str(&item);
                    }
                    _ => join(&mut last.text, &text),
                }
                last.bbox = last.bbox.union(&area);
            }
            (Some(last), Some(item)) if last.kind == RegionKind::List => {
                last.text.push('\n');
                last.text.push_str(&item);
                last.bbox = last.bbox.union(&area);
            }
            (_, item) => regions.push(Region {
                kind,
                level: None,
                text: item.unwrap_or(text),
                bbox: area,
            }),
        }
    }
    regions
}

// Whether a block is a short title in bold: up to two lines and 120 letters,
// not ending like a sentence, and no larger than the body text.
fn is_bold_heading(block: &TextBlock, style: &MarkdownStyle) -> bool {
    let text: String = block
        .lines
        .iter()
        .flat_map(|line| line.chars.iter().map(|c| c.text.as_str()))
        .collect();
    let text = text.trim();
    block.lines.len() <= 2
        && is_short(block)
        && !is_numbered(block)
        && text.chars().count() <= 120
        && !text.ends_with(['.', ',', ';'])
        && block_size(block) <= style.body * 1.12
        && block_size(block) >= style.body * 0.95
        && block
            .lines
            .iter()
            .flat_map(|line| line.chars.iter())
            .filter(|c| !c.text.trim().is_empty())
            .all(|c| c.font_name().as_deref().is_some_and(is_bold_name))
}

/// The structure of a page: `blocks` are its text blocks in reading order,
/// `tables` its tables, which replace the text inside them, and `images` the images
/// it paints. `style` says what a heading looks like; `bold`, if it is the level of
/// headings in bold at the size of the body text, makes those headings.
pub fn page_structure(
    images: &[PlacedImage],
    blocks: &[TextBlock],
    tables: &[Table],
    style: &MarkdownStyle,
    bold: Option<usize>,
) -> PageStructure {
    let mut regions: Vec<Region> = blocks
        .iter()
        .filter(|block| !tables.iter().any(|table| inside(&table.bbox, &block.bbox)))
        .flat_map(|block| block_regions(block, style, bold))
        .collect();
    let mut others: Vec<Region> = tables
        .iter()
        .map(|table| Region {
            kind: RegionKind::Table,
            level: None,
            text: super::markdown::table_markdown(table),
            bbox: table.bbox,
        })
        .collect();
    for placed in images {
        let bbox = placed.bounding_box();
        if !tables.iter().any(|table| inside(&table.bbox, &bbox)) {
            others.push(Region {
                kind: RegionKind::Image,
                level: None,
                text: String::new(),
                bbox,
            });
        }
    }
    // Tables and images go before the first region that starts below them.
    others.sort_by(|a, b| b.bbox.top.total_cmp(&a.bbox.top));
    for other in others.into_iter().rev() {
        let at = regions
            .iter()
            .position(|region| region.bbox.top <= other.bbox.top)
            .unwrap_or(regions.len());
        regions.insert(at, other);
    }
    PageStructure {
        lines: page_lines(blocks),
        regions,
        problem: None,
    }
}

/// The structure of every page of `document`. Headings are short blocks of
/// text larger than the body text of the whole document, as [`MarkdownStyle`]
/// finds them; tables are found as `strategy` says.
///
/// A locked document has pages without structure: unlock it first.
pub fn document_structure(
    document: &mut Document<'_>,
    strategy: TableStrategy,
) -> Vec<PageStructure> {
    let interpreter = Interpreter::painting(document.limits()).following_layers();
    let pages = each_page_with(document, interpreter, |content, visible| {
        let blocks = page_blocks(content, visible);
        let tables = page_tables(&content.paths, &blocks, strategy);
        (blocks, tables, content.images.clone())
    });
    let all: Vec<&[TextBlock]> = pages
        .iter()
        .map(|((blocks, _, _), _)| blocks.as_slice())
        .collect();
    let style = MarkdownStyle::of(&all);
    // Titles in bold at the size of the text are headings, one level under
    // those of larger text, unless most of the document is in bold.
    let (mut bold_letters, mut letters) = (0usize, 0usize);
    for c in all
        .iter()
        .flat_map(|blocks| blocks.iter())
        .flat_map(|b| b.lines.iter())
        .flat_map(|l| l.chars.iter())
    {
        let count = c.text.chars().filter(|c| !c.is_whitespace()).count();
        letters += count;
        if c.font_name().as_deref().is_some_and(is_bold_name) {
            bold_letters += count;
        }
    }
    let bold = (bold_letters * 10 < letters * 4).then(|| (style.headings.len() + 1).min(6));
    pages
        .iter()
        .map(|((blocks, tables, images), problem)| {
            let mut page = page_structure(images, blocks, tables, &style, bold);
            page.problem = *problem;
            page
        })
        .collect()
}
