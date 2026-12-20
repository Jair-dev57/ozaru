//! Writing PDF files: objects as PDF syntax, whole documents and incremental
//! updates (ISO 32000-2, sections 7.3 and 7.5).

mod annotation;
mod canvas;
mod cjk;
mod clean;
mod compress;
mod editor;
mod encrypt;
mod file;
mod font;
mod forms;
mod image;
mod images_pdf;
mod linearize;
mod newfield;
mod optimize;
mod redact;
mod sanitize;
mod serialize;
mod shaping;
mod sign;
mod textbox;

pub use annotation::{
    AnnotationChanges, AnnotationFilter, AnnotationShape, LinkTarget, MarkupKind, NewAnnotation,
};
pub use canvas::{
    Canvas, LineCap, LineJoin, cjk_resource, embedded_placeholder, font_resource, state_resource,
    text_width,
};
pub use cjk::CjkFont;
pub use clean::{CleanReport, CleanedContent, UsedNames, clean_content};
pub use compress::{SaveOptions, SaveReport};
pub(crate) use editor::parallel_map;
pub use editor::{Editor, FlattenReport, FontReport, NewAttachment, PageLabel, TagChanges};
pub use encrypt::{Algorithm, Encrypter, Encryption, RANDOM_BYTES};
pub use file::{FileWriter, Layout};
pub use font::{EmbeddedFont, ShapedGlyph};
pub use forms::fill_field;
pub use image::{EmbeddedImage, image_resource};
pub use images_pdf::{ImagesToPdf, Orientation, PageSize, exif_orientation, images_to_pdf};
pub use newfield::{NewButton, NewField, NewFieldKind};
pub use optimize::{ImageOptions, ImageReport};
pub use redact::{GraphicsMode, ImageMode, RedactArea, RedactOptions, RedactReport};
pub use sanitize::{SanitizeOptions, SanitizeReport};
pub use serialize::{write_dictionary, write_indirect, write_object};
pub use sign::{
    SignError, SignatureOptions, Signer, Stamper, TimestampOptions, add_validation_data,
    sign_document, sign_document_stamped, timestamp_document,
};
pub use textbox::{Align, RichItem, RichLine, TextLine, wrap, wrap_rich};
