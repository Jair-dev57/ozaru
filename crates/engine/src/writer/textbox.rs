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

/// A piece of a line of rich text: a word, or the space between two words, in
/// one style.
#[derive(Debug, Clone, PartialEq)]
pub struct RichItem {
    /// The index of its style, as the caller numbered them.
    pub style: usize,
    pub text: String,
    /// Whether it is a space, which a justified line stretches.
    pub space: bool,
    pub width: f64,
}

/// A line of rich text.
#[derive(Debug, Clone, PartialEq)]
pub struct RichLine {
    pub items: Vec<RichItem>,
    pub width: f64,
    /// Whether it is the last line of a paragraph, as [`TextLine::ends_paragraph`].
    pub ends_paragraph: bool,
}

impl RichLine {
    /// The line as text.
    pub fn text(&self) -> String {
        self.items.iter().map(|item| item.text.as_str()).collect()
    }

    /// Where the line starts, as [`TextLine::start`].
    pub fn start(&self, align: Align, box_width: f64) -> f64 {
        match align {
            Align::Left | Align::Justify => 0.0,
            Align::Center => (box_width - self.width) / 2.0,
            Align::Right => box_width - self.width,
        }
    }

    /// The extra width of each space of a justified line, as [`TextLine::extra_gap`].
    pub fn extra_gap(&self, box_width: f64) -> f64 {
        let gaps = self.items.iter().filter(|item| item.space).count();
        if self.ends_paragraph || gaps == 0 {
            0.0
        } else {
            ((box_width - self.width) / gaps as f64).max(0.0)
        }
    }
}

// What a text is made of before it is broken into lines.
enum Atom {
    Newline,
    Space(usize),
    // The pieces of a word, each in a style: a word can change style inside.
    Word(Vec<(usize, String)>),
}

fn atoms_of(runs: &[(String, usize)]) -> Vec<Atom> {
    let mut atoms: Vec<Atom> = Vec::new();
    let mut in_word = false;
    for (text, style) in runs {
        for c in text.replace("\r\n", "\n").replace('\r', "\n").chars() {
            if c == '\n' {
                atoms.push(Atom::Newline);
                in_word = false;
            } else if c == ' ' || c == '\t' {
                atoms.push(Atom::Space(*style));
                in_word = false;
            } else {
                match atoms.last_mut() {
                    Some(Atom::Word(pieces)) if in_word => match pieces.last_mut() {
                        Some((last, piece)) if last == style => piece.push(c),
                        _ => pieces.push((*style, c.to_string())),
                    },
                    _ => atoms.push(Atom::Word(vec![(*style, c.to_string())])),
                }
                in_word = true;
            }
        }
    }
    atoms
}

/// Breaks rich text into lines no wider than `width`. `runs` are pieces of text
/// with the index of their style; `measure` gives the width of a piece of text
/// in a style.
///
/// It breaks as [`wrap`] does: at spaces and new lines, a run of spaces counting
/// as one (the first one's style), and a word wider than `width` between its
/// characters. A word that changes style inside stays whole.
pub fn wrap_rich(
    runs: &[(String, usize)],
    width: f64,
    measure: &mut dyn FnMut(usize, &str) -> Result<f64>,
) -> Result<Vec<RichLine>> {
    let mut lines: Vec<RichLine> = Vec::new();
    let mut current: Vec<RichItem> = Vec::new();
    let mut current_width = 0.0;
    // A space waits until a word comes after it.
    let mut pending: Option<RichItem> = None;
    let finish = |current: &mut Vec<RichItem>, width: &mut f64, lines: &mut Vec<RichLine>| {
        lines.push(RichLine {
            items: std::mem::take(current),
            width: std::mem::take(width),
            ends_paragraph: false,
        });
    };
    for atom in atoms_of(runs) {
        match atom {
            Atom::Newline => {
                finish(&mut current, &mut current_width, &mut lines);
                if let Some(last) = lines.last_mut() {
                    last.ends_paragraph = true;
                }
                pending = None;
            }
            Atom::Space(style) => {
                if !current.is_empty() && pending.is_none() {
                    pending = Some(RichItem {
                        style,
                        text: " ".into(),
                        space: true,
                        width: measure(style, " ")?,
                    });
                }
            }
            Atom::Word(pieces) => {
                let mut items = Vec::new();
                let mut word_width = 0.0;
                for (style, text) in pieces {
                    let piece_width = measure(style, &text)?;
                    word_width += piece_width;
                    items.push(RichItem {
                        style,
                        text,
                        space: false,
                        width: piece_width,
                    });
                }
                let gap = pending.as_ref().map_or(0.0, |s| s.width);
                if !current.is_empty() && current_width + gap + word_width > width + 1e-9 {
                    finish(&mut current, &mut current_width, &mut lines);
                    pending = None;
                }
                if word_width > width {
                    // Too wide for any line: it fills lines of its own.
                    for item in items {
                        for character in item.text.chars() {
                            let one = character.to_string();
                            let one_width = measure(item.style, &one)?;
                            if !current.is_empty() && current_width + one_width > width + 1e-9 {
                                finish(&mut current, &mut current_width, &mut lines);
                            }
                            match current.last_mut() {
                                Some(last) if last.style == item.style && !last.space => {
                                    last.text.push(character);
                                    last.width += one_width;
                                }
                                _ => current.push(RichItem {
                                    style: item.style,
                                    text: one,
                                    space: false,
                                    width: one_width,
                                }),
                            }
                            current_width += one_width;
                        }
                    }
                    pending = None;
                    continue;
                }
                if let Some(space) = pending.take() {
                    current_width += space.width;
                    current.push(space);
                }
                current_width += word_width;
                current.extend(items);
            }
        }
    }
    if !current.is_empty() {
        finish(&mut current, &mut current_width, &mut lines);
        if let Some(last) = lines.last_mut() {
            last.ends_paragraph = true;
        }
    }
    Ok(lines)
}
