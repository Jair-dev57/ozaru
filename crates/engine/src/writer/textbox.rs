//! Text in a box: where the lines of a text break so it fits a width, and where
//! each of them goes for an alignment.
//!
//! This is layout only, with no PDF in it: the width of a piece of text comes
//! from the caller, so it works with any font.

use crate::base::Result;

/// How the lines of a text sit between the sides of a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    /// Both sides, by spreading the gaps between words. The last line of a
    /// paragraph stays at the left.
    Justify,
}

/// A line of a text in a box.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    /// The words of the line, with no spaces.
    pub words: Vec<String>,
    /// The width of the words with one space between each.
    pub width: f64,
    /// Whether it is the last line of a paragraph, or of the text: a line
    /// that isn't is the one a justified text stretches.
    pub ends_paragraph: bool,
}

impl TextLine {
    /// The line as text, a space between words.
    pub fn text(&self) -> String {
        self.words.join(" ")
    }

    /// Where the line starts, from the left side of a box `box_width` wide.
    /// Justified lines start at the left.
    pub fn start(&self, align: Align, box_width: f64) -> f64 {
        match align {
            Align::Left | Align::Justify => 0.0,
            Align::Center => (box_width - self.width) / 2.0,
            Align::Right => box_width - self.width,
        }
    }

    /// The extra width of each gap between words of a justified line in a box
    /// `box_width` wide: zero for the last line of a paragraph, and for a line
    /// of one word.
    pub fn extra_gap(&self, box_width: f64) -> f64 {
        let gaps = self.words.len().saturating_sub(1);
        if self.ends_paragraph || gaps == 0 {
            0.0
        } else {
            ((box_width - self.width) / gaps as f64).max(0.0)
        }
    }
}

/// Breaks `text` into lines no wider than `width`, with `measure` giving the
/// width of a piece of text.
///
/// Lines break at spaces and at the new lines of the text, which start a
/// paragraph; an empty line in the text is an empty line in the result. A run
/// of spaces or tabs counts as one space. A word wider than the box breaks
/// between its characters.
pub fn wrap(
    text: &str,
    width: f64,
    measure: &mut dyn FnMut(&str) -> Result<f64>,
) -> Result<Vec<TextLine>> {
    let mut lines = Vec::new();
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let space = measure(" ")?;
    for paragraph in normalized.split('\n') {
        let words: Vec<&str> = paragraph
            .split([' ', '\t'])
            .filter(|w| !w.is_empty())
            .collect();
        if words.is_empty() {
            lines.push(TextLine {
                words: Vec::new(),
                width: 0.0,
                ends_paragraph: true,
            });
            continue;
        }
        let mut current: Vec<String> = Vec::new();
        let mut current_width = 0.0;
        for word in words {
            let word_width = measure(word)?;
            if word_width > width {
                // Too wide for any line: it fills lines of its own.
                if !current.is_empty() {
                    lines.push(line(std::mem::take(&mut current), current_width));
                }
                let mut pieces = break_word(word, width, measure)?;
                let (last, last_width) = pieces.pop().unwrap_or_default();
                for (piece, piece_width) in pieces {
                    lines.push(line(vec![piece], piece_width));
                }
                current = vec![last];
                current_width = last_width;
                continue;
            }
            if current.is_empty() {
                current.push(word.to_string());
                current_width = word_width;
            } else if current_width + space + word_width <= width + 1e-9 {
                current.push(word.to_string());
                current_width += space + word_width;
            } else {
                lines.push(line(std::mem::take(&mut current), current_width));
                current.push(word.to_string());
                current_width = word_width;
            }
        }
        if !current.is_empty() {
            lines.push(line(current, current_width));
        }
        if let Some(last) = lines.last_mut() {
            last.ends_paragraph = true;
        }
    }
    Ok(lines)
}

fn line(words: Vec<String>, width: f64) -> TextLine {
    TextLine {
        words,
        width,
        ends_paragraph: false,
    }
}

// The pieces of a word wider than `width`, each with its width: as many
// characters as fit, and at least one.
fn break_word(
    word: &str,
    width: f64,
    measure: &mut dyn FnMut(&str) -> Result<f64>,
) -> Result<Vec<(String, f64)>> {
    let mut pieces = Vec::new();
    let mut piece = String::new();
    let mut piece_width = 0.0;
    for character in word.chars() {
        let mut longer = piece.clone();
        longer.push(character);
        let longer_width = measure(&longer)?;
        if longer_width > width && !piece.is_empty() {
            pieces.push((std::mem::take(&mut piece), piece_width));
            piece.push(character);
            piece_width = measure(&piece)?;
        } else {
            piece = longer;
            piece_width = longer_width;
        }
    }
    if !piece.is_empty() {
        pieces.push((piece, piece_width));
    }
    Ok(pieces)
}
