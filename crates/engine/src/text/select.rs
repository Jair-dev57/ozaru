//! The text inside a rectangle of a page, and the text between two points, as
//! selecting with a mouse gives it.

use super::extract::TextBlock;
use super::glyph::TextChar;
use super::word::reading_order;
use crate::document::Rectangle;

// The text of the characters `keep` accepts, in reading order, a line of the
// page on each line of the result and a space where the text needs one
// between two characters kept.
fn collect(blocks: &[TextBlock], mut keep: impl FnMut(usize, &TextChar) -> bool) -> String {
    let mut out = String::new();
    let mut index = 0usize;
    for line in blocks.iter().flat_map(|block| block.lines.iter()) {
        let mut text = String::new();
        let mut pending_space = false;
        for piece in reading_order(line) {
            match piece {
                None => pending_space = !text.is_empty(),
                Some(character) => {
                    let kept = keep(index, character);
                    index += 1;
                    if !kept {
                        // A character dropped in the middle of a line breaks
                        // the space that was waiting for the next one.
                        continue;
                    }
                    if pending_space {
                        text.push(' ');
                        pending_space = false;
                    }
                    text.push_str(&character.text);
                }
            }
        }
        let text = text.trim();
        if !text.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(text);
        }
    }
    out
}

/// The text whose characters have their center inside `area`, in the default
/// user space of the page.
pub fn text_in_rectangle(blocks: &[TextBlock], area: &Rectangle) -> String {
    collect(blocks, |_, c| {
        let (x, y) = (
            (c.bbox.left + c.bbox.right) / 2.0,
            (c.bbox.bottom + c.bbox.top) / 2.0,
        );
        x >= area.left && x <= area.right && y >= area.bottom && y <= area.top
    })
}

// How far `point` is from the box: 0 inside it.
fn distance_to(bbox: &Rectangle, (x, y): (f64, f64)) -> f64 {
    let dx = (bbox.left - x).max(0.0).max(x - bbox.right);
    let dy = (bbox.bottom - y).max(0.0).max(y - bbox.top);
    dx.hypot(dy)
}

/// The text from the character nearest `from` to the one nearest `to`, both
/// included, in reading order, as selecting from one point to the other
/// gives it. The points can come in either order.
pub fn text_between(blocks: &[TextBlock], from: (f64, f64), to: (f64, f64)) -> String {
    let mut best: [Option<(usize, f64)>; 2] = [None, None];
    let mut index = 0usize;
    for line in blocks.iter().flat_map(|block| block.lines.iter()) {
        for character in reading_order(line).into_iter().flatten() {
            for (slot, point) in best.iter_mut().zip([from, to]) {
                let d = distance_to(&character.bbox, point);
                if slot.is_none_or(|(_, best)| d < best) {
                    *slot = Some((index, d));
                }
            }
            index += 1;
        }
    }
    let (Some((a, _)), Some((b, _))) = (best[0], best[1]) else {
        return String::new();
    };
    let (first, last) = (a.min(b), a.max(b));
    collect(blocks, |i, _| (first..=last).contains(&i))
}
