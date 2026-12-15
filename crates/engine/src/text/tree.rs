//! The text of a page as a tree: blocks of lines of spans of characters, each
//! with its box, its quad (the four corners, turned as the text is), where it
//! starts and the font it is in. It is what PyMuPDF gives as a text page's
//! dictionary.

use super::analysis::{is_bold_name, is_italic_name, same_style};
use super::extract::TextBlock;
use super::glyph::TextChar;
use super::word::reading_order;
use crate::document::Rectangle;

/// One character, or the several a ligature stands for.
#[derive(Debug, Clone, PartialEq)]
pub struct TreeChar {
    pub text: String,
    /// Where it starts, on the baseline.
    pub origin: (f64, f64),
    pub bbox: Rectangle,
    /// Its corners: bottom left, bottom right, top right, top left.
    pub quad: [(f64, f64); 4],
}

/// A run of characters on a line with one font, size and color.
#[derive(Debug, Clone, PartialEq)]
pub struct TreeSpan {
    pub text: String,
    pub font: Option<String>,
    pub size: f64,
    pub color: [u8; 3],
    /// Bits as PyMuPDF has them: 2 italic, 4 serif, 8 monospaced, 16 bold.
    /// The name of the font says which; 1 (superscript) is never set.
    pub flags: u32,
    /// How far the font reaches above and below the baseline, in points
    /// (the descender is negative).
    pub ascender: f64,
    pub descender: f64,
    /// Where the span starts, on the baseline.
    pub origin: (f64, f64),
    pub bbox: Rectangle,
    pub quad: [(f64, f64); 4],
    /// Its characters. A space the text needs where the page has none is a
    /// character of no width.
    pub chars: Vec<TreeChar>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreeLine {
    /// 1 for vertical writing.
    pub vertical: bool,
    /// The direction the line runs in, a unit vector.
    pub direction: (f64, f64),
    pub bbox: Rectangle,
    pub quad: [(f64, f64); 4],
    pub spans: Vec<TreeSpan>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreeBlock {
    pub bbox: Rectangle,
    pub lines: Vec<TreeLine>,
}

fn tree_char(c: &TextChar, text: String) -> TreeChar {
    TreeChar {
        text,
        origin: c.start,
        bbox: c.bbox,
        quad: c.quad,
    }
}

// The smallest rectangle along `direction` around the corners of `chars`,
// as a quad: bottom left, bottom right, top right, top left.
fn quad_around<'a>(
    chars: impl Iterator<Item = &'a TextChar>,
    direction: (f64, f64),
) -> [(f64, f64); 4] {
    let (dx, dy) = direction;
    // "Up" is a quarter turn counterclockwise from the direction.
    let (ux, uy) = (-dy, dx);
    let (mut a0, mut a1, mut u0, mut u1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for c in chars {
        for (x, y) in c.quad {
            let (a, u) = (x * dx + y * dy, x * ux + y * uy);
            a0 = a0.min(a);
            a1 = a1.max(a);
            u0 = u0.min(u);
            u1 = u1.max(u);
        }
    }
    let at = |a: f64, u: f64| (a * dx + u * ux, a * dy + u * uy);
    [at(a0, u0), at(a1, u0), at(a1, u1), at(a0, u1)]
}

pub(super) fn flags_of(name: Option<&str>) -> u32 {
    let Some(name) = name else { return 0 };
    let lower = name.to_ascii_lowercase();
    let lower = lower.rsplit('+').next().unwrap_or(&lower);
    let mut flags = 0;
    if is_italic_name(name) {
        flags |= 2;
    }
    if [
        "times", "serif", "roman", "georgia", "garamond", "palatino", "cambria", "minion", "book",
    ]
    .iter()
    .any(|w| lower.contains(w))
        && !lower.contains("sans")
    {
        flags |= 4;
    }
    if [
        "courier",
        "mono",
        "consolas",
        "typewriter",
        "fixed",
        "menlo",
    ]
    .iter()
    .any(|w| lower.contains(w))
    {
        flags |= 8;
    }
    if is_bold_name(name) {
        flags |= 16;
    }
    flags
}

fn make_span(first: &TextChar, direction: (f64, f64)) -> (TreeSpan, Vec<TextChar>) {
    let font = first.font_name();
    let extent = first.font.extent();
    (
        TreeSpan {
            text: String::new(),
            flags: flags_of(font.as_deref()),
            font,
            size: first.size,
            color: first.color,
            ascender: extent.ascent * first.size,
            descender: extent.descent * first.size,
            origin: first.start,
            bbox: first.bbox,
            quad: quad_around(std::iter::once(first), direction),
            chars: Vec::new(),
        },
        Vec::new(),
    )
}

/// The tree of the blocks of a page. Lines are in reading order; the
/// coordinates are in the default user space of the page.
pub fn page_tree(blocks: &[TextBlock]) -> Vec<TreeBlock> {
    blocks
        .iter()
        .map(|block| TreeBlock {
            bbox: block.bbox,
            lines: block.lines.iter().filter_map(tree_line).collect(),
        })
        .filter(|block| !block.lines.is_empty())
        .collect()
}

fn tree_line(line: &super::line::TextLine) -> Option<TreeLine> {
    let direction = line.direction();
    let mut spans: Vec<(TreeSpan, Vec<TextChar>)> = Vec::new();
    let mut first: Option<&TextChar> = None;
    let mut previous: Option<&TextChar> = None;
    for piece in reading_order(line) {
        let Some(character) = piece else {
            // A space the text needs: a character of no width after the last.
            if let (Some((span, _)), Some(before)) = (spans.last_mut(), previous) {
                span.text.push(' ');
                let mut space = tree_char(before, " ".to_string());
                space.origin = before.end;
                space.quad = [
                    before.quad[1],
                    before.quad[1],
                    before.quad[2],
                    before.quad[2],
                ];
                space.bbox = Rectangle::around(&space.quad);
                span.chars.push(space);
            }
            continue;
        };
        let gap = previous.is_some_and(|before| {
            let (dx, dy) = direction;
            let along =
                (character.start.0 - before.end.0) * dx + (character.start.1 - before.end.1) * dy;
            along > character.size.max(before.size)
        });
        previous = Some(character);
        let continues = !gap && first.is_some_and(|first| same_style(first, character));
        if gap && let Some((span, _)) = spans.last_mut() {
            trim_end(span);
        }
        match spans.last_mut() {
            Some((span, glyphs)) if continues => {
                span.text.push_str(&character.text);
                span.chars
                    .push(tree_char(character, character.text.clone()));
                glyphs.push(character.clone());
            }
            _ => {
                first = Some(character);
                let (mut span, mut glyphs) = make_span(character, direction);
                span.text.push_str(&character.text);
                span.chars
                    .push(tree_char(character, character.text.clone()));
                glyphs.push(character.clone());
                spans.push((span, glyphs));
            }
        }
    }
    if let Some((span, _)) = spans.last_mut() {
        trim_end(span);
    }
    let mut result: Vec<TreeSpan> = Vec::new();
    for (mut span, glyphs) in spans {
        if span.text.is_empty() {
            continue;
        }
        span.bbox = glyphs
            .iter()
            .skip(1)
            .fold(glyphs[0].bbox, |b, c| b.union(&c.bbox));
        span.quad = quad_around(glyphs.iter(), direction);
        result.push(span);
    }
    if result.is_empty() {
        return None;
    }
    let bbox = line.bbox();
    let vertical = direction.0.abs() < 1e-6 && direction.1 < -0.5;
    Some(TreeLine {
        vertical,
        direction,
        bbox,
        quad: quad_around(line.chars.iter(), direction),
        spans: result,
    })
}

// Removes the spaces at the end of a span, from its text and from its
// characters: one whose text ends in spaces (an `/ActualText`) is cut too.
fn trim_end(span: &mut TreeSpan) {
    let trimmed = span.text.trim_end().len();
    span.text.truncate(trimmed);
    while let Some(last) = span.chars.last_mut() {
        if last.text.trim().is_empty() {
            span.chars.pop();
            continue;
        }
        let cut = last.text.trim_end().len();
        last.text.truncate(cut);
        break;
    }
}
