//! Look for page text followed by a solid rectangular overlay.
//! Geometry and paint order are evidence for review, not proof of intent.

use crate::base::{DiagnosticKind, deadline};
use crate::content::{PageContent, PaintItem};
use crate::document::Rectangle;

/// A rectangle covering earlier non-space glyphs. No character data is retained.
#[derive(Debug)]
pub struct Overlay {
    pub bbox: Rectangle,
    pub glyphs: usize,
    pub unmapped: usize,
    pub color: [u8; 3],
}

#[derive(Default, Debug)]
pub struct Audit {
    pub overlays: Vec<Overlay>,
    pub incomplete: bool,
    pub has_images: bool,
}

/// Check one page interpreted in painting mode. Limit worst-case work on pages
/// with many paths and glyphs and report any shortfall to the caller.
pub fn audit_page(content: &PageContent, crop: Rectangle) -> Audit {
    let mut audit = Audit {
        incomplete: content
            .diagnostics
            .iter()
            .any(|d| d.kind() == DiagnosticKind::InvalidContents),
        has_images: !content.images.is_empty(),
        ..Audit::default()
    };
    let mut prior = Vec::new();
    let mut budget = 5_000_000usize;
    for (index, item) in content.order.iter().enumerate() {
        if index % 512 == 0 {
            deadline::check();
        }
        match *item {
            PaintItem::Glyph(i) => {
                let Some(glyph) = content.glyphs.get(i) else {
                    continue;
                };
                let text = glyph.text.as_deref().unwrap_or_default();
                if !text.is_empty() && text.trim().is_empty() {
                    continue;
                }
                let mapped = !text.is_empty() && !text.contains('\u{fffd}');
                let b = glyph.bounding_box();
                if b.width() > 0.0 && b.height() > 0.0 && b.intersection(&crop).is_some() {
                    prior.push((b, mapped));
                }
            }
            PaintItem::Path(i) if !prior.is_empty() => {
                let Some(path) = content.paths.get(i) else {
                    continue;
                };
                let paint = &path.paint;
                if path.in_glyph
                    || path.fill.is_none()
                    || paint.fill_pattern.is_some()
                    || paint.fill_alpha < 0.99
                {
                    continue;
                }
                let Some((left, bottom, right, top)) =
                    path.path.axis_aligned_rectangle(&path.matrix)
                else {
                    continue;
                };
                let Some(bbox) = (Rectangle {
                    left,
                    bottom,
                    right,
                    top,
                })
                .intersection(&crop) else {
                    continue;
                };
                let Some(left) = budget.checked_sub(prior.len()) else {
                    audit.incomplete = true;
                    break;
                };
                budget = left;
                let mut overlay = Overlay {
                    bbox,
                    glyphs: 0,
                    unmapped: 0,
                    color: paint.fill_color,
                };
                for (j, (b, mapped)) in prior.iter().enumerate() {
                    if j % 4096 == 0 {
                        deadline::check();
                    }
                    if let Some(overlap) = b.intersection(&bbox)
                        && overlap.width() * overlap.height() >= 0.5 * b.width() * b.height()
                    {
                        if *mapped {
                            overlay.glyphs += 1;
                        } else {
                            overlay.unmapped += 1;
                        }
                    }
                }
                if overlay.glyphs + overlay.unmapped > 0 {
                    audit.incomplete |=
                        overlay.unmapped > 0 || paint.soft_mask.is_some() || paint.clip.is_some();
                    if audit.overlays.len() >= 100_000 {
                        audit.incomplete = true;
                        break;
                    }
                    audit.overlays.push(overlay);
                }
            }
            _ => {}
        }
    }
    audit
}
