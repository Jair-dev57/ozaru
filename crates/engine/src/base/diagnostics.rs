use std::fmt;

/// A recoverable problem: the engine worked around it and kept going.
///
/// Unlike an [`Error`](super::Error), a diagnostic doesn't stop the operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    kind: DiagnosticKind,
    offset: usize,
}

impl Diagnostic {
    pub fn new(kind: DiagnosticKind, offset: usize) -> Self {
        Self { kind, offset }
    }

    pub fn kind(&self) -> DiagnosticKind {
        self.kind
    }

    /// Position in the input, in bytes from the start, where the problem was found.
    pub fn offset(&self) -> usize {
        self.offset
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.kind, self.offset)
    }
}

/// What the engine worked around. New kinds are added as the engine grows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DiagnosticKind {
    /// A dictionary has the same key more than once. The last value is kept.
    DuplicateDictionaryKey,
    /// An indirect object has no `endobj`. The object is read anyway.
    MissingEndobj,
    /// A stream has no `/Length`. Its data ends at `endstream`.
    MissingStreamLength,
    /// A stream's `/Length` isn't a valid integer, or doesn't end where
    /// `endstream` is. The data ends at `endstream`.
    WrongStreamLength,
    /// A stream's `/Length` is a reference that wasn't resolved: it was parsed
    /// without a resolver, or the reference doesn't lead to an integer. The data
    /// ends at `endstream`.
    UnresolvedStreamLength,
    /// The `stream` keyword is followed by a lone carriage return instead of
    /// CR LF or LF.
    StreamLineEndIsCarriageReturn,
    /// The `stream` keyword isn't followed by an end of line. The data starts right
    /// after it.
    MissingStreamLineEnd,
    /// The file doesn't end with `%%EOF` after the `startxref` offset.
    MissingEndOfFileMarker,
    /// A cross-reference entry isn't exactly 20 bytes: 10 digits, a space, 5
    /// digits, a space, `n` or `f` and a two-byte end of line. It is read anyway,
    /// and only the first one in a table is reported.
    NonStandardXrefEntry,
    /// A cross-reference subsection has fewer entries than its header says. The
    /// ones present are kept.
    XrefSubsectionTooShort,
    /// A cross-reference table lists the same object number twice. The first
    /// entry is kept.
    DuplicateXrefEntry,
    /// Flate data is cut short, damaged or has a wrong checksum. The data decoded
    /// before the problem is kept.
    DamagedFlateData,
    /// Flate data has no zlib header. It is decoded as raw deflate data.
    MissingZlibHeader,
    /// The last row of predicted data is shorter than the others. It is decoded
    /// as far as it goes.
    IncompletePredictorRow,
    /// A cross-reference stream has less data than its `/Index` needs. The
    /// complete entries are kept.
    XrefStreamTooShort,
    /// A cross-reference stream has an entry of an unknown type. It is ignored,
    /// as the standard says, and only the first one in a stream is reported.
    UnknownXrefEntryType,
    /// A `/Prev` points back at a cross-reference section already read. The chain
    /// stops there.
    XrefLoop,
    /// An older cross-reference section, reached through `/Prev` or `/XRefStm`,
    /// can't be read. The entries of the newer sections are kept.
    BrokenXrefSection,
    /// An object stream's header lists fewer objects than `/N`. The ones listed
    /// are kept.
    ObjectStreamHeaderTooShort,
    /// A reference has another generation than the cross-reference entry of its
    /// object. As the standard says, it resolves to null.
    GenerationMismatch,
    /// An object isn't at the index its cross-reference entry gives in its object
    /// stream. It was found by its number.
    WrongObjectStreamIndex,
    /// The cross-reference data can't be read, so it was rebuilt by scanning the
    /// file for objects. Reported where the original data failed.
    XrefRebuilt,
    /// An object isn't where the cross-reference data says, but scanning the file
    /// found it elsewhere. Reported at the offset that was wrong.
    ObjectRelocated,
    /// Filter data has no end marker: `>` or `~>` in ASCIIHex and ASCII85 data,
    /// 128 in RunLength data or code 257 in LZW data. It is decoded to its end.
    MissingEndOfDataMarker,
    /// Filter data ends in the middle of a run. The bytes it has are kept.
    TruncatedFilterData,
    /// AES-encrypted data isn't a whole number of 16-byte blocks after its
    /// initialization vector, or its padding is wrong. It is decrypted as far as
    /// it goes.
    DamagedEncryptedData,
    /// The catalog has no `/Type /Catalog`, or another type, but has `/Pages`. It
    /// is used as the catalog.
    MissingCatalogType,
    /// The trailer's `/Root` is missing or isn't a usable catalog, so another
    /// object of type `/Catalog` was used. Reported at that object.
    CatalogFound,
    /// No catalog has a usable `/Pages`, so the root of the page tree was found
    /// among the objects: one of `/Type /Pages` without `/Parent`. Reported at
    /// that object.
    PageTreeFound,
    /// A node of the page tree appears again inside itself, or a page appears
    /// twice. The repeated one is skipped.
    PageTreeCycle,
    /// A kid of the page tree is null, isn't a dictionary, or is neither a page
    /// nor a node with `/Kids`. It is skipped.
    InvalidPageTreeNode,
    /// A kid of the page tree exists but can't be read. It is kept as a damaged
    /// page.
    DamagedPage,
    /// The `/Count` of the root of the page tree isn't the number of pages found.
    /// The pages found are used.
    WrongPageCount,
    /// Neither a page nor its ancestors have `/MediaBox`. US Letter is used.
    MissingMediaBox,
    /// A page's `/MediaBox` or `/CropBox` isn't four numbers, or has no area,
    /// inside the media box for the crop box. The default is used: US Letter or
    /// the media box.
    InvalidPageBox,
    /// A page's `/Rotate` isn't a multiple of 90. The page isn't rotated.
    InvalidRotation,
    /// A page's `/Resources` isn't a dictionary. The page has no resources.
    InvalidResources,
    /// The root of the page tree is destroyed, so the pages were rebuilt from the
    /// page objects of the file, in the order they appear in it.
    PageTreeRebuilt,
    /// The trailer's `/Info` isn't a dictionary. The document has no information
    /// dictionary.
    InvalidInfo,
    /// The file is encrypted and locked, so the strings of its information
    /// dictionary can't be decrypted. It isn't read.
    LockedInfo,
    /// A font's `/Encoding`, or the `/BaseEncoding` of its encoding dictionary,
    /// isn't a name or a dictionary. The font's built-in encoding is used.
    InvalidEncoding,
    /// A font's `/Encoding` or `/BaseEncoding` names an encoding that isn't
    /// known. The font's built-in encoding is used.
    UnknownEncoding,
    /// A font's `/Differences` isn't an array, or has items that aren't codes
    /// or names, names before the first code or codes outside 0 to 255. Those
    /// items are skipped.
    InvalidDifferences,
    /// A font's `/ToUnicode` isn't a stream, or its data can't be decoded. The
    /// font is read without it.
    InvalidToUnicode,
    /// A CMap has entries that can't be read, such as codes longer than four
    /// bytes or ranges that end before they start, or its syntax breaks. Those
    /// entries, or the rest of the CMap, are skipped.
    DamagedCMap,
    /// A font's `/Subtype` is missing or isn't a known kind of font. It is read
    /// as a Type 1 font.
    UnknownFontType,
    /// A simple font's `/Widths` isn't an array of numbers starting at a valid
    /// `/FirstChar`, or goes past code 255. Invalid widths are 0, and if the
    /// array can't be used, every code has the `/MissingWidth`.
    InvalidWidths,
    /// A Type 3 font's `/FontMatrix` is missing or isn't six numbers that scale
    /// the widths. The default matrix, `[0.001 0 0 0.001 0 0]`, is used.
    InvalidFontMatrix,
    /// A composite font's `/Encoding` is missing, isn't a CMap name or stream,
    /// or its CMaps use each other too deeply. `Identity-H` is used.
    InvalidCMap,
    /// A composite font's `/Encoding` names a predefined CMap that the engine
    /// doesn't have. Only `Identity-H`, `Identity-V` and the Unicode CMaps are
    /// known. `Identity-H` is used.
    UnsupportedCMap,
    /// A composite font's `/DescendantFonts` doesn't lead to a CIDFont, or its
    /// `/Subtype` is unknown. The font is read with the default widths, or as
    /// a TrueType CIDFont.
    InvalidDescendantFont,
    /// A CIDFont's `/W` or `/W2` isn't an array of CIDs and widths in the two
    /// forms the standard allows. The widths before the first invalid item
    /// are kept.
    InvalidCidWidths,
    /// Content stream syntax can't be read: a broken token, a `]` or `>>`
    /// without its start, an operator inside an array or dictionary, or an
    /// array or dictionary cut short. It is skipped, and the operation it was
    /// in loses it.
    DamagedContent,
    /// A content stream ends with operands that no operator uses. They are
    /// dropped.
    MissingOperator,
    /// An inline image has no `ID` before its data, or no `EI` after it. Its
    /// data runs to the end of the content stream, or it has none.
    UnterminatedInlineImage,
    /// An operator isn't in the standard, outside a `BX`/`EX` section. It is
    /// ignored.
    UnknownOperator,
    /// An operator has too few operands, or operands of the wrong type. It is
    /// ignored. Extra operands before the right ones are ignored silently.
    InvalidOperands,
    /// `Q` with no state saved by `q`. The current state is kept.
    UnbalancedRestore,
    /// More graphics states are saved with `q` than the engine keeps, 1024.
    /// The save is ignored, and so is the `Q` that matches it.
    TooManySavedStates,
    /// `BT` inside a text object, or `ET` outside one. `BT` starts a new text
    /// object; `ET` is ignored.
    UnbalancedTextObject,
    /// Text is positioned or shown outside `BT` and `ET`. It is placed anyway,
    /// as readers do. Only the first time is reported.
    TextOutsideTextObject,
    /// `Tf` names a font that isn't in the resources or can't be read, or text
    /// is shown with no font set. The text isn't shown.
    MissingFont,
    /// An operator names a resource, like a graphics state or an XObject,
    /// that isn't in the resources or isn't of the right kind. It is ignored.
    MissingResource,
    /// A page's `/Contents` isn't a stream or an array of streams, or one of
    /// its streams can't be decoded. What can't be read is skipped.
    InvalidContents,
    /// The file is encrypted and locked, so the content of a page can't be
    /// decrypted. It isn't read.
    LockedContent,
    /// A page runs more operations and glyphs than
    /// `Limits::max_content_operations`. It stops there.
    ContentLimitReached,
    /// A form XObject paints itself, directly or through other forms. It
    /// isn't painted again.
    XObjectCycle,
    /// Form XObjects are painted inside each other more than 32 levels deep.
    /// The deeper ones aren't painted.
    XObjectTooDeep,
    /// A form XObject's `/Matrix` isn't six numbers or its `/Resources` isn't
    /// a dictionary, and the defaults are used, or its stream can't be
    /// decoded, and it isn't painted.
    InvalidForm,
    /// `EMC` without a sequence to close, or a content stream that ends with
    /// sequences open. The `EMC` is ignored, and the sequences are closed at
    /// the end of their stream.
    UnbalancedMarkedContent,
    /// A segment of JBIG2 data is cut short, damaged or of a kind not read
    /// yet. The regions that could be decoded are kept.
    DamagedJbig2Data,
    /// JPEG data is cut short or damaged. What could be decoded is kept, and
    /// the rest of the image is gray.
    DamagedJpegData,
}

impl fmt::Display for DiagnosticKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateDictionaryKey => {
                f.write_str("repeated dictionary key, the last value is kept")
            }
            Self::MissingEndobj => f.write_str("missing endobj, the object is read anyway"),
            Self::MissingStreamLength => {
                f.write_str("stream has no length, its data ends at endstream")
            }
            Self::WrongStreamLength => {
                f.write_str("stream length is wrong, its data ends at endstream")
            }
            Self::UnresolvedStreamLength => {
                f.write_str("stream length is a reference, its data ends at endstream")
            }
            Self::StreamLineEndIsCarriageReturn => {
                f.write_str("stream keyword is followed by a lone carriage return")
            }
            Self::MissingStreamLineEnd => {
                f.write_str("stream keyword is not followed by an end of line")
            }
            Self::MissingEndOfFileMarker => f.write_str("missing %%EOF after startxref"),
            Self::NonStandardXrefEntry => {
                f.write_str("cross-reference entry is not 20 bytes, it is read anyway")
            }
            Self::XrefSubsectionTooShort => {
                f.write_str("cross-reference subsection has fewer entries than stated")
            }
            Self::DuplicateXrefEntry => {
                f.write_str("repeated cross-reference entry, the first one is kept")
            }
            Self::DamagedFlateData => {
                f.write_str("Flate data is damaged, the data before the damage is kept")
            }
            Self::MissingZlibHeader => {
                f.write_str("Flate data has no zlib header, it is read as raw deflate")
            }
            Self::IncompletePredictorRow => {
                f.write_str("last predictor row is incomplete, it is decoded as far as it goes")
            }
            Self::XrefStreamTooShort => {
                f.write_str("cross-reference stream has fewer entries than its index")
            }
            Self::UnknownXrefEntryType => {
                f.write_str("cross-reference stream entry of unknown type, it is ignored")
            }
            Self::XrefLoop => {
                f.write_str("cross-reference sections point at each other, the chain stops")
            }
            Self::BrokenXrefSection => {
                f.write_str("older cross-reference section is broken, newer entries are kept")
            }
            Self::ObjectStreamHeaderTooShort => {
                f.write_str("object stream lists fewer objects than stated")
            }
            Self::GenerationMismatch => {
                f.write_str("reference generation doesn't match, it resolves to null")
            }
            Self::WrongObjectStreamIndex => {
                f.write_str("object is not at its index in the object stream, found by number")
            }
            Self::XrefRebuilt => {
                f.write_str("cross-reference data is broken, it was rebuilt by scanning the file")
            }
            Self::ObjectRelocated => {
                f.write_str("object is not where the cross-reference data says, found by scanning")
            }
            Self::MissingEndOfDataMarker => {
                f.write_str("filter data has no end marker, it is decoded to its end")
            }
            Self::TruncatedFilterData => {
                f.write_str("filter data ends in the middle of a run, the bytes it has are kept")
            }
            Self::DamagedEncryptedData => {
                f.write_str("encrypted data is damaged, it is decrypted as far as it goes")
            }
            Self::MissingCatalogType => {
                f.write_str("catalog has no /Type /Catalog, it is used because it has /Pages")
            }
            Self::CatalogFound => {
                f.write_str("trailer has no usable /Root, another catalog object was used")
            }
            Self::PageTreeFound => {
                f.write_str("no catalog has usable /Pages, the root of the page tree was found")
            }
            Self::PageTreeCycle => {
                f.write_str("page tree node or page repeated, the repetition is skipped")
            }
            Self::InvalidPageTreeNode => {
                f.write_str("page tree kid is not a page or a node, it is skipped")
            }
            Self::DamagedPage => {
                f.write_str("page tree kid can't be read, it is kept as a damaged page")
            }
            Self::WrongPageCount => {
                f.write_str("page tree /Count is wrong, the pages found are used")
            }
            Self::MissingMediaBox => f.write_str("page has no /MediaBox, US Letter is used"),
            Self::InvalidPageBox => f.write_str("page box is invalid, the default is used"),
            Self::InvalidRotation => {
                f.write_str("page /Rotate is not a multiple of 90, the page isn't rotated")
            }
            Self::InvalidResources => {
                f.write_str("page /Resources is not a dictionary, it has no resources")
            }
            Self::PageTreeRebuilt => {
                f.write_str("page tree root is destroyed, the pages were rebuilt from the file")
            }
            Self::InvalidInfo => f.write_str("trailer /Info is not a dictionary, it is ignored"),
            Self::DamagedJbig2Data => {
                f.write_str("JBIG2 data is damaged, the regions that could be decoded are kept")
            }
            Self::DamagedJpegData => {
                f.write_str("JPEG data is damaged, what could be decoded is kept")
            }
            Self::LockedInfo => {
                f.write_str("the file is locked, its information dictionary isn't read")
            }
            Self::InvalidEncoding => {
                f.write_str("font /Encoding is invalid, the font's built-in encoding is used")
            }
            Self::UnknownEncoding => {
                f.write_str("font encoding is unknown, the font's built-in encoding is used")
            }
            Self::InvalidDifferences => {
                f.write_str("font /Differences has invalid items, they are skipped")
            }
            Self::InvalidToUnicode => {
                f.write_str("font /ToUnicode is not a usable stream, it is ignored")
            }
            Self::DamagedCMap => {
                f.write_str("CMap has entries that can't be read, they are skipped")
            }
            Self::UnknownFontType => {
                f.write_str("font /Subtype is missing or unknown, it is read as Type 1")
            }
            Self::InvalidWidths => {
                f.write_str("font /Widths is invalid, the missing width is used where needed")
            }
            Self::InvalidFontMatrix => {
                f.write_str("Type 3 font /FontMatrix is invalid, the default is used")
            }
            Self::InvalidCMap => {
                f.write_str("composite font /Encoding can't be used, Identity-H is used")
            }
            Self::UnsupportedCMap => {
                f.write_str("composite font CMap isn't supported, Identity-H is used")
            }
            Self::InvalidDescendantFont => {
                f.write_str("composite font has no valid CIDFont, the defaults are used")
            }
            Self::InvalidCidWidths => {
                f.write_str("CIDFont /W or /W2 is invalid, the widths after the error are skipped")
            }
            Self::DamagedContent => {
                f.write_str("content stream syntax can't be read, it is skipped")
            }
            Self::MissingOperator => {
                f.write_str("content stream ends with operands and no operator, they are dropped")
            }
            Self::UnterminatedInlineImage => {
                f.write_str("inline image has no ID or EI, its data is guessed")
            }
            Self::UnknownOperator => f.write_str("unknown content operator, it is ignored"),
            Self::InvalidOperands => {
                f.write_str("content operator has invalid operands, it is ignored")
            }
            Self::UnbalancedRestore => f.write_str("Q without q, the state is kept"),
            Self::TooManySavedStates => {
                f.write_str("too many graphics states saved, the save is ignored")
            }
            Self::UnbalancedTextObject => f.write_str("BT inside a text object or ET outside one"),
            Self::TextOutsideTextObject => {
                f.write_str("text outside BT and ET, it is placed anyway")
            }
            Self::MissingFont => f.write_str("font missing or unreadable, its text isn't shown"),
            Self::MissingResource => {
                f.write_str("resource missing or of the wrong kind, it is ignored")
            }
            Self::InvalidContents => {
                f.write_str("page /Contents can't be read, what can't be read is skipped")
            }
            Self::LockedContent => {
                f.write_str("the file is locked, the content of the page isn't read")
            }
            Self::ContentLimitReached => {
                f.write_str("page runs too many operations, it stops there")
            }
            Self::XObjectCycle => f.write_str("form XObject paints itself, it isn't painted again"),
            Self::XObjectTooDeep => {
                f.write_str("form XObjects nested too deeply, the deeper ones aren't painted")
            }
            Self::UnbalancedMarkedContent => {
                f.write_str("marked content is not balanced, it is closed at the end of its stream")
            }
            Self::InvalidForm => {
                f.write_str("form XObject is invalid, its defaults are used or it isn't painted")
            }
        }
    }
}

/// The diagnostics collected during an operation.
///
/// It keeps at most `capacity` of them, so a hostile file can't fill the memory
/// with warnings. The rest are only counted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostics {
    items: Vec<Diagnostic>,
    capacity: usize,
    dropped: usize,
}

impl Diagnostics {
    pub fn new(capacity: usize) -> Self {
        Self {
            items: Vec::new(),
            capacity,
            dropped: 0,
        }
    }

    pub fn push(&mut self, kind: DiagnosticKind, offset: usize) {
        if self.items.len() < self.capacity {
            self.items.push(Diagnostic::new(kind, offset));
        } else {
            self.dropped += 1;
        }
    }

    /// Adds the diagnostics of `other` after these, keeping the capacity. Those of
    /// `other` that weren't kept are counted as dropped here too.
    pub fn append(&mut self, other: &Diagnostics) {
        for diagnostic in other.iter() {
            self.push(diagnostic.kind(), diagnostic.offset());
        }
        self.dropped += other.dropped;
    }

    /// Number of diagnostics kept.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `true` if nothing was reported, not even diagnostics that weren't kept.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.dropped == 0
    }

    /// Number of diagnostics that were reported after the capacity was reached.
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    pub fn iter(&self) -> impl Iterator<Item = &Diagnostic> {
        self.items.iter()
    }
}
