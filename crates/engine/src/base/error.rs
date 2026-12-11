use std::fmt;

use super::Limit;

/// The result of an engine operation that can fail.
pub type Result<T> = std::result::Result<T, Error>;

/// An error that stops an operation, with the byte offset where it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    offset: usize,
}

impl Error {
    pub fn new(kind: ErrorKind, offset: usize) -> Self {
        Self { kind, offset }
    }

    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// Position in the input, in bytes from the start, where the error was found.
    pub fn offset(&self) -> usize {
        self.offset
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.kind, self.offset)
    }
}

impl std::error::Error for Error {}

/// What went wrong. New kinds are added as the engine grows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The input ended in the middle of an object.
    UnexpectedEnd,
    /// A byte that can't start a token here, such as a lone `)` or `>`.
    UnexpectedByte(u8),
    /// Text that starts like a number but isn't one, such as `1.2.3` or `1e5`.
    InvalidNumber,
    /// An integer too large to store.
    NumberOutOfRange,
    /// A character that isn't a hexadecimal digit inside `<...>`.
    InvalidHexString,
    /// A token that can't appear here, such as an unknown keyword or a `]` with no
    /// matching `[`.
    UnexpectedToken,
    /// A dictionary key that isn't a name.
    InvalidDictionaryKey,
    /// A dictionary key with no value before `>>`.
    MissingDictionaryValue,
    /// A reference whose object number or generation is out of range.
    InvalidReference,
    /// An indirect object that doesn't start with `n g obj`.
    InvalidObjectHeader,
    /// A stream with no `endstream` after its data.
    MissingEndstream,
    /// No `startxref` keyword near the end of the file.
    MissingStartxref,
    /// The value after `startxref` isn't an offset inside the file.
    InvalidStartxref,
    /// There is no `xref` keyword where the cross-reference table should start.
    NotAnXrefTable,
    /// A cross-reference subsection header isn't two integers, `first count`, or
    /// numbers objects past the largest object number.
    InvalidXrefSubsection,
    /// A cross-reference entry isn't `offset generation n` or `... f`.
    InvalidXrefEntry,
    /// A cross-reference table isn't followed by `trailer`.
    MissingTrailer,
    /// The `trailer` keyword isn't followed by a dictionary.
    InvalidTrailer,
    /// Flate-compressed data that can't be decompressed at all.
    InvalidFlateData,
    /// `/ASCIIHexDecode` data with a character that isn't a hexadecimal digit,
    /// whitespace or `>`.
    InvalidAsciiHexData,
    /// `/ASCII85Decode` data with a character outside `!` to `u`, a `z` inside a
    /// group, a group worth more than four bytes, a `~` without `>`, or a last
    /// group of one character.
    InvalidAscii85Data,
    /// `/LZWDecode` data with a code that isn't in the table yet.
    InvalidLzwData,
    /// A security handler, version or revision of encryption the engine can't
    /// decrypt yet.
    UnsupportedEncryption,
    /// An `/Encrypt` dictionary with a missing or impossible entry.
    InvalidEncryption,
    /// Encrypted data can't be read without the user password, or with an
    /// encryption the engine doesn't support.
    PasswordRequired,
    /// An object read as a stream is something else.
    NotAStream,
    /// An image whose size, bits per component or color space can't be used.
    InvalidImage,
    /// A `/DecodeParms` entry with the wrong type or an impossible value.
    InvalidDecodeParameters,
    /// A row of PNG-predicted data starts with an unknown filter type.
    InvalidPredictorData,
    /// A stream filter the engine can't decode yet.
    UnsupportedFilter,
    /// The indirect object at a cross-reference offset isn't a stream of type
    /// `/XRef`.
    NotAnXrefStream,
    /// A cross-reference stream's `/W`, `/Index` or `/Size` is missing or invalid.
    InvalidXrefStream,
    /// A stream that should hold compressed objects isn't of type `/ObjStm`.
    NotAnObjectStream,
    /// An object stream's `/N`, `/First` or header is invalid, or an object is
    /// asked for that it doesn't have.
    InvalidObjectStream,
    /// The object found isn't the one the cross-reference data says: another
    /// number or generation at the offset, or not in the object stream.
    ObjectMismatch,
    /// An object depends on itself, such as an object stream listed as stored
    /// inside itself.
    ReferenceCycle,
    /// A file being repaired has no `n g obj` header at all.
    NoObjectsFound,
    /// The file has no usable catalog: the trailer's `/Root` isn't a dictionary
    /// with `/Pages`, and no object of type `/Catalog` with `/Pages` was found.
    MissingCatalog,
    /// The catalog's `/Pages` doesn't lead to a dictionary, so the page tree can't
    /// be read.
    InvalidPageTree,
    /// The input is larger or deeper than a configured limit allows.
    LimitExceeded(Limit),
    /// JBIG2 data has no page information, so there is no page to decode.
    InvalidJbig2Data,
    /// JPEG data has no frame, or its frame or tables are invalid, so there is
    /// no image to decode.
    InvalidJpegData,
    /// JPEG 2000 data has no codestream, or its headers are invalid, so there
    /// is no image to decode.
    InvalidJpxData,
    /// The scale of a rendered page isn't a positive number.
    InvalidScale,
    /// A function is of an unknown type, lacks an entry its type needs, or
    /// its entries don't agree.
    InvalidFunction,
    /// A page number past the last page was asked for.
    PageNotFound,
    /// A page rotation that isn't a multiple of 90 degrees was asked for.
    InvalidRotation,
    /// A value that a form field can't hold: text for a check box, a state it
    /// doesn't have, an option the list lacks, or more text than it allows.
    InvalidFieldValue,
    /// Bookmarks whose levels don't start at 1, or go more than one level
    /// deeper than the bookmark before.
    InvalidOutline,
    /// Page labels whose first range doesn't start at the first page, that
    /// aren't in order, that go past the last page, or that number from less
    /// than 1.
    InvalidPageLabels,
    /// A page box or size with no width or height, or that isn't a number.
    InvalidBox,
    /// A file to attach with no name.
    InvalidAttachment,
    /// Deleting pages would leave the document with none.
    NoPagesLeft,
    /// A number given to draw with isn't finite.
    NonFiniteNumber,
    /// A character to draw that the font doesn't have.
    UnsupportedCharacter,
    /// A font file to draw with that isn't a TrueType font with outlines.
    UnsupportedFont,
    /// A font whose license doesn't let it be embedded in a document.
    FontNotEmbeddable,
    /// A picture to draw that isn't a JPEG or PNG file the engine can embed.
    UnsupportedImage,
    /// A page whose content is too complex to be sure everything under a
    /// redaction was found.
    RedactionIncomplete,
    /// A form field to add whose name is empty, has dots, or is in the form
    /// already, or that has no options or buttons to show.
    InvalidField,
    /// Encryption was asked for without enough random bytes to make its keys.
    NotEnoughRandom,
    /// An incremental update of an encrypted file was asked for: its new
    /// objects would have to be encrypted, which the engine doesn't do yet.
    EncryptedUpdate,
    /// An incremental update of a file whose cross-reference data is damaged
    /// was asked for: the update couldn't point back at it.
    DamagedUpdate,
    /// An object to edit as an element of the tags isn't one.
    NotATag,
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEnd => f.write_str("unexpected end of input"),
            Self::UnexpectedByte(byte) => write!(f, "unexpected byte 0x{byte:02X}"),
            Self::InvalidNumber => f.write_str("invalid number"),
            Self::NumberOutOfRange => f.write_str("number out of range"),
            Self::InvalidHexString => f.write_str("invalid hexadecimal string"),
            Self::UnexpectedToken => f.write_str("unexpected token"),
            Self::InvalidDictionaryKey => f.write_str("dictionary key is not a name"),
            Self::MissingDictionaryValue => f.write_str("dictionary key has no value"),
            Self::InvalidReference => f.write_str("invalid reference"),
            Self::InvalidObjectHeader => f.write_str("invalid object header"),
            Self::MissingEndstream => f.write_str("missing endstream"),
            Self::MissingStartxref => f.write_str("missing startxref"),
            Self::InvalidStartxref => f.write_str("invalid startxref offset"),
            Self::NotAnXrefTable => f.write_str("not a cross-reference table"),
            Self::InvalidXrefSubsection => f.write_str("invalid cross-reference subsection"),
            Self::InvalidXrefEntry => f.write_str("invalid cross-reference entry"),
            Self::MissingTrailer => f.write_str("missing trailer"),
            Self::InvalidTrailer => f.write_str("trailer is not a dictionary"),
            Self::InvalidFlateData => f.write_str("invalid Flate data"),
            Self::InvalidAsciiHexData => f.write_str("invalid ASCIIHex data"),
            Self::InvalidAscii85Data => f.write_str("invalid ASCII85 data"),
            Self::InvalidLzwData => f.write_str("invalid LZW data"),
            Self::UnsupportedEncryption => f.write_str("unsupported encryption"),
            Self::InvalidEncryption => f.write_str("invalid encryption dictionary"),
            Self::PasswordRequired => f.write_str("the file needs a password"),
            Self::NotAStream => f.write_str("not a stream"),
            Self::InvalidImage => f.write_str("invalid image"),
            Self::InvalidDecodeParameters => f.write_str("invalid decode parameters"),
            Self::InvalidPredictorData => f.write_str("invalid predictor data"),
            Self::UnsupportedFilter => f.write_str("unsupported stream filter"),
            Self::NotAnXrefStream => f.write_str("not a cross-reference stream"),
            Self::InvalidXrefStream => f.write_str("invalid cross-reference stream"),
            Self::NotAnObjectStream => f.write_str("not an object stream"),
            Self::InvalidObjectStream => f.write_str("invalid object stream"),
            Self::ObjectMismatch => f.write_str("object is not the one expected"),
            Self::ReferenceCycle => f.write_str("reference cycle"),
            Self::NoObjectsFound => f.write_str("no objects found"),
            Self::MissingCatalog => f.write_str("missing document catalog"),
            Self::InvalidPageTree => f.write_str("invalid page tree"),
            Self::LimitExceeded(limit) => write!(f, "{limit} limit exceeded"),
            Self::InvalidFunction => f.write_str("invalid function"),
            Self::InvalidJbig2Data => f.write_str("invalid JBIG2 data"),
            Self::InvalidJpegData => f.write_str("invalid JPEG data"),
            Self::InvalidJpxData => f.write_str("invalid JPEG 2000 data"),
            Self::InvalidScale => f.write_str("the scale must be a positive number"),
            Self::PageNotFound => f.write_str("no such page"),
            Self::InvalidRotation => f.write_str("rotation is not a multiple of 90 degrees"),
            Self::InvalidOutline => f.write_str(
                "bookmark levels must start at 1 and go at most one level deeper at a time",
            ),
            Self::InvalidPageLabels => f.write_str(
                "page labels must start at the first page, be in order, stay inside the \
                 document and number from 1 or more",
            ),
            Self::InvalidBox => f.write_str("the box or size needs a positive width and height"),
            Self::InvalidAttachment => f.write_str("an attachment needs a name"),
            Self::NoPagesLeft => f.write_str("a document needs at least one page"),
            Self::NonFiniteNumber => f.write_str("a number to draw with isn't finite"),
            Self::UnsupportedCharacter => f.write_str("the font doesn't have that character"),
            Self::UnsupportedFont => {
                f.write_str("the font file isn't a TrueType font with outlines")
            }
            Self::InvalidField => f.write_str(
                "the field needs a name without dots that the form doesn't have, and its options or buttons",
            ),
            Self::RedactionIncomplete => f.write_str(
                "the page is too complex to redact: not everything under the area could be checked",
            ),
            Self::UnsupportedImage => {
                f.write_str("the picture isn't a JPEG or PNG file that can be embedded")
            }
            Self::FontNotEmbeddable => {
                f.write_str("the font's license doesn't let it be embedded or subset")
            }
            Self::NotEnoughRandom => f.write_str("not enough random bytes to encrypt"),
            Self::InvalidFieldValue => f.write_str("the field can't hold that value"),
            Self::EncryptedUpdate => {
                f.write_str("an encrypted file can't be updated incrementally")
            }
            Self::DamagedUpdate => f.write_str(
                "a file with damaged cross-reference data can't be updated incrementally",
            ),
            Self::NotATag => f.write_str("the object isn't an element of the tags"),
        }
    }
}
