//! The vector graphics of a page: every path it fills or strokes, as lines,
//! curves and rectangles with the colors and line it was painted with (ISO
//! 32000-2, section 8.5). It is what PyMuPDF calls `get_drawings`.

use crate::base::DiagnosticKind;
use crate::content::{Interpreter, PaintItem, PaintedPath};
use crate::document::{Document, Rectangle};
use crate::render::{FillRule, LineCap, LineJoin, Segment};
use crate::text::PageProblem;

/// A piece of a drawing, in the default user space of the page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DrawItem {
    Line {
        from: (f64, f64),
        to: (f64, f64),
    },
    /// A cubic Bézier curve.
    Curve {
        from: (f64, f64),
        control1: (f64, f64),
        control2: (f64, f64),
        to: (f64, f64),
    },
    /// A closed subpath of four sides along the axes, as the `re` operator
    /// makes: its box.
    Rectangle(Rectangle),
}

/// A path the page filled, stroked or both.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub items: Vec<DrawItem>,
    /// The smallest rectangle around the items, in the page's space.
    pub bbox: Rectangle,
    /// Whether it was filled, and whether it was stroked.
    pub filled: bool,
    pub stroked: bool,
    /// The fill color as RGB from 0 to 1, if it was filled with a color: not
    /// when a pattern (a tiling or a shading) painted it.
    pub fill: Option<[f64; 3]>,
    /// The stroke color as RGB from 0 to 1, if it was stroked with a color.
    pub stroke: Option<[f64; 3]>,
    /// Whether a pattern painted the fill, or the stroke, and not a color.
    pub fill_pattern: bool,
    pub stroke_pattern: bool,
    pub fill_opacity: f64,
    pub stroke_opacity: f64,
    /// Whether the fill used the even-odd rule.
    pub even_odd: bool,
    /// The line width, in the page's units (the scale of the path's matrix
    /// applied). Zero if it was not stroked.
    pub width: f64,
    pub cap: LineCap,
    pub join: LineJoin,
    pub miter_limit: f64,
    /// The lengths of dashes and gaps, in the page's units, and the phase.
    /// Empty for a solid line.
    pub dashes: Vec<f64>,
    pub dash_phase: f64,
    /// Whether the last subpath was closed.
    pub closed: bool,
    /// Its place in the order the page painted things, from 0, counting
    /// paths, text and images.
    pub sequence: usize,
}

/// The drawings of one page.
#[derive(Debug, Clone, PartialEq)]
pub struct PageDrawings {
    pub drawings: Vec<Drawing>,
    /// What kept some or all of its content from being read, if anything.
    pub problem: Option<PageProblem>,
}

/// The drawings of every page of `document`, in the order they are painted.
/// Paths that only clip aren't drawings, and neither are those of hidden
/// layers.
///
/// A locked document has pages without drawings: unlock it first.
pub fn document_drawings(document: &mut Document<'_>) -> Vec<PageDrawings> {
    let pages = document.pages().to_vec();
    let mut interpreter = Interpreter::painting(document.limits()).following_layers();
    pages
        .iter()
        .map(|page| {
            if page.is_damaged() {
                return PageDrawings {
                    drawings: Vec::new(),
                    problem: Some(PageProblem::Damaged),
                };
            }
            let content = interpreter.run_page(document.resolver(), page);
            let unreadable = content
                .diagnostics
                .iter()
                .any(|d| d.kind() == DiagnosticKind::InvalidContents);
            let mut drawings: Vec<Drawing> = Vec::new();
            for (sequence, item) in content.order.iter().enumerate() {
                let PaintItem::Path(index) = item else {
                    continue;
                };
                let Some(painted) = content.paths.get(*index).filter(|p| !p.in_glyph) else {
                    continue;
                };
                let Some(next) = drawing(painted, sequence) else {
                    continue;
                };
                // A fill and then a stroke of the same path, with nothing
                // painted between, is one drawing painted both ways, as
                // `B` does (and as MuPDF reports it).
                if let Some(last) = drawings.last_mut()
                    && last.sequence + 1 == sequence
                    && !last.stroked
                    && last.filled
                    && !next.filled
                    && next.stroked
                    && same_shape(&last.items, &next.items)
                {
                    last.stroked = true;
                    last.stroke = next.stroke;
                    last.stroke_pattern = next.stroke_pattern;
                    last.stroke_opacity = next.stroke_opacity;
                    last.width = next.width;
                    last.cap = next.cap;
                    last.join = next.join;
                    last.miter_limit = next.miter_limit;
                    last.dashes = next.dashes;
                    last.dash_phase = next.dash_phase;
                    last.closed |= next.closed;
                    continue;
                }
                drawings.push(next);
            }
            PageDrawings {
                drawings,
                problem: unreadable.then_some(PageProblem::UnreadableContent),
            }
        })
        .collect()
}

fn drawing(painted: &PaintedPath, sequence: usize) -> Option<Drawing> {
    let matrix = &painted.matrix;
    let at = |x: f64, y: f64| matrix.apply(x, y);
    let mut items = Vec::new();
    let mut closed = false;
    let mut start = (0.0, 0.0);
    let mut here = (0.0, 0.0);
    // A rectangle is a subpath of a move, three or four lines and a close
    // with sides along the axes: found by looking ahead.
    let segments = &painted.path.segments;
    let mut i = 0;
    while i < segments.len() {
        match segments[i] {
            Segment::Move(x, y) => {
                if let Some((rectangle, used)) = rectangle_at(segments, i, matrix) {
                    items.push(DrawItem::Rectangle(rectangle));
                    closed = true;
                    i += used;
                    continue;
                }
                start = at(x, y);
                here = start;
                closed = false;
            }
            Segment::Line(x, y) => {
                let to = at(x, y);
                items.push(DrawItem::Line { from: here, to });
                here = to;
                closed = false;
            }
            Segment::Curve(x1, y1, x2, y2, x3, y3) => {
                let to = at(x3, y3);
                items.push(DrawItem::Curve {
                    from: here,
                    control1: at(x1, y1),
                    control2: at(x2, y2),
                    to,
                });
                here = to;
                closed = false;
            }
            Segment::Close => {
                if here != start {
                    items.push(DrawItem::Line {
                        from: here,
                        to: start,
                    });
                    here = start;
                }
                closed = true;
            }
        }
        i += 1;
    }
    if items.is_empty() {
        return None;
    }
    let mut points = Vec::new();
    for item in &items {
        match *item {
            DrawItem::Line { from, to } => points.extend([from, to]),
            DrawItem::Curve {
                from,
                control1,
                control2,
                to,
            } => points.extend([from, control1, control2, to]),
            DrawItem::Rectangle(r) => {
                points.extend([(r.left, r.bottom), (r.right, r.top)]);
            }
        }
    }
    let rgb = |c: [u8; 3]| c.map(|v| f64::from(v) / 255.0);
    let paint = &painted.paint;
    // How much a length in the path's space grows: the square root of the
    // area scale.
    let scale = (matrix.a * matrix.d - matrix.b * matrix.c).abs().sqrt();
    let line = &paint.line;
    Some(Drawing {
        items,
        bbox: Rectangle::around(&points),
        filled: painted.fill.is_some(),
        stroked: painted.stroke,
        fill: (painted.fill.is_some() && paint.fill_pattern.is_none())
            .then(|| rgb(paint.fill_color)),
        stroke: (painted.stroke && paint.stroke_pattern.is_none()).then(|| rgb(paint.stroke_color)),
        fill_pattern: painted.fill.is_some() && paint.fill_pattern.is_some(),
        stroke_pattern: painted.stroke && paint.stroke_pattern.is_some(),
        fill_opacity: paint.fill_alpha,
        stroke_opacity: paint.stroke_alpha,
        even_odd: painted.fill == Some(FillRule::EvenOdd),
        width: if painted.stroke {
            line.width * scale
        } else {
            0.0
        },
        cap: line.cap,
        join: line.join,
        miter_limit: line.miter_limit,
        dashes: line.dash.iter().map(|d| d * scale).collect(),
        dash_phase: line.dash_phase * scale,
        closed,
        sequence,
    })
}

// The rectangle the subpath that starts at `segments[at]` is, and how many
// segments it takes.
fn rectangle_at(
    segments: &[Segment],
    at: usize,
    matrix: &crate::content::Matrix,
) -> Option<(Rectangle, usize)> {
    let end = segments[at..]
        .iter()
        .position(|s| matches!(s, Segment::Close))?
        + at;
    // Only a subpath of its own: a move, lines and a close, then another move
    // or the end.
    if !matches!(segments.get(end + 1), None | Some(Segment::Move(..))) {
        return None;
    }
    let part = crate::render::Path {
        segments: segments[at..=end].to_vec(),
    };
    // The smaller corner first: `(left, bottom, right, top)` in PDF terms.
    let (left, bottom, right, top) = part.axis_aligned_rectangle(matrix)?;
    Some((
        Rectangle {
            left,
            bottom,
            right,
            top,
        },
        end - at + 1,
    ))
}

// Whether two lists of items are the same path: the stroke of a path that
// was closed with a line back to its start has that last line too.
fn same_shape(a: &[DrawItem], b: &[DrawItem]) -> bool {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    long.len() <= short.len() + 1 && long[..short.len()] == *short
        && long[short.len()..].iter().all(|extra| {
            matches!(extra, DrawItem::Line { to, .. } if short.first().is_some_and(|first| match first {
                DrawItem::Line { from, .. } | DrawItem::Curve { from, .. } => from == to,
                DrawItem::Rectangle(_) => false,
            }))
        })
}
