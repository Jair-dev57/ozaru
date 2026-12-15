//! The trace of the text of a page: every string the page shows, in the order
//! it was painted, with how it was painted (filled, stroked, invisible, as a
//! clip), its color, opacity and line, and each glyph with its character
//! code. It is what PyMuPDF calls the text trace.

use std::sync::Arc;

use super::extract::{PageProblem, each_page_with};
use super::tree::flags_of;
use crate::content::{Glyph, Interpreter, PageContent, PaintItem, TextRenderingMode};
use crate::document::{Document, Rectangle};

/// One glyph of a traced string.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceChar {
    /// The text the font maps its code to: empty if it doesn't say.
    pub text: String,
    /// The character code in the string.
    pub code: u32,
    pub origin: (f64, f64),
    pub bbox: Rectangle,
}

/// A string shown by one text-showing operator, or by one piece of a `TJ`
/// array run together.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceSpan {
    /// Its place among everything the page painted, from 0.
    pub sequence: usize,
    pub mode: TextRenderingMode,
    pub font: Option<String>,
    pub size: f64,
    /// As in [`super::TreeSpan::flags`].
    pub flags: u32,
    /// The color of the fill, or of the stroke if the text is only stroked.
    pub color: [f64; 3],
    /// The opacity of what paints the text.
    pub opacity: f64,
    /// The width of the line text is stroked with, in points; 0 if it isn't.
    pub line_width: f64,
    pub direction: (f64, f64),
    pub vertical: bool,
    pub ascender: f64,
    pub descender: f64,
    pub bbox: Rectangle,
    pub chars: Vec<TraceChar>,
}

/// The trace of one page.
#[derive(Debug, Clone, PartialEq)]
pub struct PageTrace {
    pub spans: Vec<TraceSpan>,
    pub problem: Option<PageProblem>,
}

fn strokes(mode: TextRenderingMode) -> bool {
    use TextRenderingMode::*;
    matches!(mode, Stroke | FillStroke | StrokeClip | FillStrokeClip)
}

fn trace(content: &PageContent) -> Vec<TraceSpan> {
    let mut spans: Vec<TraceSpan> = Vec::new();
    let mut ended = true;
    let mut last_glyph: Option<&Glyph> = None;
    for (sequence, item) in content.order.iter().enumerate() {
        let PaintItem::Glyph(index) = item else {
            // Something else painted between two glyphs ends the span.
            ended = true;
            continue;
        };
        let Some(glyph) = content.glyphs.get(*index) else {
            continue;
        };
        let text = glyph.text.as_deref().unwrap_or_default().to_string();
        let character = TraceChar {
            text,
            code: glyph.code.value,
            origin: glyph.origin(),
            bbox: glyph.bounding_box(),
        };
        // Glyphs that follow each other with the same font, size, mode, paint
        // and direction are one span, however the operators cut the string.
        let joins = !ended
            && last_glyph.is_some_and(|before: &Glyph| {
                Arc::ptr_eq(&before.font, &glyph.font)
                    && before.rendering_mode == glyph.rendering_mode
                    && (before.font_size - glyph.font_size).abs() < 1e-9
                    && (before.matrix.a - glyph.matrix.a).abs() < 1e-6
                    && (before.matrix.b - glyph.matrix.b).abs() < 1e-6
                    && (Arc::ptr_eq(&before.paint, &glyph.paint) || *before.paint == *glyph.paint)
                    && before.text_object == glyph.text_object
            });
        ended = false;
        last_glyph = Some(glyph);
        if joins && let Some(span) = spans.last_mut() {
            span.bbox = span.bbox.union(&character.bbox);
            span.chars.push(character);
            continue;
        }
        let paint = &glyph.paint;
        let rgb = |c: [u8; 3]| c.map(|v| f64::from(v) / 255.0);
        let stroked = strokes(glyph.rendering_mode);
        let only_stroke = matches!(
            glyph.rendering_mode,
            TextRenderingMode::Stroke | TextRenderingMode::StrokeClip
        );
        let font = glyph
            .font
            .base_font()
            .map(|n| String::from_utf8_lossy(n.as_bytes()).into_owned());
        let extent = glyph.font.extent();
        let m = &glyph.matrix;
        let size = (m.c * m.c + m.d * m.d).sqrt();
        // The line is scaled by the page's matrix, not by the font size that
        // the glyph's matrix includes.
        let scale = if glyph.font_size.abs() > 1e-9 {
            (m.a * m.d - m.b * m.c).abs().sqrt() / glyph.font_size.abs()
        } else {
            0.0
        };
        let along = match &glyph.vertical {
            Some(_) => (-m.c, -m.d),
            None => (m.a, m.b),
        };
        let length = (along.0 * along.0 + along.1 * along.1).sqrt();
        let direction = if length > 1e-9 {
            (along.0 / length, along.1 / length)
        } else {
            (1.0, 0.0)
        };
        spans.push(TraceSpan {
            sequence,
            mode: glyph.rendering_mode,
            flags: flags_of(font.as_deref()),
            font,
            size,
            color: rgb(if only_stroke {
                paint.stroke_color
            } else {
                paint.fill_color
            }),
            opacity: if only_stroke {
                paint.stroke_alpha
            } else {
                paint.fill_alpha
            },
            line_width: if stroked {
                paint.line.width * scale
            } else {
                0.0
            },
            direction,
            vertical: glyph.vertical.is_some(),
            ascender: extent.ascent * size,
            descender: extent.descent * size,
            bbox: character.bbox,
            chars: vec![character],
        });
    }
    spans
}

/// The text trace of every page of `document`. Text of hidden layers is
/// left out.
///
/// A locked document has pages without a trace: unlock it first.
pub fn document_trace(document: &mut Document<'_>) -> Vec<PageTrace> {
    let interpreter = Interpreter::painting(document.limits()).following_layers();
    each_page_with(document, interpreter, |content, _| trace(content))
        .into_iter()
        .map(|(spans, problem)| PageTrace { spans, problem })
        .collect()
}
