//! A PDF made of pictures: one page for each.

use std::sync::Arc;

use super::{Canvas, Editor, EmbeddedImage};
use crate::base::{Error, ErrorKind, Result};
use crate::document::Document;

/// How big the pages are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PageSize {
    /// Each page is as big as its picture at `dpi` pixels per inch (72 draws
    /// one pixel as one point), plus the margin.
    Image { dpi: f64 },
    /// Every page is `width` by `height` points; the picture is scaled down or
    /// up to fit inside the margin and centered.
    Fixed { width: f64, height: f64 },
}

/// Which way a page of a fixed size is turned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    /// Portrait for a picture taller than wide, landscape for one wider.
    Auto,
    Portrait,
    Landscape,
}

/// What [`images_to_pdf`] does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImagesToPdf {
    pub size: PageSize,
    /// Space around the picture, in points.
    pub margin: f64,
    /// Turns pages of a fixed size, as [`Orientation`] says.
    pub orientation: Orientation,
}

impl Default for ImagesToPdf {
    fn default() -> Self {
        Self {
            size: PageSize::Image { dpi: 72.0 },
            margin: 0.0,
            orientation: Orientation::Auto,
        }
    }
}

// A PDF with no pages, to put them in.
fn empty_pdf() -> Vec<u8> {
    let mut data = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (number, body) in [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [] /Count 0 >>",
    ]
    .iter()
    .enumerate()
    {
        offsets.push(data.len());
        data.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", number + 1).as_bytes());
    }
    let start = data.len();
    data.extend_from_slice(b"xref\n0 3\n0000000000 65535 f \n");
    for offset in offsets {
        data.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    data.extend_from_slice(
        format!("trailer\n<< /Size 3 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n").as_bytes(),
    );
    data
}

/// The orientation of a JPEG file from its Exif tag, 1 to 8 as the Exif
/// standard numbers them; 1 (as the pixels are) if it has none.
pub fn exif_orientation(data: &[u8]) -> u16 {
    if !data.starts_with(&[0xFF, 0xD8]) {
        return 1;
    }
    let mut at = 2;
    while at + 4 <= data.len() && data[at] == 0xFF {
        let marker = data[at + 1];
        let length = usize::from(u16::from_be_bytes([data[at + 2], data[at + 3]]));
        if marker == 0xDA || length < 2 {
            break;
        }
        let end = (at + 2 + length).min(data.len());
        let body = &data[at + 4..end];
        if marker == 0xE1 && body.starts_with(b"Exif\0\0") {
            return tiff_orientation(&body[6..]).unwrap_or(1);
        }
        at = end;
    }
    1
}

fn tiff_orientation(tiff: &[u8]) -> Option<u16> {
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let short = |at: usize| -> Option<u16> {
        let bytes: [u8; 2] = tiff.get(at..at + 2)?.try_into().ok()?;
        Some(if big {
            u16::from_be_bytes(bytes)
        } else {
            u16::from_le_bytes(bytes)
        })
    };
    let long = |at: usize| -> Option<usize> {
        let bytes: [u8; 4] = tiff.get(at..at + 4)?.try_into().ok()?;
        Some(if big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        } as usize)
    };
    let directory = long(4)?;
    let entries = usize::from(short(directory)?);
    for entry in 0..entries.min(256) {
        let at = directory + 2 + entry * 12;
        if short(at)? == 0x0112 {
            let value = short(at + 8)?;
            return (1..=8).contains(&value).then_some(value);
        }
    }
    None
}

// The matrix that puts a picture of the unit square, its first row up, on the
// rectangle at `(x, y)` of `width` by `height` as the orientation says; that
// is the size once turned.
fn orientation_matrix(orientation: u16, x: f64, y: f64, w: f64, h: f64) -> [f64; 6] {
    match orientation {
        2 => [-w, 0.0, 0.0, h, x + w, y],
        3 => [-w, 0.0, 0.0, -h, x + w, y + h],
        4 => [w, 0.0, 0.0, -h, x, y + h],
        5 => [0.0, -h, -w, 0.0, x + w, y + h],
        6 => [0.0, -h, w, 0.0, x, y + h],
        7 => [0.0, h, w, 0.0, x, y],
        8 => [0.0, h, -w, 0.0, x + w, y],
        _ => [w, 0.0, 0.0, h, x, y],
    }
}

/// Makes a PDF with a page for each of `files`, JPEG, PNG, BMP, GIF or TIFF
/// files; a TIFF of several pages gives a page for each.
///
/// A JPEG that its Exif tag says is turned is drawn turned. A picture that is
/// damaged or of another kind is an error, and nothing is made; so is a list
/// of no files (`NoPagesLeft`).
pub fn images_to_pdf(files: &[&[u8]], options: &ImagesToPdf) -> Result<Vec<u8>> {
    if files.is_empty() {
        return Err(Error::new(ErrorKind::NoPagesLeft, 0));
    }
    let base = empty_pdf();
    let mut document = Document::open(&base)?;
    let mut editor = Editor::new(&mut document)?;
    let margin = options.margin.max(0.0);
    let mut index = 0;
    for file in files {
        for image in EmbeddedImage::parse_all(file)? {
            add_page(
                &mut editor,
                index,
                Arc::new(image),
                exif_orientation(file),
                options,
                margin,
            )?;
            index += 1;
        }
    }
    editor.save()
}

// Adds a page at `index` with `image` drawn on it, turned as `orientation`
// says.
fn add_page(
    editor: &mut Editor<'_, '_>,
    index: usize,
    image: Arc<EmbeddedImage>,
    orientation: u16,
    options: &ImagesToPdf,
    margin: f64,
) -> Result<()> {
    let turned = orientation >= 5;
    let (pixels_w, pixels_h) = if turned {
        (f64::from(image.height()), f64::from(image.width()))
    } else {
        (f64::from(image.width()), f64::from(image.height()))
    };
    let (page_w, page_h, x, y, w, h) = match options.size {
        PageSize::Image { dpi } => {
            let scale = if dpi.is_finite() && dpi > 0.0 {
                72.0 / dpi
            } else {
                1.0
            };
            let (w, h) = (pixels_w * scale, pixels_h * scale);
            (w + 2.0 * margin, h + 2.0 * margin, margin, margin, w, h)
        }
        PageSize::Fixed { width, height } => {
            let (mut width, mut height) = (width.min(height), width.max(height));
            let landscape = match options.orientation {
                Orientation::Auto => pixels_w > pixels_h,
                Orientation::Portrait => false,
                Orientation::Landscape => true,
            };
            if landscape {
                std::mem::swap(&mut width, &mut height);
            }
            let room_w = (width - 2.0 * margin).max(1.0);
            let room_h = (height - 2.0 * margin).max(1.0);
            let scale = (room_w / pixels_w).min(room_h / pixels_h);
            let (w, h) = (pixels_w * scale, pixels_h * scale);
            (width, height, (width - w) / 2.0, (height - h) / 2.0, w, h)
        }
    };
    editor.insert_blank_page(index, page_w, page_h)?;
    let mut canvas = Canvas::new();
    canvas.save();
    canvas.transform(orientation_matrix(orientation, x, y, w, h))?;
    canvas.image(0.0, 0.0, 1.0, 1.0, &image)?;
    canvas.restore();
    editor.draw(index, &canvas)?;
    Ok(())
}
