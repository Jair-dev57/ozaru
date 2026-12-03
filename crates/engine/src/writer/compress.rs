//! Saving a document smaller: the options of
//! [`Editor::save_with_options`](super::Editor::save_with_options) and what
//! they did.
//!
//! Nothing a page shows changes: streams are compressed again without loss,
//! and objects merged only when they are the same, byte for byte.

/// How a document is written by
/// [`Editor::save_with_options`](super::Editor::save_with_options). The
/// default writes it as [`Editor::save`](super::Editor::save) does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SaveOptions {
    /// Whether objects other than streams are packed into compressed object
    /// streams, with a cross-reference stream (PDF 1.5). `None` writes the
    /// file as the original was.
    pub object_streams: Option<bool>,
    /// Streams without a filter are compressed with Flate, when that makes them
    /// smaller. XMP metadata stays as it is, readable by programs that don't
    /// read PDF, as the standard recommends.
    pub compress: bool,
    /// Streams compressed with the filters for text (Flate, LZW, run length,
    /// ASCII hex and ASCII base-85) are compressed again with Flate, and those
    /// filters are taken off images in JPEG, JPEG 2000, JBIG2 or fax, when that
    /// makes them smaller. A stream whose data is damaged is left as it is.
    pub recompress: bool,
    /// Objects and streams that are the same, byte for byte, are written once,
    /// and every reference points at that one. Pages, annotations, form
    /// fields and other objects that have a place of their own in the
    /// document are never merged.
    pub merge_duplicates: bool,
    /// The file is linearized, for fast web view (ISO 32000-2, Annex F):
    /// the first page comes first, so a reader can show it before the rest
    /// has arrived. Objects aren't packed into object streams then, and the
    /// cross-reference table is classic. Not with encryption.
    pub linearize: bool,
}

impl SaveOptions {
    /// Every option on: the smallest file these options can make.
    pub fn smallest() -> Self {
        Self {
            object_streams: Some(true),
            compress: true,
            recompress: true,
            merge_duplicates: true,
            linearize: false,
        }
    }
}

/// What [`Editor::save_with_options`](super::Editor::save_with_options) did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SaveReport {
    /// Streams without a filter that were compressed.
    pub compressed: usize,
    /// Compressed streams made smaller.
    pub recompressed: usize,
    /// Objects and streams left out because another one is the same.
    pub merged: usize,
    /// The file was written linearized: asked for, without encryption, and
    /// with pages to put first.
    pub linearized: bool,
}
