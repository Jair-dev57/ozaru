//! Optimizing the images of a document: see [`Editor::optimize_images`].

use std::collections::{BTreeMap, HashSet};

use super::Editor;
use super::clean::parallel_map;
use super::compress::complete;
use crate::base::{Limits, Result};
use crate::content::{ImageSource, Interpreter};
use crate::filters::{ImageFilter, decode_image_data, decode_jpeg};
use crate::images::{ColorSpace, ImageDescription, PngColor, pixels, read_color_space};
use crate::syntax::{Dictionary, Object, ObjectId};
use crate::writer::optimize::{ImageOptions, ImageReport, Input, Pixels, apply, optimize};

// How many bytes of pixels are held at once, read and waiting to be written.
const BATCH_BYTES: usize = 256 << 20;

impl Editor<'_, '_> {
    /// Writes the images the pages show again, smaller, as `options` say:
    /// without loss (gray, fewer bits, a PNG predictor) and, if asked, with
    /// fewer pixels where they are shown at more dots per inch than wanted,
    /// and as JPEG.
    ///
    /// An image is only changed if that makes it smaller. Soft masks get as
    /// few pixels as their images and are never written as JPEG. Left as
    /// they are: images with a `/Decode` array, a stencil or color key mask,
    /// 16 bits, colors other than gray, RGB or a palette of them (CMYK,
    /// spot colors, Lab), JPEG 2000, JBIG2 and fax images, inline images, and
    /// images the editor changed.
    pub fn optimize_images(&mut self, options: &ImageOptions) -> Result<ImageReport> {
        let limits = self.document.limits();
        let mut report = ImageReport::default();
        let shown = self.shown_images(limits);
        let mut ids: Vec<(ObjectId, (f64, f64), bool)> = Vec::new();
        for (&id, &size) in &shown {
            ids.push((id, size, false));
            if let Ok(Object::Stream(stream)) = self.object(id)
                && let Some(Object::Reference(mask)) = stream.dictionary().get("SMask")
            {
                ids.push((*mask, size, true));
            }
        }
        // A mask shared by images is read once, at the largest size shown.
        let mut seen = HashSet::new();
        ids.retain(|(id, _, _)| seen.insert(*id));

        let mut batch: Vec<(ObjectId, Dictionary, Input)> = Vec::new();
        let mut bytes = 0;
        for (index, &(id, size, mask)) in ids.iter().enumerate() {
            if let Some((dictionary, input)) = self.image_input(id, size, mask, options, limits)? {
                bytes += input.pixels.data.len();
                batch.push((id, dictionary, input));
            }
            if bytes > BATCH_BYTES || index + 1 == ids.len() {
                self.write_images(std::mem::take(&mut batch), options, &mut report);
                bytes = 0;
            }
        }
        Ok(report)
    }

    // The images the pages show, by object, with the largest width and height
    // they are shown at, in points.
    fn shown_images(&mut self, limits: Limits) -> BTreeMap<ObjectId, (f64, f64)> {
        let pages: Vec<_> = self
            .pages
            .iter()
            .filter_map(|slot| slot.source.and_then(|s| self.document.page(s)).cloned())
            .collect();
        let mut interpreter = Interpreter::new(limits);
        let mut shown: BTreeMap<ObjectId, (f64, f64)> = BTreeMap::new();
        for page in pages {
            if page.is_damaged() {
                continue;
            }
            let content = interpreter.run_page(self.document.resolver(), &page);
            for placed in content.images {
                if let ImageSource::XObject { id, .. } = placed.source {
                    let m = placed.matrix;
                    let size = (m.a.hypot(m.b), m.c.hypot(m.d));
                    let entry = shown.entry(id).or_insert((0.0, 0.0));
                    *entry = (entry.0.max(size.0), entry.1.max(size.1));
                }
            }
        }
        shown
    }

    // Image `id` read for optimizing, with its dictionary, or `None` if it is
    // one to leave as it is.
    fn image_input(
        &mut self,
        id: ObjectId,
        shown: (f64, f64),
        mask: bool,
        options: &ImageOptions,
        limits: Limits,
    ) -> Result<Option<(Dictionary, Input)>> {
        if self.edits.contains_key(&id) {
            return Ok(None);
        }
        let Ok(Object::Stream(stream)) = self.object(id) else {
            return Ok(None);
        };
        let dictionary = stream.dictionary().clone();
        let integer = |key: &str| dictionary.get(key).and_then(Object::as_integer);
        let is_image = dictionary
            .get("Subtype")
            .and_then(Object::as_name)
            .is_some_and(|subtype| subtype.as_bytes() == b"Image");
        let (Some(width), Some(height), Some(bits)) = (
            integer("Width").and_then(|w| u32::try_from(w).ok()),
            integer("Height").and_then(|h| u32::try_from(h).ok()),
            integer("BitsPerComponent").and_then(|b| u8::try_from(b).ok()),
        ) else {
            return Ok(None);
        };
        let pixels_count = width as usize * height as usize;
        if !is_image
            || width == 0
            || height == 0
            || pixels_count.saturating_mul(3) > limits.max_decoded_length
            || dictionary.get("ImageMask").and_then(Object::as_bool) == Some(true)
            || ["Mask", "Decode", "Matte", "Alternates", "OPI"]
                .iter()
                .any(|key| dictionary.contains_key(key))
            || !matches!(bits, 1 | 2 | 4 | 8)
        {
            return Ok(None);
        }

        // Its colors: gray, RGB, or a palette of them.
        let Some(entry) = dictionary.get("ColorSpace").cloned() else {
            return Ok(None);
        };
        let resolved = match &entry {
            Object::Reference(reference) => self.object(*reference)?,
            other => other.clone(),
        };
        let Some(colors) = read_color_space(self.document.resolver(), &entry) else {
            return Ok(None);
        };
        let color_space = match &colors {
            ColorSpace::Gray | ColorSpace::Rgb => entry.clone(),
            ColorSpace::Indexed { base, .. }
                if matches!(**base, ColorSpace::Gray | ColorSpace::Rgb) =>
            {
                match resolved.as_array().and_then(|array| array.get(1)) {
                    Some(base) => base.clone(),
                    None => return Ok(None),
                }
            }
            _ => return Ok(None),
        };
        if mask && !matches!(colors, ColorSpace::Gray) {
            return Ok(None);
        }
        let may_be_gray =
            matches!(&resolved, Object::Name(name) if name.as_bytes() == b"DeviceRGB");

        let Ok(raw) = self.stream_data(id) else {
            return Ok(None);
        };
        let Ok((decoded, encoding)) = decode_image_data(&dictionary, &raw, 0, limits) else {
            return Ok(None);
        };
        if !complete(&decoded.diagnostics) {
            return Ok(None);
        }
        let (gray, data, lossy) = match encoding {
            None => {
                let description = ImageDescription {
                    width,
                    height,
                    bits_per_component: bits,
                    color_space: Some(resolved),
                    image_mask: false,
                    decode: None,
                    interpolate: false,
                };
                let Some((color, data)) = pixels(&description, Some(&colors), &decoded.data) else {
                    return Ok(None);
                };
                let gray = match color {
                    PngColor::Gray => true,
                    PngColor::Rgb => false,
                    _ => return Ok(None),
                };
                (gray, data, false)
            }
            Some(encoding) if encoding.filter == ImageFilter::Dct && bits == 8 => {
                // A JPEG only changes if it gets fewer pixels or a quality is
                // asked for: don't decode it otherwise.
                let over = options.max_dpi.is_some_and(|dpi| {
                    let shown_dpi =
                        (f64::from(width) * 72.0 / shown.0).min(f64::from(height) * 72.0 / shown.1);
                    shown_dpi > dpi
                });
                if mask || (!over && options.jpeg_quality.is_none()) {
                    return Ok(None);
                }
                let transform = encoding
                    .parameters
                    .as_ref()
                    .and_then(|p| p.get("ColorTransform"))
                    .and_then(Object::as_integer)
                    .map(|t| t != 0);
                let Ok(image) = decode_jpeg(&decoded.data, transform, 0, limits) else {
                    return Ok(None);
                };
                let gray = match image.components {
                    1 => true,
                    3 => false,
                    _ => return Ok(None),
                };
                if (image.width, image.height) != (width as usize, height as usize)
                    || !image.diagnostics.is_empty()
                {
                    return Ok(None);
                }
                (gray, image.data, true)
            }
            Some(_) => return Ok(None),
        };
        let pixels = Pixels {
            width: width as usize,
            height: height as usize,
            gray,
            data,
        };
        Ok(Some((
            dictionary,
            Input {
                pixels,
                length: raw.len(),
                lossy,
                mask,
                may_be_gray,
                color_space,
                shown: Some(shown),
            },
        )))
    }

    // Writes the images of `batch` again, worked out on every core, and
    // counts them in `report`. Images that won't get smaller aren't
    // compressed again when the document is saved.
    fn write_images(
        &mut self,
        batch: Vec<(ObjectId, Dictionary, Input)>,
        options: &ImageOptions,
        report: &mut ImageReport,
    ) {
        let results = parallel_map(&batch, |(_, _, input)| optimize(input, options));
        for ((id, mut dictionary, input), output) in batch.into_iter().zip(results) {
            let Some(output) = output else {
                if !input.lossy {
                    self.finished.insert(id);
                }
                continue;
            };
            report.images += 1;
            report.downsampled += usize::from(output.downsampled);
            report.jpeg += usize::from(output.jpeg);
            report.bytes_before += input.length;
            report.bytes_after += output.data.len();
            apply(&mut dictionary, &output.entries);
            self.set_stream(id, dictionary, output.data);
            self.finished.insert(id);
        }
    }
}
