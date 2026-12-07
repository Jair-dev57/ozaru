use std::fmt;

/// Upper bounds that protect the engine from hostile or broken PDFs.
///
/// The defaults are generous enough for real documents and small enough to stop
/// a file from exhausting memory or the stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// How deeply arrays and dictionaries can be nested inside each other. Values
    /// above [`Limits::MAX_DEPTH`] are treated as `MAX_DEPTH`.
    pub max_depth: usize,
    /// Maximum length of a string, in bytes.
    pub max_string_length: usize,
    /// Maximum length of a name, in bytes.
    pub max_name_length: usize,
    /// Maximum number of items in an array.
    pub max_array_length: usize,
    /// Maximum number of entries in a dictionary.
    pub max_dictionary_length: usize,
    /// Maximum size of decoded stream data, in bytes. It stops a small compressed
    /// stream from expanding to gigabytes.
    pub max_decoded_length: usize,
    /// Maximum number of cross-reference sections followed through `/Prev`, one
    /// per incremental update.
    pub max_xref_sections: usize,
    /// How many references can be resolved inside each other, such as an object
    /// in an object stream whose `/Length` is in another object stream.
    pub max_resolve_depth: usize,
    /// Maximum number of pages in the page tree.
    pub max_pages: usize,
    /// Maximum number of diagnostics kept for one operation. Later ones are only
    /// counted.
    pub max_diagnostics: usize,
    /// Maximum number of operations and glyphs run for one page, counting
    /// those of the forms it paints each time they are painted. It stops a
    /// small file from painting the same form millions of times.
    pub max_content_operations: usize,
    /// Maximum number of pixels of an image of a document. A few kilobytes can
    /// hold billions of pixels, each of which takes up to four bytes once read.
    pub max_image_pixels: usize,
    /// Maximum number of bytes that the streams of a document can decode to
    /// beyond a hundred times their size, all together, counting each time one
    /// is decoded. Real content and fonts grow far less, so only data made to
    /// grow is stopped.
    pub max_expansion: usize,
}

impl Limits {
    /// The deepest nesting allowed, whatever `max_depth` says.
    ///
    /// Dropping, cloning, comparing or printing an object visits its nested objects
    /// recursively, so a deeper object could overflow the stack. 1000 levels were
    /// measured to work with a 1 MiB stack, the smallest common default.
    pub const MAX_DEPTH: usize = 1_000;

    /// The nesting depth actually allowed: `max_depth`, capped at `MAX_DEPTH`.
    pub fn depth(&self) -> usize {
        self.max_depth.min(Self::MAX_DEPTH)
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_depth: 256,
            max_string_length: 64 * 1024 * 1024,
            max_name_length: 64 * 1024,
            max_array_length: 1_000_000,
            max_dictionary_length: 100_000,
            max_decoded_length: 256 * 1024 * 1024,
            max_xref_sections: 1_000,
            max_resolve_depth: 32,
            max_pages: 1_000_000,
            max_diagnostics: 1_000,
            max_content_operations: 10_000_000,
            // An A0 sheet at 300 dots an inch, or a letter at 1200.
            max_image_pixels: 150_000_000,
            max_expansion: 1 << 30,
        }
    }
}

/// Identifies one of the [`Limits`], to report which one was exceeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Depth,
    StringLength,
    NameLength,
    ArrayLength,
    DictionaryLength,
    DecodedLength,
    XrefSections,
    ResolveDepth,
    Pages,
    ImagePixels,
    Expansion,
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Depth => "nesting depth",
            Self::StringLength => "string length",
            Self::NameLength => "name length",
            Self::ArrayLength => "array length",
            Self::DictionaryLength => "dictionary length",
            Self::DecodedLength => "decoded stream length",
            Self::XrefSections => "cross-reference sections",
            Self::ResolveDepth => "reference resolution depth",
            Self::Pages => "page count",
            Self::ImagePixels => "image pixels",
            Self::Expansion => "expansion of compressed data",
        })
    }
}
