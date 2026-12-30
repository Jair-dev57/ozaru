# OZARU ENGINE: architecture and roadmap

Status: phases 1 to 14 are implemented in `crates/engine`. See
[Progress](#progress).

OZARU ENGINE is ozaru's own PDF engine, written in Rust and independent of other PDF
engines. This document defines its architecture, the order in which it is built,
and how it replaced `pdf_oxide` without breaking the published library. The
audit of version 0.1 that started it is in the history of the repository.

## 1. Technical principles

| Principle | How it applies |
|---|---|
| **Rust processes, Python exposes** | The engine doesn't know about Python. The PyO3 layer only converts types, errors and warnings. |
| **No third-party PDF engines** | No `pdf_oxide`, `lopdf`, MuPDF or PDFium inside `ozaru-engine`. |
| **Helper crates only with a reason** | Compression, cryptography and TrueType font reading are allowed. Each one is approved in writing in this document. |
| **No `unsafe`** | `#![forbid(unsafe_code)]` across the whole engine. |
| **No global state** | No mutable `static` and no `thread_local!`, so one failure can't affect other reads. This is the lesson from problem P2 in the audit of version 0.1. |
| **`Send + Sync` types** | A `Document` can be shared between threads, so the Python layer no longer needs a thread per call. |
| **Untrusted input** | Every PDF is treated as hostile, with limits on depth, size and number of objects. |
| **Errors versus diagnostics** | An error stops the operation. A diagnostic describes a recoverable problem, such as an unreadable page or a repaired xref, and the engine keeps going. |
| **A panic is a bug** | Fuzzing must find zero panics. The Python layer keeps `catch_unwind` as a last line of defense. |
| **Nothing incomplete is presented as finished** | A feature is exposed in Python only when its phase meets its completion criteria. |

## 2. Repository layout

A Cargo workspace. The current crate stays the Python package, so `pyproject.toml`
and CI change as little as possible.

```text
ozaru/
├── Cargo.toml                  workspace + `ozaru` crate (PyO3 bindings)
├── src/lib.rs                  Python layer
├── crates/
│   └── engine/
│       ├── Cargo.toml          no dependency on pyo3
│       ├── src/
│       │   ├── lib.rs
│       │   ├── base/           errors, diagnostics and limits
│       │   ├── syntax/         lexer, tokens, objects, parser
│       │   ├── xref/           tables, streams, incremental updates, repair
│       │   ├── filters/        Flate, LZW, ASCII85, ASCIIHex, RunLength, predictors
│       │   ├── security/       Standard Security Handler
│       │   ├── document/       catalog, page tree, resources, Info
│       │   ├── fonts/          encodings, CMaps, ToUnicode, embedded fonts
│       │   ├── content/        operators and content interpreter
│       │   ├── text/           glyphs, lines, blocks, reading order
│       │   ├── image/          phase 10
│       │   ├── layout/         phase 9
│       │   └── writer/         phase 11
│       ├── tests/              integration tests with reference PDFs
│       │   └── corpus/         generated reference PDFs, their MANIFEST and the
│       │                       page counts of other readers
│       ├── benches/            benchmarks
│       └── fuzz/               cargo-fuzz targets
```

The corpus is in the engine's tests rather than at the root, because the root
crate packages every file at the root into the `ozaru` source distribution.

While the Python layer doesn't depend on `ozaru-engine`, the engine **isn't
included in the wheels**, so nothing changes for users.

## 3. Components

| Module | Responsibility | Depends on |
|---|---|---|
| `base` | Shared base: errors with positions, diagnostics (capped by `Limits::max_diagnostics`) and limits. It isn't called `core` because that is the name of Rust's own core library. | — |
| `syntax` | Bytes to tokens, and tokens to objects (`Object`) | base |
| `xref` | Find and resolve indirect objects | `syntax`, `filters` |
| `filters` | Decode stream contents | base |
| `security` | Decrypt strings and streams | `syntax`, RustCrypto |
| `document` | Catalog, inheritable page attributes (`Resources`, `MediaBox`, `Rotate`) and Info | `xref` |
| `fonts` | Character codes to Unicode, and glyph widths | `document`, `filters` |
| `content` | Operators, graphics state and text state | `syntax`, `fonts` |
| `text` | Positioned glyphs to characters, words, lines and blocks | `content` |
| `layout` | Columns, reading order and structure | `text` |
| `image` | Images and their decoding | `document`, `filters` |
| `writer` | Serialize and modify documents | `syntax`, `xref` |

### Object model

```rust
pub enum Object {
    Null,
    Boolean(bool),
    Integer(i64),
    Real(f64),
    String(PdfString),        // bytes + whether it was literal or hexadecimal
    Name(Name),               // bytes with #xx escapes already decoded
    Array(Vec<Object>),
    Dictionary(Dictionary),   // keeps insertion order
    Stream(Stream),           // dictionary + range of raw, undecoded bytes
    Reference(ObjectId),      // object number + generation
}
```

- **Strings and names** are stored as bytes. Turning them into text is the job of
  `fonts` and `text`, not the parser.
- **Streams aren't decoded while parsing.** They are decoded on demand.

## 4. Roadmap by phase

The roadmap follows the planned order, with two justified changes:

1. **Phases 3 and 4:** xref streams in PDF 1.5+ are usually compressed with Flate and
   a PNG predictor. So phase 3 includes a minimal Flate and predictor, and phase 4
   completes the filters.
2. **Encryption:** it wasn't in the planned list. It goes in phase 4, because without
   decryption not even a string of an encrypted PDF can be read. User-facing
   passwords and permissions come later.

Each phase ends when its criteria are met and reviewed. The fuzzing time and
similarity figures are proposals: **the project owner decides the final values**.

### Phase 1: PDF parser (syntax)

- **Goal:** turn bytes into direct PDF objects, following ISO 32000-2 §7.2–7.3.
- **Components:** lexer, tokens, objects, direct object parser, errors and limits.
- **Files:** `syntax/{lexer,token,object,parser}.rs` and `base/{error,limits}.rs`.
- **Allowed dependencies:** none.
- **Tests:**
  - Cases from the standard for each object type.
  - Edge cases.
  - Properties: the parser never panics on random bytes.
  - Fuzzing.
- **Done when:** the criteria in section 6 are met.

### Phase 2: Indirect objects and references

- **Goal:** parse `n g obj … endobj`, `n g R` and streams with their `/Length`.
  An indirect `/Length` is recognized, but resolving it needs the xref table, so
  that moves to phase 3. Until then its stream ends at `endstream`, with an
  `UnresolvedStreamLength` diagnostic.
- **Components:** `ObjectId`, diagnostics, `Stream`, `IndirectObject` and the
  indirect object parser. If `/Length` is wrong, the stream is found by searching
  for `endstream`, with a diagnostic.
- **Files:** `syntax/indirect.rs`.
- **Allowed dependencies:** none.
- **Tests:** correct, wrong, indirect and missing `/Length`; objects without
  `endobj`; generations other than 0.
- **Done when:**
  - Every object in the corpus is parsed or gives an error with its position.
  - Fuzzing finds 0 panics.

### Phase 3: Xref and document loading

- **Goal:** open a document and resolve any reference.
- **Components:**
  - `startxref`, classic xref tables and `trailer`.
  - Xref streams (`/W`, `/Index`) and object streams (`ObjStm`).
  - Chains of incremental updates (`/Prev`) and hybrid files (`XRefStm`).
  - Repair: rebuild the xref by scanning for `n g obj`, with a diagnostic.
  - Reference cycle detection.
  - Cache of resolved objects.
- **Files:** `xref/{startxref,table,stream,chain,objstm,repair,resolver}.rs` and
  `filters/{flate,predictor}.rs`, in a minimal version.
- **Allowed dependencies:** `miniz_oxide`, only to inflate Flate data. It's pure Rust
  without `unsafe`, and decompression isn't a PDF engine. (Replaced by the engine's
  own Flate in 0.8.1.)
- **Tests:**
  - PDFs from 1.0 to 2.0, classic tables, xref streams, several incremental updates,
    ObjStm and files with wrong offsets.
  - Reference cycles.
- **Done when:**
  - It opens 100% of the valid corpus.
  - It repairs the damaged-xref cases in the corpus.
  - The object count matches the reference.

### Phase 4: Streams, filters and decryption

- **Goal:** decode every stream needed for text.
- **Components:**
  - Filters: FlateDecode, LZWDecode (with `EarlyChange`), ASCIIHexDecode,
    ASCII85Decode and RunLengthDecode.
  - PNG and TIFF predictors, chained filters and `DecodeParms`.
  - Standard Security Handler R2 to R6, with 40/128-bit RC4 and AES-128/256, and
    an empty user password.
  - Limit on decompressed size, against decompression bombs.
- **Files:** `filters/*.rs` and `security/{standard,rc4,aes}.rs`.
- **Allowed dependencies:**
  - `miniz_oxide`.
  - RustCrypto: `aes`, `cbc`, `md-5`, `sha2` and `rc4`. Cryptography is not
    reimplemented. (Reimplemented in 0.8.1, as `crypto`, once the aim became an
    engine with no dependencies; checked with the vectors of Python's `hashlib`
    and `cryptography`.)
- **Tests:**
  - Test vectors for each filter.
  - Encrypted PDFs for each revision.
  - Decompression bomb: must give an error and not run out of memory.
- **Done when:**
  - It decodes every content stream in the corpus.
  - It decrypts the corpus encrypted with an empty password.
  - The size limit works.

### Phase 5: Catalog and page tree

- **Goal:** list the pages and their properties.
- **Components:**
  - Catalog and `/Pages` tree with attribute inheritance.
  - `MediaBox`, `CropBox` and `Rotate`.
  - Resources and the `Info` dictionary.
  - Protection against cyclic trees.
- **Files:** `document/{catalog,pages,resources,info}.rs`.
- **Allowed dependencies:** none.
- **Tests:** deep, unbalanced and cyclic trees, and trees with a wrong `/Count`.
- **Done when:**
  - `page_count` matches `pdf_oxide` and pypdf on the whole corpus.
  - At this point, the published `page_count` can start using the engine.

### Phase 6: Fonts and Unicode

- **Goal:** map character codes to Unicode and get the glyph widths.
- **Components:**
  - The standard 14 fonts, with their AFM metrics.
  - Type1, TrueType and Type3, and Type0 with CIDFont.
  - Standard, WinAnsi, MacRoman, PDFDoc, Symbol and ZapfDingbats encodings, and
    `/Differences`.
  - Adobe Glyph List.
  - Embedded and predefined CMaps, and ToUnicode.
  - When ToUnicode is missing, the `cmap` table of the embedded font.
- **Files:** `fonts/{encoding,glyphlist,cmap,tounicode,simple,composite,metrics}.rs`
  and `fonts/data/`.
- **Allowed dependencies:** `ttf-parser`, to read the tables of embedded TrueType and
  OpenType fonts. It reads tables and doesn't interpret PDF.
- **Data to check:** the licenses of the Adobe Glyph List, the AFM metrics of the 14
  fonts and Adobe's CMaps. The Adobe Glyph List is BSD-3 (checked in 6.2), and the
  AFM files may be copied and modified if their notices and `MustRead.html` go with
  them and the changes are noted (checked in 6.5).
- **Tests:** each encoding, ToUnicode with `bfchar` and `bfrange`, CID with
  Identity-H, and fonts without ToUnicode.
- **Done when:** the codes of each font in the corpus map like the reference, at the
  percentage set by the project owner.

### Phase 7: Content interpretation

- **Goal:** run content streams.
- **Components:**
  - Graphics state operators (`q`, `Q`, `cm`) and text operators (`BT`, `ET`, `Tf`,
    `Tm`, `Td`, `TD`, `T*`, `Tc`, `Tw`, `Tz`, `TL`, `Ts`, `Tr`).
  - Text-showing operators (`Tj`, `TJ`, `'`, `"`).
  - Form XObjects and marked content (`BDC`, `EMC`, `ActualText`).
  - Unknown operators are ignored, with a diagnostic.
- **Files:** `content/{operators,interpreter,graphics_state,text_state}.rs`, and
  `fonts/font.rs` for one type over simple and composite fonts.
- **Allowed dependencies:** none.
- **Tests:** each operator, nested and recursive XObjects, and truncated content.
- **Done when:** every glyph in the corpus has its position, font and size.

### Phase 8: Text extraction

- **Goal:** plain text equivalent to what ozaru publishes today.
- **Components:**
  - Glyphs to characters.
  - Inferred spaces, from gaps and `TJ` adjustments.
  - Line breaks and basic line ordering.
  - Pages separated by `\f`, as today.
- **Files:** `text/{glyph,word,line,extract}.rs`.
- **Allowed dependencies:** `unicode-normalization` if needed for ligatures, with a
  reason.
- **Tests:**
  - Comparison with `pdf_oxide`, pypdf and PyMuPDF on the corpus, after normalizing
    whitespace.
  - The documentation examples must give the same output.
- **Done when:** it meets the migration criteria in section 5.

### Phase 9: Coordinates, blocks and layout

- **Goal:** give access to the structure of the text.
- **Components:**
  - Characters with their bounding boxes.
  - Lines, blocks and columns.
  - Multi-column reading order.
  - RTL, with `unicode-bidi` if needed.
  - Vertical writing.
- **Files:** `text/{bbox,block}.rs` and `layout/*.rs`.
- **Allowed dependencies:** `unicode-bidi`, with a reason.
- **Tests:** two-column documents, simple tables, Arabic and Hebrew, and vertical CJK.
- **Done when:** coordinates match PyMuPDF's within a tolerance, and the order is
  correct on the layout corpus.

### Phase 10: Images and metadata

- **Goal:** extract images and metadata.
- **Components:**
  - Image XObjects and inline images.
  - Basic color spaces.
  - DCT (JPEG) and CCITT.
  - XMP and Info.
- **Allowed dependencies:** a JPEG decoder such as `zune-jpeg`, and a separate
  evaluation of JPX and JBIG2 because of their complexity and risk.
- **Done when:** the images in the corpus match the reference pixel for pixel, for
  the supported formats.

### Phase 11: Document manipulation

- **Goal:** create and modify documents.
- **Components:**
  - Object serializer.
  - Writing xrefs and incremental updates.
  - Merging, splitting and rotating pages.
- **Tests:**
  - Read, write and read again without losing information.
  - Validation with external tools, in tests only.
- **Done when:** the documents it produces open without errors in the reference
  readers.

### Phase 12: Rendering

Planned on 2026-11-14, when phase 11 closed. The old phase 12 was split in
two: rendering here, and forms, annotations and security in phase 13.

- **Goal:** render pages to images, and close the gaps of phase 10.
- **Everything of the engine's own:** the rasterizer, the JPEG decoder, the
  JBIG2 decoder and the readers of glyph outlines are written for the engine,
  with no new dependency, even if it takes longer. That was the project
  owner's choice over `tiny-skia` and `zune-jpeg`.
- **Steps and releases:**

| Release | Steps | For users |
|---|---|---|
| 0.6.0 | 12.1 Functions: sampled, exponential, stitching and PostScript calculator (ISO 32000-2, section 7.10). | `extract_images` gives images in `/Separation` and `/DeviceN` as PNG. |
| 0.6.1 | 12.2 A JBIG2 decoder: generic regions, symbol dictionaries, text regions, refinement, and MMR with the CCITT decoder. | JBIG2 scans as PNG. |
| 0.6.2 | 12.3 A JPEG decoder: baseline and progressive, Huffman, CMYK and YCCK. | JPEG images in CMYK, and with masks, as PNG. Done: libjpeg's pixels within 3 levels on 19 files and on the user's PDFs, 140 ms for 3000 by 2000 (libjpeg-turbo takes 44 ms, with SIMD), a `jpeg` fuzz target. A JPEG is decoded only if it has a mask, is one, or has four components; any other is still given byte for byte. |
| 0.6.3 | 12.4 A rasterizer: paths, fills with both rules, strokes with joins, caps and dashes, clipping and anti-aliasing. 12.5 Text: outlines of TrueType, CFF and Type 1 glyphs, Type 3 glyphs, and substitutes for the standard 14 fonts. | `render_page`: a page as a PNG image. Done: the rasterizer is within 76 of 255 per pixel of cairo's on 22 shapes; pages are within 0.5 of 255 per sample of MuPDF's on most of 20 pages of the corpus, and identical for JBIG2; Liberation and DejaVu subsets as data (490 KB), the only part not written for the engine. |
| 0.6.4 | 12.6 Shadings (types 1 to 3), tiling patterns, transparency (soft masks, groups, blend modes). Done: pages with transparency and patterns are within 1 of 255 per sample of MuPDF's; mesh shadings, text clips and annotation appearances move to 0.6.5 or phase 13. | Pages look as in other readers. |
| 0.6.5 | 12.7 Speed, comparison with MuPDF pixel by pixel, and the review. Done: see the review below. | `render_page` as fast as PyMuPDF's, `/Interpolate` and text as a clip. |

- **Done when:** the pages of the corpus render close to MuPDF's, within a
  tolerance per pixel, and no input makes the rasterizer panic or take
  unbounded time or memory.

### Phase 13: Forms, annotations and security

- **Goal:** read annotations and forms, draw their appearances, fill forms
  and save, and save with a user password and permissions.
- **Components:**
  - Annotations: `/Annots` of each page, their subtype, rectangle, contents,
    author, dates, colors, links (URI, page destinations) and flags.
  - Appearances: the `/AP /N` stream of each annotation, placed by its `/Rect`
    and `/Matrix` (ISO 32000-2, 12.5.5), drawn by `render_page` through the
    form XObject machinery that already exists; hidden and no-view flags honored.
  - Interactive forms: the `/AcroForm` field tree with inherited `/FT`, `/V`,
    `/Ff`, `/Opt`, full names, kinds (text, checkbox, radio, combo, list,
    push button, signature as read-only).
  - Filling: set values, regenerate the appearance of text and choice fields
    from `/DA` (own layout with the fonts already available), check boxes and
    radios by their `/AP /N` states, `/NeedAppearances`, then save (full or
    incremental).
  - Encryption when saving: AES-256 revision 6 (and AES-128 as an option),
    user and owner passwords, permission bits.
- **Steps, as versions (phase 13 stops at 0.7.3):**

| Version | Step |
|---|---|
| 0.7.0 | 13.1 Annotations: read them (`annotations`), with links, and draw their appearances in `render_page` (`annotations=True`). |
| 0.7.1 | 13.2 Forms: read the fields and values (`form_fields`), fill them with appearances of text and choices, checks and radios (`fill_form`). |
| 0.7.2 | 13.3 Encryption when saving: `encrypt` with passwords and permissions. |
| 0.7.3 | 13.4 Review, fuzz targets, comparison with pypdf and MuPDF, docs. |

- **Done when:** the annotations and fields of the corpus read as pypdf and
  MuPDF read them, filled forms open with the values visible in MuPDF, files
  saved with a password open with pypdf and MuPDF only with it, and no input
  makes any of it panic or take unbounded time or memory.
- Every step is explained to the user before it is coded.

### Phases 14 and 15: Own everything, speed, and the rest of the libraries

Proposed on 2026-11-20, after phase 13. The goal before 1.0.0 is that nobody
needs PyMuPDF, pypdf or the like next to ozaru, and that the engine depends on
nothing but the Python binding (`pyo3`).

**Phase 14 (0.8.x): tidy, own, faster.**

| Version | Step |
|---|---|
| 0.8.0 | 14.1 Organization: the engine's folder is `crates/engine`; dead code, duplicated test data and files that don't belong to a public repository go; conventional files (security policy, code of conduct, issue and pull request templates, sponsor link); a new README with the logo, `uv` first, and a speed table; updated docs. |
| 0.8.1 | 14.2 Own Flate (inflate and deflate, replacing `miniz_oxide`) and own cryptography (MD5, RC4, SHA-2, AES, CBC, replacing `md-5`, `rc4`, `sha2`, `aes`, `cbc`), checked against vectors from Python's `zlib`, `hashlib` and `cryptography` and against the corpus. Done: `filters::{inflate, deflate_zlib}` (compression within a fifth of zlib's size at every level, as fast as `miniz_oxide`'s except for noise at level 1) and `crypto`; the engine has two dependencies left. |
| 0.8.2 | 14.3 Own TrueType `cmap` and `post` tables (replacing `ttf-parser`) and own Unicode Bidirectional Algorithm (replacing `unicode-bidi`, with tables generated from the Unicode Character Database). Done: the engine has no dependencies; the algorithm passes the 91,707 cases of `BidiCharacterTest.txt`. |
| 0.8.3 | 14.4 Speed: profile opening, text, images and rendering on large files; benchmarks against PyMuPDF and pypdf in the README. Done: text extraction about 1.6 times faster (the interpreter looked up the text of each glyph again and cloned the paint state of each), and tables and bars made by `crates/engine/benches/compare_libraries.py`. |
| 0.8.4 | 14.5 Review of the phase: see below. |

**Phase 15 (0.9.x): what PyMuPDF, pypdf and the others have that ozaru doesn't, and an API that
is easy to use.** Each item is a version of its own, with tests against those libraries:

- Easier to use: reading from bytes, file-like objects and URLs, not only files on disk; an
  optional `Document` object that opens the file once (`pdf[0].text`, `pdf[2].render()`,
  `pdf.form["name"] = "Ana"`, `pdf.save()`) next to the one-line functions; `uvx ozaru text
  file.pdf` and the other commands from the terminal with nothing installed; pages shown as
  images in Jupyter.
- Bookmarks (outlines), page labels, named destinations and embedded files: read and write.
- Writing metadata and XMP; cropping, resizing and deleting pages, blank pages.
- Text: search with boxes, spans with font, size and color (pdfminer); tables as rows of cells
  (pdfplumber); PDF to clean Markdown with the page of each part, for language models.
- Drawing on pages: text, images, shapes, watermarks and stamps; embedding fonts.
- Creating and editing annotations (links, notes, highlights), redaction, flattening forms and
  creating form fields; safe removal of private metadata; comparing two PDFs.

Versions of phase 15, as they are done:

| Version | Step |
|---|---|
| 0.9.0 | Every function reads a PDF from a path, bytes, a file object or a URL. |
| 0.9.1 | `ozaru.open` and `Document`/`Page`: a PDF opened once, with what is read kept (the first read of a page reads the whole document: reading one page alone is for later). |
| 0.9.2 | The `ozaru` command (`uvx ozaru text file.pdf`), and the package as a folder with the native module inside. |
| 0.9.3 | Bookmarks, page labels, named destinations and attached files, read (engine: `document::navigation`, fuzzed), checked against MuPDF on a file made by pypdf. Writing them goes with metadata in 0.9.4. |
| 0.9.4 | Writing: metadata (information dictionary and XMP), bookmarks, page labels, attachments, crop, delete pages and blank pages (engine: `writer::Editor`, fuzzed), read back by MuPDF, pypdf and Poppler. |
| 0.9.5 | Text for analysis: search with boxes, spans with font, size and color, tables (from lines and from text), Markdown for language models (engine: `text::{analysis,tables,markdown}`, fuzzed); spans, search and tables checked against MuPDF and pdfplumber. Left for later: tables in other ways (merged cells that don't line up), Markdown for columns and footnotes. |

## The road to 1.0.0

Agreed with the user on 2026-11-25: the versions go step by step and have no ceiling (0.50 is fine);
what matters is covering the most, not everything at once. **1.0.0 is the version where everything
below is done, without replacing ReportLab, PDFKit or WeasyPrint (creating documents from scratch,
HTML and CSS to PDF) and without OCR**, which come after 1.0.0 (1.x or 2.0.0), staged so they can
grow later. Claude says when everything for 1.0.0 is done; the user decides to publish it.

The checklist, from the user's list of what a PDF library does. Done is what 0.11.4 has.

| # | Area | For 1.0.0 | State |
|---|---|---|---|
| 1 | Reading and extraction | Text in reading order, words, lines, blocks, boxes, fonts, images, metadata | Done (0.12.3: `extract_lines` with font and size) |
| 2 | Manipulating documents | Merge, split, reorder, rotate, delete, crop, insert and replace pages (also from another PDF), watermarks | Missing: insert and replace pages (watermarks done in 0.10.0) |
| 3 | Generation | Only what the rest needs: drawing text, images and shapes on a page, embedded fonts, images to PDF. **Not** documents with a layout of their own (tables, flowing text, page breaks): that is ReportLab, after 1.0.0 | Done, images to PDF in 0.13.0: text in standard fonts and fonts of your own, images, shapes, opacity (0.10.x) |
| 4 | Conversion | PDF to images (PNG; other image formats), images to PDF. HTML to PDF is after 1.0.0; other formats are out of scope | PDF to PNG, JPEG, BMP, PNM and TIFF done (0.13.2); images (JPEG, PNG) to PDF done in 0.13.0, BMP, GIF and TIFF in 0.13.1 |
| 5 | Analysis | Tables, columns, rows, headings, forms and fields, blocks and regions | Done (0.12.3: `extract_headings` and `extract_regions`) |
| 6 | OCR | After 1.0.0 | Not started |
| 7 | Editing and annotations | Highlight, underline, notes, links, drawing, annotations edited, real redaction, flatten forms, create form fields | Done (0.11.x); what redaction and flattening leave for block 3 is in the review |
| 8 | Security | Passwords, permissions, AES-256 and AES-128 and RC4 written, digital signatures (read, verify, sign), safety against malicious files | Missing: time stamps and revocation |
| 9 | Optimizing and repairing | Compress, optimize images, drop unused objects, repair, validate integrity, sanitize | Repair and dropping done; the rest missing |
| 10 | Standards and accessibility | XMP, tags and structure tree read and written, PDF/UA and PDF/A checked | XMP done; the rest missing |

Order of the work. Each block is several versions, one finished and tested feature each, and
the numbers follow the rule of the last digit up to 5:

1. **Drawing on pages** (done: 0.10.0 canvas, standard fonts, shapes, text, opacity and watermarks; 0.10.1 fonts of your own with embedded subsets; 0.10.2 images; the base of watermarks, annotations, redaction and flattening): a builder
   of page content, embedded fonts (TrueType subsets), text, images and shapes drawn on existing
   pages; watermarks and stamps.
2. **Annotations and redaction** (done: 0.11.0 marks on text, 0.11.1 notes, links, shapes, ink and text boxes with delete and update, 0.11.2 real redaction, 0.11.3 form fields and flattening, 0.11.4 review): creating and editing highlights, underlines, notes, links and
   drawings; real redaction (the content under it is removed, not covered); flattening forms; creating
   form fields.
3. **Pages and documents**: inserting and replacing pages, also from another PDF; sanitizing (private
   metadata, scripts, attachments); comparing two PDFs; a function of lines, headings and regions (done: 0.12.0 insert, replace and move pages,
   0.12.1 sanitize, 0.12.2 compare, 0.12.3 lines, headings and regions).
4. **Images and conversion** (0.13.x): 0.13.0 images (JPEG, PNG) to PDF with paper sizes, margins and the Exif
   turn (done); 0.13.1 more input formats: BMP, GIF and multi-page TIFF (done); 0.13.2 pages to other image formats
   (JPEG with an own encoder, BMP, PNM, TIFF), regions of a page, gray, transparency, many pages at once (done); 0.13.3 JPEG 2000
   (the decoder, for rendering and `extract_images`) (done); 0.13.4 mesh shadings (types 4 to 7) (done); 0.13.5 review (done), with the speed of the image decoders (JPEG 2000 in parallel, a faster EBCOT and wavelet) measured
   against OpenJPEG, Pillow and PyMuPDF.
5. **Optimizing and validating** (0.14.x): recompressing, optimizing images, subsetting fonts, cleaning content
   streams, linearized files, the save options PyMuPDF has (`garbage`, `clean`, `deflate`, `linear`), and
   validating the integrity of a file with a report. Agreed 2026-12-03: 0.14.0 `compress` (object streams,
   Flate and Flate again, duplicates merged) (done); 0.14.1 cleaning content streams and unused resources (done); 0.14.2
   optimizing images (lower resolution, JPEG again, gray, duplicates) (done); 0.14.3 subsetting embedded fonts (done); 0.14.4
   linearized files (done); 0.14.5 `validate` with a report of integrity, and the review (done). Built without
   pushing, then pushed one version at a time.
6. **Security** (0.15.x): 0.15.0 first (done), an audit of the whole API against hostile input: strings are paths only and
   downloading takes an explicit call (no fetching of URLs a user typed: SSRF), memory reserved from what a file claims
   checked in every reader, a budget of decoded bytes per document, limits of time and memory that a server can set
   (the base of a mode for untrusted files), outputs never placed by names inside a PDF, longer fuzzing, and a
   `SECURITY.md` that says what is protected; then RC4 and AES-128 written (0.15.1, done: MuPDF, pypdf and qpdf open the files); reading (0.15.2, done: own ASN.1, certificates and signed data, tested on files signed by pyHanko and OpenSSL), validating (0.15.3, done: own RSA and ECDSA checked against OpenSSL, certificate chains to the caller's trusted ones, time stamps; revocation left for 0.15.5) and then making digital signatures (0.15.4, done: own
   key files, RSA and ECDSA signing, CMS, incremental signature fields, PAdES and certification, checked by pyHanko,
   OpenSSL and Poppler; then time stamps, validation data, revocation and the review of the block, 0.15.5, done).
7. **Standards and structure** (0.16.x): optional content (layers: 0.16.0, done), reading the structure tree and
   tags (0.16.1, done), editing them (0.16.2, done), PDF/A checks (0.16.3, done), PDF/UA checks (0.16.4, done), and converting to PDF/A
   with the review of the block (0.16.5, done).
8. **Extraction parity** (0.17.x), what PyMuPDF gives that ozaru doesn't: the vector graphics of a page
   (`get_drawings`, 0.17.0, done), the text as structured data (dict, JSON, HTML, XML; 0.17.1, done) with the characters, quads (0.17.1) and the text
   trace (0.17.2, done), the placement of every image (0.17.3, done), the fonts of a file and their extraction (0.17.4, done), and the text under a selection (0.17.2, done); the review of the block (0.17.5, done).
9. **Writing text and drawing** (0.18.x): text in a box with wrapping and alignment, text in a rectangle that fits,
   a `Shape` builder of paths, the built-in fonts of Asian scripts, kerning and ligatures, replacing text in place
   and redaction that writes a replacement, and rich text.
10. **Comparison reports** (0.19.x). Build on 0.12.2 with one bookmarked PDF of paired previews, using
    the existing renderer and drawing API on clean paper. Keep source actions and attachments out of the report.
11. **Sensitive data and verified redaction** (0.20.0). Detection reuses search character
    boxes, includes hidden layers and uses bounded masks without backtracking. Bulk removal scans and rewrites one snapshot.
    Only coalesce boxes with equal vertical bounds on the same page. Verification reopens the saved
    output and checks extracted page text and supported properties. Residual matches take precedence over
    gaps. Reusing the detectors cannot rule out systematic misses. Overlay auditing
    checks earlier glyph bounds against solid fills in a single painting pass with a
    per-page comparison limit. It reports geometry only. Reports combine the two checks on one snapshot.
    JSON preserves locations and gaps. The PDF summarizes affected pages on clean paper.
    Both identify the snapshot by SHA-256 and replace custom rule names with ordinal aliases.

    **Detector follow-up.** Separate a dotted IPv4 host from a following port while
    preserving IPv6 literals with embedded IPv4. Trim trailing periods within the bounded
    email and IP scans. Skip a recognized card span when scanning for phone numbers,
    including when only the phone rule is selected. Check both page and property matches.
    Reopen edited PDFs and independently check the extracted text for the original value
    and the surrounding punctuation.

    **Block review.** All three readers recovered the covered email from the synthetic one-page
    sample and none extracted it from the generated report. Median open and extract time from
    memory (five batches of 20, local Linux) was 0.625 ms for OZARU debug, 1.015 ms for PyMuPDF
    2.2 and 0.840 ms for pypdf 7.3.1. This measures only extraction on one file. The combined
    workflow adds geometry checks, explicit gaps and reports. Wider release-build benchmarks
    remain pending. Image pixels, attachment contents and past revisions still need separate
    inspection. Revision history is proposed for 0.21.x.
12. **Low level and the rest of the document**: reading and changing objects by number, the boxes of a
    page (media, crop, trim, art, bleed) and scaling and transforming pages, copying pages with their bookmarks
    and forms (the gaps of `merge` and `split`), page transitions and the remaining document functions of PyMuPDF
    and pypdf.
13. **Closing** (as many versions as it takes): a function-by-function gap analysis against PyMuPDF and
    pypdf with the missing ones built, the API reviewed and frozen, the documentation complete, the speed tables
    updated, and the review of every phase; then 1.0.0.

The version of each block: 0.12.x pages and documents, 0.13.x images, 0.14.x optimizing, 0.15.x security,
0.16.x standards, 0.17.x extraction, 0.18.x writing text, 0.19.x comparison reports, then the remaining blocks before 1.0.0. The aim of
the whole road is that nobody needs PyMuPDF or pypdf next to ozaru, and that ozaru does things they don't: each
block's review lists what they do that ozaru doesn't, what ozaru does that they don't, and the new blocks are added
as that list shows them (agreed 2026-12-01: the road is not closed at 0.17.x, and blocks are included little by
little until ozaru matches and passes PyMuPDF).

If one piece turns out to be too big for 1.0.0 (signatures and PDF/A are the candidates), Claude says
so and the user decides whether it goes to 1.x.

**After 1.0.0, staged:**

- **Creating PDFs by code (ReportLab, PDFKit)**: `create_pdf` with headings, paragraphs, tables,
  images, shapes, links, bookmarks, several pages and embedded fonts; text and images to PDF with a
  layout.
- **HTML and CSS to PDF (WeasyPrint)**, built on the creation above, by stages: headings, paragraphs,
  lists, tables and images with basic CSS first, then more CSS, each stage compared with WeasyPrint.
  It needs text layout across lines and pages and the shaping of complex scripts (Arabic, Indic).
- **OCR**: scanned documents, text in images, PDFs with selectable text made from them, orientation
  and zones of text. It needs a recognizer of its own (the engine has no dependencies), which is the
  largest piece of all; it goes last.
- **The engine in the browser (pdf.js)**: with no dependencies and no unsafe code, it can be compiled
  to WebAssembly, so the same code runs from Python, the terminal and JavaScript.

### Phase 14 review

Checked against the aim of phase 14: an engine with no dependencies, tidy, and as fast as the
libraries it is compared with.

| Criterion | Result |
|---|---|
| The engine depends on nothing | Met: `crates/engine/Cargo.toml` has an empty `[dependencies]`, and the lock file lists `ozaru-engine` with none. Only the Python binding depends on `pyo3`. The eight crates it had (`miniz_oxide`, `aes`, `cbc`, `md-5`, `rc4`, `sha2`, `ttf-parser` and `unicode-bidi`) were replaced by 3,000 lines of its own. |
| What replaced them is right | Met against authorities outside the repository: Flate against Python's `zlib` (streams made by it are inflated, and the engine's output is read by it, in the Python tests), the ciphers and hashes against `hashlib` and `cryptography`, the Bidirectional Algorithm against the 91,707 cases of `BidiCharacterTest.txt`, and the fonts and text against the whole corpus, which didn't change. |
| The repository is tidy | Met: the engine is in `crates/engine`, examples and an audit nobody used are gone, the READMEs say what is there, and there are a security policy, a code of conduct and templates. |
| Speed is measured and the README tells it as it is | Met: `benches/compare_libraries.py` makes its own files and prints the tables, `speed_chart.py` draws the bars. ozaru is faster than PyMuPDF at text (1.3 to 1.5 times), words and drawing pages (1.2 to 2 times), and about 8 times faster than pypdf. |

What was built, and how it was checked:

- **Flate** (14.2): inflate with lookup tables and deflate with hash chains, lazy matching and dynamic Huffman codes; compression within a fifth of zlib's size at every level, and as fast as `miniz_oxide` except for noise at level 1, which is made faster by looking less where nothing matches (files of photographs up to 15 % larger).
- **Cryptography** (14.2): MD5, RC4, SHA-256, SHA-384, SHA-512, AES-128, AES-192, AES-256 and CBC, with tables made at compile time from the definition of AES, and fuzzed.
- **Fonts and text** (14.3): `cmap` formats 0, 4, 6, 10, 12 and 13 and the `post` names, with the standard Macintosh names, and the Unicode Bidirectional Algorithm with its tables generated from the Unicode Character Database.
- **Speed** (14.4): text extraction 1.6 times faster; drawing pages kept at the speed it had.

Known gaps, for later:

- **`page_count` and `metadata` on files of thousands of pages** are 3 to 9 times slower than PyMuPDF's: the engine reads the whole file and every page, to count damaged files right, and PyMuPDF reads what it needs. Reading a file in pieces would fix it.
- **Own cryptography** is checked against vectors and other libraries, but it hasn't had the years of review that RustCrypto has; it is used only for PDF's own algorithms.
- **Rule L1 of the Bidirectional Algorithm** (the whitespace at the end of a line) isn't applied inside the engine, as the previous crate didn't either; the conformance test applies it itself.

### Review of blocks 1 and 2 (0.10.0 to 0.11.4)

Block 1, drawing on pages, and block 2, annotations and redaction, checked against their aim: everything a
PDF library does to a page's content and its annotations, without leaving what it removes in the file
and without changing what it doesn't touch.

| Criterion | Result |
|---|---|
| What is drawn or added shows in other readers | Met: MuPDF, pypdf and Poppler read what `draw`, `annotate` and `add_fields` write (types, colors, comments, values) and Poppler draws it; the drawing of our own renderer differs from MuPDF's by 1.2 out of 255 on average. |
| Fonts of your own are embedded as subsets that any reader opens | Met: 250 fonts installed on a system were used, MuPDF and pypdf extract the text, fonttools opens every subset, and only the glyphs used are in the file. OpenType fonts with PostScript outlines are refused. |
| Redaction takes content out, not under a box | Met: on 16 files (corpus and real ones) with three words each, MuPDF finds no word under the areas and no other word lost or moved; the redacted text is in no stream of the file, decompressed or not; on a page rotated by 0, 90, 180 and 270 with an offset crop box the boxes fall on the words. |
| Flattening changes nothing that shows | Met: on the corpus files with forms and annotations the flattened pages render as MuPDF renders the originals, pixel for pixel. |
| Positions are the same everywhere | Met: every function takes points from the top left of the visible area, as the boxes of words are, so the box of a word or a match goes straight into `draw`, `annotate`, `add_fields` and `redact`. |
| It doesn't crash or hang on damaged files | Met: fuzz targets `draw`, `font`, `image`, `annotate`, `redact` and `fields`, each run for minutes in the work and in the CI; they found a PNG that claimed a size its data couldn't hold (0.10.2), now refused, and nothing since. |
| Speed | Met: redacting every page of a 500 page file takes one second, flattening it 0.04 s, a 20 megapixel image is the slowest case and is blanked only where an area touches it. |

What was built, and how it was checked:

- **Drawing** (0.10.0 to 0.10.2): a `Canvas` of operators and `Editor::draw`; standard fonts, TrueType subsets
  (`Type0`/`CIDFontType2` with `Identity-H`, widths and `ToUnicode`, the checksums of the font tables made again),
  an own PNG reader (all color types, 1 to 16 bits, palettes, color keys, Adam7), JPEG kept as it is, and watermarks.
  The PNG reader is checked against ImageMagick on 25 files.
- **Annotations** (0.11.0, 0.11.1): marks on text, notes, links, shapes, ink and text boxes, each with its own
  appearance, and deleting and updating by page, subtype, name, author or text.
- **Redaction** (0.11.2): the interpreter says what each operation paints (`trace_page`, `trace_form`) and the
  stream is written again: glyphs out of strings with `TJ` adjustments that keep the rest in place, `/ActualText`
  cleaned, paths ended, image pixels blanked, forms copied for the page that uses them, annotations removed.
- **Forms** (0.11.3): fields of every kind with their appearance, and flattening with Algorithm 8.1 of the standard.

Known gaps, for later (most go to block 3, sanitizing):

- **Redaction leaves text outside the page content**: bookmarks, form field values (a warning counts those under an
  area), the structure tree of tagged files, the metadata and attachments; and the glyphs of Type 3 fonts and what
  tiling patterns paint. A page too complex to check to the end is an error, never a partly redacted page.
- **A `JPEG 2000` or stencil image under an area is removed whole**, not blanked, and a blanked image is written again as 8-bit gray or RGB: the pixels under the area are black on every kind of image of the corpus (fax, JBIG2, spot colors), and the rest is the same except that spot and CMYK colors go through the engine's conversion to RGB (98.6 % of the pixels of the spot color images stay within 12 out of 255 of what MuPDF draws).
- **Drawn text has no kerning, ligatures or shaping of complex scripts**, and the fields and text boxes use Helvetica
  (the letters of Western Europe), so fields in other alphabets need a font of their own, which is for later.
- **Updating an annotation doesn't redraw it**: a color is changed by deleting it and adding another.
- **The orientation tag of a JPEG isn't applied**, and 16-bit PNGs are drawn with 8 bits.

### The audit of 0.15.0

Files of a few kilobytes made to hurt were run against each function, with the memory and time measured.

| Found | Fix |
|---|---|
| A string that looked like a URL was downloaded (SSRF). | A string is a path; `fetch` downloads, with a limit of size and time. |
| `render_page` and `compress` ended the process asking for gigabytes: a mask of 1.6 billion pixels, 30 large images on a page, streams that inflate. | A limit of pixels, of the images kept while drawing, cleaning in batches and large streams recompressed one at a time. |
| Data made to grow cost time without end, and object streams stayed in memory. | A budget of expansion for each document: what streams decode to beyond a hundred times their size. |
| No limit could be set. | `set_limits`, and a deadline the engine checks in its loops, which unwinds out of the call. |
| An attachment named `..` broke extraction, and extracting replaced files. | `Attachment.safe_name`, and no file is replaced. |

Left as it is: the memory of the whole process isn't capped, and the deadline waits for the stream or image being
decoded to end. Encrypting with the old methods and signatures are the rest of the block.

### Signing (0.15.4)

The key files are read by the engine: PKCS #12 (RFC 7292) with its own key derivation and MAC, or PBMAC1, and the
ciphers of today (PBES2: PBKDF2 with AES or Triple DES) and of old programs (Triple DES and 40- or 128-bit RC2);
PKCS #8, PKCS #1 and SEC 1 keys in PEM or DER, with OpenSSL's traditional PEM encryption too. A wrong password is
told apart from a damaged file by the MAC, or else by the padding and the DER inside.

RSA signs with PKCS #1 v1.5 and ECDSA with the nonce of RFC 6979, so a poor source of random numbers can't leak
the key. The arithmetic is the one written for checking, which doesn't run in constant time; random numbers hide
the work instead: the RSA exponent gets a random multiple of `(p - 1)(q - 1)` added, and the ECDSA nonce a random
multiple of the order. Every signature is checked with the public key before it leaves, so a fault can't give out
one that shows the primes. This is meant for signing on one's own computer: a service that signs with a valuable
key should keep it in hardware, which `signer` allows.

A signature is an incremental update: the field and widget (or the empty field it fills), the signature
dictionary with `/ByteRange` of fixed-width numbers and `/Contents` of zeros, then the ranges written in, the bytes
around `/Contents` hashed, and the DER of the CMS SignedData written in hexadecimal. The room left is the size of
the certificates plus 8 KiB. After a certification, a new field that shows is refused: pyHanko and Acrobat take
it for a change the certification doesn't allow.

### Time stamps, validation data and revocation (0.15.5)

A time stamp is asked for with an RFC 3161 request (the hash of what is stamped, a random nonce of 8 bytes, and
`certReq`), and the answer is used only if its status is granted, its imprint is the hash asked for, its nonce the
one sent, and its signature checks. A signature's stamp goes in its unsigned attributes (PAdES B-T), and a
document time stamp is a signature dictionary of `/Type /DocTimeStamp` and `ETSI.RFC3161` in a new invisible
field with no appearance (B-LTA). The engine builds requests and reads answers; Python sends them, with limits of
16 MB and 30 seconds, through the same code as `fetch`, or a function of the caller.

Revocation is read from OCSP responses (RFC 6960), signed by the issuer or by a responder it named for OCSP, and
from CRLs signed by the issuer. At a time T, a certificate is revoked if the answer says so from a moment not
after T, good if the answer is still current at T (`nextUpdate`, or else `thisUpdate`, not before T), and unknown
otherwise: an answer that changed in transit or speaks of another certificate is never "good". Verifying checks
every certificate from the signer's to the trusted one, at the time of a trusted stamp or now, with the answers of
the document security store, of the signature's `adbe-revocationInfoArchival` attribute, and those asked for.

Validation data is kept in `/DSS` (ISO 32000-2, section 12.8.4.3) as streams in `/Certs`, `/OCSPs` and `/CRLs`, in
an incremental update; what the store has isn't added again. Gathering it asks the OCSP servers a certificate
names, then its CRLs, and fails if a certificate names servers and none answers.

What changed after a signature is now told apart: everything past the revision it signs is compared object by
object with that revision, read from both tables as written, never repaired. Allowed are the catalog changing
only in `/AcroForm`, `/DSS`, `/Metadata` and `/Extensions`; the form growing its field list; pages growing their
annotation lists by the widgets of document time stamps that show nothing; and the information dictionary and XMP
metadata, if nothing but the trailer and the catalog points at them, in their dates and producer only (a new title
is a change people see). Everything else, or a file that can't be read
that way, is a change. pyHanko rates the updates ozaru writes as `LTA_UPDATES`, the level of validation data only,
and ozaru accepts the B-LTA files pyHanko writes.

### Layers (0.16.0)

Optional content is read from `/OCProperties`: the groups of `/OCGs`, and what the default configuration `/D`
hides (`/BaseState`, `/ON`, `/OFF`). Content is hidden when it is marked `/OC` (`BDC` with a group or a
membership dictionary, named in `/Properties`), when a form or image XObject has an `/OC`, or when an annotation
has one. A membership dictionary is decided by its `/VE` expression (`And`, `Or`, `Not`, nested) or else by `/P`
over `/OCGs`. The intent of a group doesn't change what shows: Poppler and MuPDF hide a `Design` group the
configuration hides, and so does ozaru. MuPDF ignores `/P /AllOn` and `/VE` (it shows content they hide);
Poppler follows them, and ozaru agrees with Poppler on the test file.

Hiding is a choice of the interpreter (`following_layers`), not of the document: extraction, search, the image
list and rendering follow layers, while redaction, image optimization, validation and the rest see everything,
so a redaction removes the content of hidden layers too and `redact_text` searches them. Hidden content still
changes the graphics state, as section 8.11.3.2 says: its text moves the text position. What the document hides
is worked out once from the catalog and kept in the resolver, where `set_visibility` can change it.
`Editor::set_layers` rewrites `/D` with `/BaseState /ON` and every group in `/ON` or `/OFF`.

### Tags (0.16.1)

The structure tree is read from the catalog's `/StructTreeRoot`, its `/K` kids and `/RoleMap`, into `TagElement`s
with their kids in order: elements, marked-content sequences (an integer `/MCID`, or an `/MCR` with `/Pg` and
perhaps `/Stm`) and objects (`/OBJR`, an annotation such as a link). An element's or a kid's page is its own
`/Pg`, or else the one of the nearest element above it that names one. The role map is followed up to 16 steps and stops at the
first standard type; a name that leads to none stays as written. Elements are kept in a set while they are read:
one met again (a loop, or a kid shared by two parents) is left out and the tree marked `truncated`, as it is
past 200,000 elements or 100 levels. The reader recurses, and the 100 levels keep its stack small; a kid that
is neither a marked-content reference, an object reference nor an element is left out and marks the tree too.

The text of an element is what its marked content reads. `tag_texts` runs each page the tree refers to once,
following layers, groups the glyphs by the innermost marked-content sequence with an `/MCID` and lays out each
group as `page_text` lays out a page, so an `/ActualText` in the content counts. `element_text` then joins an
element's pieces in the tree's order: its `/ActualText` if it has one, blocks (headings, paragraphs, list items,
captions...) on lines of their own, the cells of a row with tabs, and the rest with spaces. Poppler's
`pdfinfo -struct-text` gives the same tree and texts on the test file, except that it doesn't apply an
`/ActualText` of the content, which ozaru does as for page text.

### Editing and keeping tags (0.16.2)

`Editor::set_tag` changes `/T`, `/Lang`, `/Alt`, `/ActualText` and `/E` of an element that is an object of its
own, and `set_language` the catalog's `/Lang`. Python finds the element by the object the `Tag` was read from,
and refuses it if that object isn't an element with the same `/S` in the file it edits.

Page operations no longer drop the tree. Whenever pages are left out or put in (`select_pages`, `import_pages`,
`insert_pages`, `replace_pages`), `keep_tags` walks the tree once: an element whose kids are all on pages left out
goes, and so does one with no kids whose own `/Pg` went; the rest stays as it was. The parent tree is then made
again from what stays, as one flat `/Nums`: a key for each page with tagged content in page order, then for each
form named by an MCR's `/Stm` and each object of an OBJR, written as `/StructParents` or `/StructParent` on
them; annotations of kept pages that no element has lose theirs. `ParentTreeNextKey` follows, and `/IDTree` is
made again from the `/ID` of the elements kept. Past 200,000 elements or 100 levels the tree is left as it is.

Importing pages grafts the other document's tree: its elements with content on the imported pages are copied as
new objects (their `/P` set, `/Ref` dropped, every other reference copied as the page's are) and go into the
editor's single top element if it has one (the other's own `Document` opened, so the file keeps one), else
next to its top elements, before the first kid whose content starts on or after the place of the new pages. The
other's `/Lang` goes on the grafted elements if it isn't the editor's; its role map and class map fill the names
the editor's lacks. `MarkInfo` stays the editor's: a tagged file joined to an untagged one is tagged only in
part. Poppler's `pdfinfo -struct-text` reads every result without warnings, and on a 12,800-element LibreOffice
file each page saved alone keeps exactly its elements.

### PDF/A checks (0.16.3)

`standards::check_pdfa` checks parts 1, 2 and 3 at levels b, u and a; the level is the one asked for, else the
one the XMP's `pdfaid` claims, else 2b. It reads the file in four passes. The file: header and binary comment,
`/ID`, no `/Encrypt`, nothing after the last `%%EOF`. Every object in the cross-reference data: the limits of the
part (32-bit integers, reals, strings of 65,535 bytes in part 1 and 32,767 after, names of 127, arrays and
dictionaries in part 1, 8,388,607 objects), streams (no `/F`, LZW or Crypt, JPEG 2000 only from part 2, a
`/Length` equal to the data the parser found), `/AA` anywhere, actions (a dictionary whose `/S` is an action type
and isn't a structure element, or one written inside `/A`, `/OpenAction` or `/Next`) and file specifications
with `/EF`. Each page as drawn: the content is parsed (not interpreted) and each resource it names is followed,
once each, into forms, tiling patterns, Type 3 glyphs, soft-mask groups and annotation appearances, with the
`q` depth, undefined operators (even inside `BX`/`EX`), colour spaces down to their bases and alternates, ICC profile
headers, graphics states, images and inline images, and the fonts that show text (not in mode 3, invisible).
Only fonts that draw are checked, as only colours that are used. Whether the fill and stroke colours were set is
kept through `q`/`Q`: painting with one never set paints in DeviceGray. A form starts with its caller's colours,
so it is read once for each way of being called (set or not). A page or form that looks up a resource without a
`/Resources` of its own fails (part 2 on), and a page with transparency (a graphics state with a soft mask, alpha
or blend mode, an image with a soft mask, a transparency group) needs `/Group /CS` when there is no output
intent; what is transparent is remembered, so a state shared by pages counts on each. The layout of the file is
read too: each object's `N G obj` and `endobj` on lines of their own (the `endobj` positions found once), and
`stream` and `endstream` around the data. Device colours are kept by kind with the first page, and judged at the
end against the PDF/A output intent's profile colour space, unless a `Default` colour space of the resources
replaces them. Then the catalog, the metadata and, at level a, the tags.

Level u looks at the codes each simple font without `/ToUnicode` shows (collected from the strings of `Tj`, `TJ`,
`'` and `"` after `Tf`) and asks the engine's font for their text, as extraction does, so a Type 1 font with a
built-in encoding of standard glyph names passes. Composite fonts need `/ToUnicode` or an Adobe CJK collection.

Failures are kept once per rule and message, with a count and the first page and object. The rules have names
of ozaru's own, and each gives the clause of ISO 19005 it comes from (part 1 numbers them otherwise than parts 2
and 3, which share theirs), taken from veraPDF's profiles. Compared with veraPDF 1.30.4 on 93 files (Ghostscript's
PDF/A-1b, 2b and 3b files made from the test files and the PDFs in `/usr/share/doc`, the originals, the test
corpus and the files of `tests/corpus/pdfa.py`), the verdict is the same on every one, and so are the clauses
broken, but for 6.2.11.5 (a font's `/Widths` against its program, not checked) and fonts veraPDF can't read
(Type 1 programs compressed with LZW, which it calls not embedded). The comparison found what was missing at
first: the object and stream layout, undefined operators inside `BX`/`EX`, the implicit DeviceGray, `/Resources`
of their own, the blending colour space, `/F` and `/UF`, fonts written in place rather than as objects, and fonts
set but never used, which veraPDF doesn't ask to be embedded. `info-xmp` is part 1 only, as in veraPDF. Checking is
fast: 64 ms on a 3 MB file of 12,800 tags.

### PDF/UA checks (0.16.4)

`standards::check_pdfua` checks PDF/UA-1. The rules on fonts are those of PDF/A-2u, so it runs `check_pdfa` at
2u first and keeps its failures on fonts and reference XObjects (`Findings::absorb` keeps their counts), with the
clauses of PDF/UA. Then its own passes. The header, the `/P` of an encryption dictionary (bit 10, for assistive
technology), the XMP (`pdfuaid:part` 1 written with the prefix `pdfuaid`, `dc:title`) and `/DisplayDocTitle`.
The structure tree, read by `read_tags` and walked once with the role map resolved again against the types of
PDF 1.7 only (PDF/UA-1 is on PDF 1.7, so `Title` or `Aside` aren't standard there): each element's `/P`, its
type, its language and the language inherited, figures and formulas, notes' `/ID`, headings (`H` or `Hn`, never
both; `H1` first and no level skipped), where tables, lists and tables of contents may be and what they may hold.
Each table is laid on a grid with its `/RowSpan` and `/ColSpan` (from `/A` attributes): rows of different widths
or cells overlapping fail, and each data cell with content needs a `TH` of its row with `/Scope /Row` or `/Both`,
or of its column with `/Column` or `/Both`, unless it names its headers with `/Headers`, whose names must be
`/ID`s of elements (from the tree and the `/IDTree`). The walk keeps each marked-content identifier the tags own
(by page or form) with whether its language is known, and each annotation's element.

Each page's content is then parsed (not interpreted) with a stack of marked content: `Artifact`, a `/MCID` the
tags own, or neither. What paints (text, paths filled or stroked, shadings, images) inside neither fails, as
does an artifact inside tagged content or the reverse. Forms are read inside the marked content they are drawn
in (once per kind of mark and language); a form with `/StructParents` has marked content of its own. Text shown
in tagged content needs a language: the catalog's, its element's or a `/Lang` in its marked content. Annotations
(not hidden, inside the crop box, not popups): in an `Annot`, `Link` or `Form` tag by their kind, described by
`/Contents` or the element's `/Alt` (a form field by its field's `/TU`), on a page with `/Tabs /S`; printer marks
in no tag. Last, bookmarks need the catalog's language, layer configurations a `/Name` and no `/AS`, no dynamic
XFA (`dynamicRender` `required`), and every dictionary, also those written inside others, is looked at for media
clips (`/CT` and `/Alt`) and attached files (`/F` and `/UF`).

The checker was built against veraPDF 1.30.4 and its PDF/UA-1 profile. On the 297 files of veraPDF's own PDF/UA-1
corpus (pass and fail files for each rule) the verdict is the same on 290; the other 7 test what neither checker
here reads of font programs (widths, `CharSet`, `CIDSet`, `.notdef`, `/Differences` names) and forms used by more
than one structure element. The comparison also found rules the PDF/A check missed and both now share: a
`/CIDToGIDMap` that is neither a stream nor `/Identity`, CMaps not embedded or of another collection, `/WMode`,
symbolic TrueType fonts with `/Encoding` (in every part, as veraPDF's PDF/A-2 profile asks too), and `/ToUnicode`
values U+0000, U+FEFF and U+FFFE. The files of `tests/corpus/pdfua.py` (an accessible file written by hand, and
copies that each break a rule) fail in veraPDF exactly on the clause they are named after.

### Converting to PDF/A (0.16.5)

`standards::convert_to_pdfa` opens an `Editor` on the document, changes it, saves it and checks the file written
with `check_pdfa`, so the report says what remains. It changes only what can be changed without changing how the
pages look, and never interprets content streams.

First the catalog's own entries: the XMP packet is written again from the document information (title, author,
subject, keywords, creator, producer, dates; control characters taken out of both), uncompressed, with
`pdfaid:part` and `conformance`; the PDF/A output intent is kept if its profile can be read, is a display or output
profile and of a version the part allows, else an sRGB profile made by the engine (ICC 2.1, D50, gamma 2.2, 500
bytes) replaces every output intent (parts 2 and 3 ask all to have one profile); then JavaScript names, attachments
of part 1, alternate presentations, `/NeedsRendering`, XFA, `/NeedAppearances`, `/Perms` and `/Version` go, layers
are removed in part 1 or their configurations named and stripped of `/AS`, and `/MarkInfo` is written for level
a. Then every object the catalog reaches, once, breadth first, each dictionary (also those written inside
others) changed as its keys say: `/AA` anywhere; `/A`, `/OpenAction` and `/Next` that hold an action the part
forbids; pages (the resources they inherit written in them, `/PresSteps`, annotations of kinds not allowed and
hidden ones taken off the page, so the page looks the same); annotations (print flag on, invisible and
toggle-no-view off, notes not zoomed or rotated, `/CA` 1 in part 1, appearances other than `/N`, widgets'
actions from part 2); signature fields' values; graphics states (`/TR`, `/TR2` to `/Default`, `/HTP`, halftones of
types other than 1 and 5, unknown rendering intents and blend modes); images (`/Interpolate`, `/Alternates`,
`/OPI`); forms (`/OPI`, `/Ref`, PostScript); file specifications (`/EF` taken where the part doesn't allow it,
`/F`, `/UF`, `/AFRelationship` and the stream's `/Subtype` written where it does); streams with LZW, decoded and
compressed with Flate (an image filter after it kept). The file is saved without encryption, with its identifier
(or one made), as PDF 1.4 for part 1 (no object streams) and 1.7 otherwise.

Fonts: a simple font that isn't embedded and whose name is one of the standard 14 or a metric twin (`Arial`,
`TimesNewRoman`, `CourierNew`, with styles) is embedded with the bundled Liberation font of its metrics, the one
`render_page` draws it with, so the pages look as before. It becomes a non-symbolic TrueType font in
`WinAnsiEncoding`, with `/Differences` for each code whose glyph name (from its encoding and differences, or the
font's built-in encoding) isn't WinAnsi's but is in the bundled font, `/Widths` from the program when it had none,
and the whole program (25 KB) written once for all the fonts that use it. Embedded fonts get what they lack where
the glyphs drawn stay the same: `/CIDToGIDMap /Identity` (the default) on TrueType CIDFonts, and a symbolic
TrueType font with an `/Encoding` is said to be non-symbolic if its program has a Unicode cmap and the encoding is
WinAnsi or MacRoman, or loses the encoding (without differences) if its program has a symbol or Macintosh cmap.

Checked against veraPDF 1.30.4: the 1,555 PDF/A-1b and 2b files of veraPDF's corpus, each converted to its part,
are accepted by veraPDF on 1,341 (the converter's own check accepts 1,408; the 71 veraPDF still rejects break rules
`check_pdfa` doesn't check, on things the converter doesn't touch). Every page of the 31 files of the tests and of
a quarter of the corpus (388 files) draws the same before and after, pixel for pixel. The same corpus checked as it
is made `check_pdfa` better: it now fails none of the files veraPDF accepts (17 before: XMP in UTF-16 and UTF-32
without a byte order mark, version 2.0 in a PDF/A-1 header, opacities of 0.9999999, an object offset one byte
early, a usage-rights signature checked as a field's); of the 581 failing files it lets pass, 492 break only the
XMP schema rules. The corpus showed rules that were missing too: undefined filters, the byte range of field
signatures, page box sizes, widgets' actions, buttons' appearances by state, and `/HTP`, which is a rule of part 2,
not 1.

### Review of block 10 (0.19.0 to 0.19.1)

The 0.12.2 comparator already produces two highlighted copies. The new report adds a single review file,
paired previews and an optional linked index for text edits containing digits. A reviewer can follow
an amount to its location even when an earlier page was deleted. Test coverage includes encrypted sources,
streams, rotated pages, visual changes, missing pages, document-only edits and multi-sheet navigation.

Limits: the index flags digits, without inferring financial meaning. The report rasterizes previews and counts
document-level edits. PyMuPDF and pypdf expose building blocks such as annotations and outlines. Side-by-side
review also exists in other products. A useful next step would be to verify that all edits stayed inside
approved areas and report unexpected changes to fields, metadata and attachments.

### Review of block 9 (0.18.0 to 0.18.5)

Block 9, writing text and drawing, checked against its aim: put text on a page as PyMuPDF's `insert_text`,
`insert_textbox`, `insert_htmlbox` (without HTML) and `Shape` do, and change text that is already there.

| Criterion | Result |
|---|---|
| Text in a box with alignment, as `insert_textbox` | Met: the same line breaks and x positions as MuPDF on the same text and font (0.18.0). The default line pitch is 1.2 times the size, MuPDF's about 1.47; `line_height` sets either. |
| Fit text to a box and measure it | Met: `fit` finds the biggest size by bisection, and `measure_text` gives the lines and height without drawing (0.18.1). |
| Paths as PyMuPDF's `Shape` | Met: lines, curves, arcs, closed figures, rounded rectangles, even-odd fill, dashes, caps, joins and miter limit; angles counterclockwise (0.18.2). Not met: `Shape.insert_textbox` (text is its own item) and morphing. |
| Chinese, Japanese and Korean, kerning and ligatures | Met without a font file for the four scripts (the readers' fonts); with a TrueType file, `kern` pairs and classes, the old `kern` table and `liga`. MuPDF read the files and drew the four scripts. Not met: the other GSUB features, mark positioning and scripts that need shaping (Arabic, Indic) (0.18.3). |
| Replace text in place and redact with a label | Met with a limit: the old letters leave the file, and the new text takes the size, color, baseline and angle of the first letter in a look-alike standard font. The new text is painted last, so it extracts after the rest of its line (0.18.4). |
| Rich text | Met: runs with bold, italic, color, size and font over one set of lines, in the same box rules as `TextArea`; MuPDF read the fonts, sizes and colors as written (0.18.5). Not met: lists, tables, links, indents. |
| It doesn't crash or hang | Met: the fuzz targets `text_wrap` (now also rich text, 120,000 runs in a minute) and `font` (shaping) ran clean; the long sweeps of 0.17 weren't repeated for code that only grew. |

What PyMuPDF does here that ozaru doesn't: HTML and CSS in a box (`insert_htmlbox`), text in a `Story`,
and morphing.

What ozaru does that PyMuPDF doesn't: `replace_text` (taking the old letters out), a label on a redaction,
`Match` that says how its text is written, `fit` for a whole rich text with one factor, and the width of text
with kerning and ligatures without drawing it.

Known gaps, for later:

- **Replacing text keeps the old font's look, not the font**: a text in Garamond comes back in Times, and the new
  text comes after its line in extraction order.
- **Rich text has no structure** (lists, links, tables), and kerning does not cross a change of style.
- **Scripts that need shaping** (Arabic, Indic) in the fonts of a file.

### Review of block 8 (0.17.0 to 0.17.5)

Block 8, extraction parity, checked against its aim: give what PyMuPDF gives when it reads a page (graphics, text as
structured data, the trace of the text, where images are and the fonts), as fast or faster and compared with MuPDF
on real files.

| Criterion | Result |
|---|---|
| The vector graphics of a page, as `get_drawings` | Met: 99.2 to 99.9 % of the drawings of three illustrated catalogs are MuPDF's (kind and box); colors have 8 bits, Type 3 glyphs are text, the paths inside soft masks aren't walked. 3.2 times faster (0.17.0). |
| The text as a tree, JSON, HTML and XML | Met: the same characters at the same origins as MuPDF (99.7 %), the same boxes for embedded fonts, quads that turn with the text; lines and spans are grouped by ozaru's rules, so counts differ. 1.7 times faster than `rawdict` (0.17.1). |
| The trace of the text, the text in a rectangle and between two points | Met for the trace (spans equal MuPDF's in count on three of six files, close on the catalogs, where MuPDF splits more); the text of a rectangle is MuPDF's for most boxes. The trace takes as long as MuPDF (0.9 times) (0.17.2). |
| Where each image is | Met: the matrix equals MuPDF's on every image both find; `dpi` is the real resolution as placed. With `data=False` it is 1.5 times faster than `get_image_info` (0.17.3, 0.17.5). |
| The fonts and their files | Met: the same fonts and, on every embedded one, the same bytes as `extract_font`; 2 times faster (0.17.4). |
| It doesn't crash or hang on damaged files | Met so far: the fuzz targets `drawings`, `text_tree` and `fonts_inventory` were added with their seeds and run for 20 seconds each without a failure; the long sweep of the block comes before publishing. |

What PyMuPDF does here that ozaru doesn't: `get_drawings(extended=True)` with the clips and nesting levels of the
drawings, and the paths of Type 3 glyphs and soft masks; images as blocks of the text dictionary (with their bytes),
the superscript flag and the `get_text` options (`clip`, ligatures, sorting); glyph numbers and space widths in the
trace; the fonts of annotations; the declared resolution, size in bytes and digest of images in `get_image_info`;
`get_svg_image` (a page as SVG); and OCR.

What ozaru does that PyMuPDF doesn't: the exact resolution of an image as placed (`dpi`), `fill_pattern` and
`stroke_pattern` on drawings, one count (`sequence`, `seqno`) to tell what is over what across drawings and text,
text between two points of a page in reading order, and drawings, the text tree and the trace that follow layers.

Known gaps, for later:

- **Extended drawings** (clips and levels), Type 3 glyph and soft mask paths, and colors with more than 8 bits.
- **Images in the text tree** and the other `get_text` options.
- **A page as SVG**, and glyph numbers in the trace.
- **The speed of the trace**, which only equals MuPDF's, and of `extract_images` with data on illustrated catalogs
  (800 ms against 40 ms for the information alone: decoding the images is the cost, and `data=False` skips it).

### Review of block 7 (0.16.0 to 0.16.5)

Block 7, standards and structure, checked against its aim: layers, the structure tree read and edited, and PDF/A
and PDF/UA checked as veraPDF does, with PDF/A made from any file where it can be.

| Criterion | Result |
|---|---|
| Layers are read, followed and shown or hidden | Met: text, search, rendering and images follow the configuration, `set_layers` changes it (0.16.0). |
| Tags are read with their text | Met: kinds after the role map, titles, alternates, languages, actual text and pages, each element's text from its marked content (0.16.1). |
| Tags are edited and kept | Met: alternates, titles, languages; splitting, joining, inserting and replacing pages keep the tags and their parent tree (0.16.2). |
| PDF/A is checked as veraPDF does | Met for what it checks: the verdict of veraPDF on 974 of its 1,555 PDF/A-1b and 2b files, none it accepts failed; the XMP schema rules aren't checked (0.16.3, 0.16.5). |
| PDF/UA-1 is checked as veraPDF does | Met: veraPDF's verdict on 290 of its 297 PDF/UA-1 files (0.16.4). |
| Files are made PDF/A | Met: veraPDF accepts 1,341 of its 1,555 files after the conversion; pages draw the same (0.16.5). |
| It doesn't crash or hang on damaged files | Met: fuzz targets `layers`, `tags`, `pdfa`, `pdfua` and `pdfa_convert`. |

What PyMuPDF and pypdf do here that ozaru doesn't: PyMuPDF makes new layers (`add_ocg`) and puts content in them;
neither reads tags as a tree with their text, checks PDF/A or PDF/UA, or converts to PDF/A (Ghostscript and
OCRmyPDF do, by drawing the file again; veraPDF checks, in Java).

Known gaps, for later:

- **Making layers**, and the layer states for printing and zoom (`/AS`).
- **Making tags** for untagged files (level a, PDF/UA), and the attributes `/A` and `/C` in `tags`.
- **The XMP schema rules** of PDF/A, font programs against `/Widths`, `CharSet` and `CIDSet`, `.notdef`, overprint
  and JPEG 2000 details; PDF/A-4, PDF/UA-2.
- **Converting** fonts other than the standard ones (no twin to embed), device colours of another kind than the
  output intent's (a CMYK profile isn't bundled), and transparency in PDF/A-1.

### Review of block 6 (0.15.0 to 0.15.5)

Block 6, security, checked against its aim: protect, read, verify and make signatures and protected files with the
engine's own cryptography, and make reading untrusted files safe on a server.

| Criterion | Result |
|---|---|
| Reading untrusted files is bounded | Met: limits of pixels, image memory, decompression and time, all set with `set_limits`; no URL is fetched unless asked (0.15.0). |
| Protected files are written as readers expect | Met: AES-256, AES-128 and RC4-128 open in MuPDF, qpdf and pypdf, and passwords such as `€` open what other programs protected (0.15.1). |
| Signatures are read and verified correctly | Met: RSA (PKCS #1 v1.5 and PSS) and ECDSA on three curves, against thousands of OpenSSL signatures; chains, key usages and time stamps; revocation by OCSP and CRL, at the time of a trusted stamp (0.15.2, 0.15.3, 0.15.5). |
| Signatures made here pass other validators | Met: pyHanko (with DocMDP and revocation), OpenSSL and Poppler accept the signatures, certifications, stamps and validation data; pyHanko rates the later updates as validation updates only (0.15.4, 0.15.5). |
| PAdES levels B, T, LT and LTA | Met: `pades=True`, `timestamp`, `ltv` and `ozaru.timestamp`, tested with a local authority and OCSP and CRL server. |
| It doesn't crash or hang on damaged files | Met: fuzz targets `security`, `encrypt`, `crypto`, `signatures`, `signed_data`, `signature_math`, `key_files`, `sign` and `revocation`. |

What PyMuPDF and pypdf do here that ozaru doesn't: neither signs or verifies signatures; pypdf encrypts with the
same algorithms. pyHanko, the reference for signatures in Python, does more: validation policies, attribute
certificates, signing with PKCS #11 directly, and a full analysis of every kind of change after a signature.

Known gaps, for later:

- **The revocation of the time stamp authority's certificate** is gathered for LTV but not checked when verifying.
- **Changes after a signature** other than validation data are reported, not judged against what a certification
  allows (filling forms, adding annotations).
- **`/VRI`** entries per signature aren't written; current validators don't need them.
- **Private-key code** isn't hardened against timing or power measurements; `signer` keeps the key out.

### Review of block 5 (0.14.0 to 0.14.5)

Block 5, optimizing and validating, checked against its aim: the save options PyMuPDF has (`garbage`, `clean`,
`deflate`, `linear`) and more, files made smaller without changing what their pages show, and a report of what is
wrong with a file.

| Criterion | Result |
|---|---|
| Smaller without loss, pages unchanged | Met: `compress` writes smaller files than PyMuPDF's `save(garbage=4, deflate=True, use_objstms=1)` on the 8 real files measured and on the 40 files of the tests (17 % in total), and MuPDF draws the same pages, pixel for pixel. |
| Content cleaned, resources pruned | Met: shortest content, operations that change nothing and unused resources left out, unless a form, Type 3 font or unknown operator could use them. |
| Pictures smaller | Met: without loss always (gray, fewer bits, PNG predictor); with `max_dpi=150, jpeg_quality=80` smaller than PyMuPDF's `rewrite_images` on 7 of 8 files and 2 to 5 times faster. |
| Fonts subset | Met: TrueType, OpenType, CFF and Type 1; a page with Liberation Serif embedded whole goes from 218 KB to 19 KB (PyMuPDF 18.6 KB), and Type 1 and OpenType fonts PyMuPDF leaves whole are subset (44 KB against 139 KB). |
| Linearized files a reader accepts | Met: qpdf's check of linearization passes on every file of the tests, the corpus, the fuzz seeds and 11 real ones, but the damaged files known before. |
| A report of what is wrong | Met: `validate` reads every object, stream, page, image and font; it agrees with qpdf's check on 75 of 83 files, and the other 8 are a JBIG2 picture qpdf doesn't decode and InDesign files whose hint tables qpdf finds wrong. |
| Fast | Partly: `compress` takes 4 to 7 times PyMuPDF's save (0.1 against 0.02 s on a file of 4 MB, 1 s against 0.2 on 28 MB), because it also cleans content, subsets fonts and compresses pictures again; `validate` takes 1 to 3 s on catalogs of photographs, which it decodes. |
| It doesn't crash or hang on damaged files | Met: fuzz targets `compress`, `clean_content`, `optimize_images`, `subset_fonts`, `linearize` and `validate`; the fuzzing found a page put with the open-document objects of a broken catalog, and a JBIG2 picture of 10 KB that took 3 seconds, now 1 ms. |

What PyMuPDF and pypdf do here that ozaru doesn't yet: PyMuPDF's `ez_save` is faster, and pypdf's
`compress_identical_objects` is matched. What ozaru does that they don't: Type 1 and OpenType subsets, CFF subsets
with unused subroutines emptied, content cleaned with resources pruned, linearization that passes qpdf's check
(PyMuPDF no longer supports `linear`: "Linearisation is no longer supported"), and a report of integrity with where each problem is.

Known gaps, for later:

- **Speed of `compress`** on large files: the cleaning and the subsetting walk every page on one core.
- **Pictures in CMYK, spot colors, Lab and JPEG 2000** aren't optimized.
- **Type 1 fonts inside Type0** (MuPDF writes them) and font collections aren't subset; CID-keyed CFF is tested
  only by fuzzing.
- **Linearized files** have no object streams, encrypted files aren't linearized, and `validate` reads only the
  linearization dictionary, not the hint tables.
- **`validate`** doesn't check PDF/A or PDF/UA (block 7) or signatures (block 6); `check_pdfa` (0.16.3) checks PDF/A.

### Review of block 4 (0.13.0 to 0.13.5)

Block 4, images and conversion, checked against its aim: pictures into PDF and pages out as pictures in the
formats people use, every image a PDF can hold read, and every gradient drawn, with readers written for ozaru and
nothing to install.

| Criterion | Result |
|---|---|
| Pictures become pages as other tools see them | Met: JPEG (as it is, with the Exif turn: the eight tags give Pillow's pixels), PNG, BMP (13 kinds), GIF (10) and TIFF (25 kinds, every page a page) read as Pillow reads them; 93 files of a system and of the tests drawn by MuPDF within 2.5 of 255 of Pillow's pixels. |
| Pages become pictures any program opens | Met: PNG, JPEG (an own encoder, as close to the pixels as libjpeg), BMP, PNM and TIFF open in Pillow and are within 0.6 of 255 of MuPDF's drawing; a part of a page, gray, transparent paper, the dpi in the file. |
| JPEG 2000 is read exactly | Met: 30 files of every option OpenJPEG writes (tiles, precincts, layers, the five orders, every code-block mode, 16 bits, alpha) decode to its pixels, lossless ones exactly and lossy ones within 1; pages of 300 dpi too. |
| Every gradient is drawn | Met: the four mesh types are 1.2 of 255 from Poppler (Ghostscript is 1.95), and Cairo's meshes 0.56. Vertices and patches start on a byte, as Poppler and Ghostscript read them; MuPDF doesn't. |
| Fast | Met: `render_pages` draws 34 pages in 0.11 s (PyMuPDF 0.7 one by one); JPEG 2000 at 300 dpi in 81 ms (Pillow 144, PyMuPDF 140), from 669 ms at first. |
| It doesn't crash or hang on damaged files | Met: fuzz targets `images_pdf`, `image_formats` and `jpx`, and `render_page` with every format and the meshes; fuzzing found a GIF of 276 bytes that asked for 1.5 GB, now refused at once. |

What PyMuPDF and pypdf do here that ozaru doesn't yet, for later blocks: pages as SVG, pictures in WebP, PSD and
PAM, CMYK pixmaps and the operations on pixmaps (tint, gamma, invert), and the JPEG 2000 options left out
(progression order changes, packed headers, regions of interest by scaling). What ozaru does that they don't: JPEG
2000 faster than both, many pages drawn at once, and readers and writers with no library under them.

Known gaps, for later:

- **JPEG 2000 with 12 threads** is still about twice as slow as OpenJPEG asked for 12 threads (Pillow and PyMuPDF
  don't ask), because the wavelet of a component runs on one core.
- **Mesh edges** aren't smoothed, as in Poppler and Ghostscript.
- **WebP and SVG** aren't read or written.

### Review of block 3 (0.12.0 to 0.12.3)

Block 3, pages and documents, checked against its aim: change the pages and what a PDF carries around them, and
read the shape of a page, without changing what is not touched.

| Criterion | Result |
|---|---|
| Inserted, replaced and moved pages open and look the same | Met: MuPDF and pypdf read the results, the pages drawn are those of the source, and the bookmarks and links of the document that stays are kept (`tests/writer_page_moves.rs`, `test_page_moves.py`). |
| Sanitizing leaves the pages as they were | Met: on 45 files (corpus and real ones) MuPDF draws the pages identically and finds no metadata, XMP or attachments left. |
| Compare finds what changed and nothing else | Met: added and removed pages don't shift the rest, identical pages aren't drawn, and a mark on one page of a 41 page file is found in 4 seconds. |
| Headings, lines and regions match what a person sees | Partly: the same rule as `to_markdown` for size, plus titles in bold at the body size; on a guide with 13 bold titles it finds all 13 (by size alone, none). Small labels of designed pages are taken for headings (`Constructor.pdf` gives 36). |
| It doesn't crash or hang on damaged files | Met: fuzz targets `page_moves`, `sanitize` and `compare` run in CI, and `text_analysis` reads the structure; the fuzzing found a JBIG2 image that took half a minute, now refused at once (0.12.2). |

Known gaps, for later:

- **Structure from the look of the page, not from its tags** (those are block 7, with PDF/UA).
- **Pages of pictures only** are compared by position, not content.
- **Bookmarks of inserted pages** aren't brought, and `extract_pages`, `split` and `merge` still leave out bookmarks
  and forms.
- **Small headings of designed pages** are over-found; a better rule needs the layout of the page.

## Progress

| Phase | State | Notes |
|---|---|---|
| 1. Syntax | Done | Lexer, objects and parser. Fuzzed, 90%+ line coverage. |
| 2. Indirect objects and streams | Done | Every object of the repository's 8 real PDFs is read or reported. |
| 3. Xref and document loading | Done | `startxref`, classic tables, xref streams, `/Prev` chains, hybrid files, ObjStm, Flate with PNG predictors, a cached resolver with cycle detection and indirect `/Length`, and repair by scanning. See the review below. |
| 4. Streams, filters and decryption | Done | Every filter for text (Flate, LZW, RunLength, ASCIIHex, ASCII85) with the TIFF and PNG predictors, and the standard security handler from revision 2 to 6 (RC4, AES-128, AES-256), decrypting on the fly in the resolver. See the review below. |
| 5. Catalog and page tree | Done | The catalog, with fallbacks for damaged files; the page tree, walked with its own stack, skipping cycles and keeping unreadable pages as damaged; inherited boxes, rotation and resources; the `Info` dictionary; and `Document`, the entry point. `page_count` uses it since 0.2.0. See the review below. |
| 6. Fonts and Unicode | Done | Encodings, the Adobe Glyph List, ToUnicode and CID CMaps, simple and composite fonts with their widths, the metrics of the standard 14 fonts, and the tables of embedded font programs when the PDF doesn't say what a glyph is. See the review below. |
| 7. Content interpretation | Done | A content stream parser that never fails, the graphics and text state, the text operators with each glyph placed, vertical text, form XObjects and marked content, with a limit on the work of each page. See the review below. |
| 8. Text extraction | Done | Glyphs to characters with `/ActualText`, lines, inferred spaces, paragraphs and the visible area, and `extract_text` on the engine, without `pdf_oxide`. See the review below. |
| 9. Coordinates, blocks and layout | Done | Boxes from the extent of each font, words, blocks, columns painted row by row, right-to-left text with the Bidirectional Algorithm, vertical text, and `extract_words` and `extract_blocks`. See the review below. |
| 10. Images and metadata | Done | Images and their boxes, also through tiling patterns; JPEG and JPEG 2000 as they are; PNG from every common color space, CCITT fax and masks as alpha; XMP metadata; and `extract_images`. See the review below. |
| 11. Document manipulation | Done | The `writer` module: objects as PDF syntax, whole files with a classic table or object streams, an `Editor` of changes kept apart from the document, rotating, selecting and importing pages, and incremental updates; `rotate`, `extract_pages`, `split` and `merge`. See the review below. |
| 12. Rendering | Done | Functions and spot inks, JBIG2, JPEG, an own rasterizer, glyph outlines of TrueType, CFF, Type 1 and Type 3 fonts with substitutes for the standard 14, transparency, tiling patterns, shadings of types 1 to 3, and `render_page`. See the review below. |
| 13. Forms, annotations and security | Done | Annotations with links and appearances, form fields read and filled with their appearances drawn again, and saving with AES-256, user and owner passwords and permissions; `annotations`, `form_fields`, `fill_form`, `encrypt` and `permissions`. See the review below. |
| 14. Own code, tidy and faster | Done | The engine has no dependencies: its own Flate, cryptography, TrueType tables and Bidirectional Algorithm; the repository reorganized; text extraction 1.6 times faster and measured against PyMuPDF and pypdf. See the review below. |
| Road to 1.0.0, blocks 1 and 2 | Done | Drawing on pages (text, fonts of your own, images, shapes, watermarks) and annotations, redaction, form fields and flattening, 0.10.0 to 0.11.4. See the review above. |

### Phase 12 review

**0.20.0 follow-up.** Each JBIG2 dictionary height class must add at least one
symbol. Reject an empty class in both arithmetic and Huffman decoding before
starting another class. This bounds the number of classes by the declared
symbol count, even when arithmetic padding repeats. The original CI timeout
now yields a damaged-data diagnostic. Valid corpus images still decode.

Checked against the completion criteria of phase 12.

| Criterion | Result |
|---|---|
| The pages of the corpus render close to MuPDF's, within a tolerance per pixel | Met: 22 pages of 17 files, 72 dots per inch, `tests/corpus/render.tsv` has the most each may differ, from `render.py`, which draws them with MuPDF. Most pages differ by under 0.5 of 255 per sample, the transparency and pattern pages by under 1.2, JBIG2 not at all; the pages with fonts that aren't embedded differ by 1.9 and 2.5, because their substitutes are other designs of the same fonts. The user's PDFs: the Amway covers by 1.0 to 3.6, the WhatsApp guide by 4.2 and the contract by 3.2, the differences being the edges of letters, which MuPDF hints, and photographs resampled. |
| No input makes the rasterizer panic or take unbounded time or memory | Met by limits and fuzzing: pixmaps, points of a path, dashes, tiles of a pattern and the work of every decoder are bounded, and the `render`, `render_page`, `outlines`, `jpeg`, `jbig2` and `functions` fuzz targets run in CI with seeds. Fuzzing found three failures (an overflow in JPEG, a slice in the Type 1 matrix, and slow units of JBIG2), all fixed. |

What was built, and how it was checked:

- **Functions** (12.1): sampled, exponential, stitching and PostScript calculator, for spot inks.
- **JBIG2** (12.2): pixels identical to MuPDF's on 10 images, with an encoder of its own in the corpus.
- **JPEG** (12.3): baseline and progressive, every sampling, CMYK and YCCK; at most 3 levels from libjpeg on 19 files, and on the user's images. Also reduced decoding at 1/2, 1/4 and 1/8.
- **Rasterizer** (12.4): exact area of each pixel, strokes with caps, joins and dashes, clips and blend modes; within 76 of 255 per pixel of cairo's, with a mean difference under 0.1, on 22 shapes.
- **Text** (12.5): own readers of `glyf`, CFF and Type 1 outlines, Type 3 glyphs run as content, and the standard 14 drawn with subsets of Liberation and DejaVu (490 KB, the only part not written for the engine).
- **Transparency, patterns and shadings** (12.6): groups, soft masks, 16 blend modes, tiling patterns and shadings of types 1 to 3, with the interpreter keeping paths, colors, clips and the order of everything.
- **Speed and polish** (12.7): clips and fills that are rectangles are not swept, images that aren't turned are drawn by rows, JPEG images drawn small are decoded small, glyphs are drawn from cached masks, and the PNG is written with a fast level. A page takes as long as PyMuPDF's, PNG included (README, "Speed"); the cover of 1080 by 1920 pixels went from 315 ms to 105 ms before the PNG. Text clips and `/Interpolate` came too.

Known gaps, for later:

- **Mesh shadings** (types 4 to 7) aren't drawn.
- **JPEG 2000** images aren't decoded, so they aren't drawn. It is a large decoder, left out on purpose.
- **Annotations and form fields** aren't drawn: phase 13.
- **Non-isolated and knockout groups** are drawn as isolated ones, and overprint is ignored.
- **Fonts that aren't embedded** other than the standard 14 are drawn with the closest of the bundled ones; fonts with CJK glyphs that aren't embedded have no glyphs.
- **Text is not hinted**, so small text differs from MuPDF's by the edges of letters.
- **Color management** isn't done: CMYK and ICC become RGB by formula.

### Phase 3 review

Checked against the completion criteria of phase 3, on the 10 PDFs of the
repository: 8 written by ReportLab (PDF 1.3 and 1.4) and 2 rewritten by
Ghostscript 10.06 (PDF 1.7, one with an xref stream and an ObjStm).

| Criterion | Result |
|---|---|
| Opens 100% of the valid corpus | Met: the 6 valid PDFs open, and every object resolves without diagnostics. |
| Repairs the damaged-xref cases | Met: `damaged.pdf` and `page_panic.pdf`, whose tables have corrupted entries, open after a rebuild. `damaged.pdf` also has its page tree header damaged on purpose, so that object can't be found. |
| The object count matches the reference | Partly: it matches `/Size` and a rebuild by scanning, which finds exactly the same objects. No external reader has been compared yet. |

Known gaps, to close with the larger corpus planned for phase 5:

- **Incremental updates and hybrid files** are only tested with files written by
  the tests, because no PDF of the repository has them and Ghostscript can't
  write them. Since phase 5.7, the corpus has a file with two incremental
  updates, which pypdf and Poppler read the same way, but it is still written by
  the corpus generator. Hybrid files are still only tested synthetically.
- **PDF 1.0 to 1.2 and 2.0** files aren't in the corpus. Since phase 5.7, they
  are: 1.0 from the corpus generator, 1.2 and 2.0 from Ghostscript.
- **Compressed objects can't be the catalog found by repair**: when no trailer has a
  `/Root`, only catalogs outside object streams are looked for. Since phase 5.1,
  `read_catalog` searches object streams too, when the trailer's `/Root` can't be
  used.

### Phase 4 review

Checked against the completion criteria of phase 4, on the 13 PDFs of the
repository: the 10 of phase 3 and 3 encrypted rewrites of the sample report by
Ghostscript 10.06 (RC4 40-bit, RC4 128-bit with an xref stream and an ObjStm, and
RC4 128-bit with a user password).

| Criterion | Result |
|---|---|
| Decodes every content stream in the corpus | Met: every page of the valid PDFs decodes without diagnostics, and the encrypted rewrites give exactly the same content as the unencrypted one. |
| Decrypts the corpus encrypted with an empty password | Met: `owner_password.pdf` and the two Ghostscript files with an empty user password. The one with the user password `user` opens after `unlock`. |
| The size limit works | Met: Flate, LZW, RunLength and ASCII85 stop at `max_decoded_length`, each with a test. |

Known gaps:

- **No real AES file is in the corpus**, because no tool at hand writes them. AES-128
  and AES-256 are checked against vectors from OpenSSL and an independent Python
  implementation. Since phase 5.7, the corpus has AES-128 and AES-256 files
  written by qpdf, and every page of them decrypts.
- **Only the user password is checked.** Opening with the owner password, and the
  `/Perms` check of revisions 5 and 6, aren't done. Revision 6 passwords are used
  as UTF-8 without SASLprep, which only matters for some non-ASCII passwords.
  Since 0.2.4, the owner password opens files too (algorithms 7 and 12), checked
  on real files of revisions 2, 3, 4 and 6 and on a vector from an independent
  implementation. The `/Perms` check and SASLprep are still missing.
- **The `/Crypt` stream filter** isn't supported.
- **Repair can't read the object streams of an encrypted file**, because it doesn't
  decrypt. It only matters for files that are both encrypted and damaged.
- **A locked file with its page tree inside an object stream** can't be read until
  unlocked, since the object stream itself is encrypted.

### Phase 5 review

Checked against the completion criteria of phase 5, on the 31 PDFs of the
repository: the 13 of phase 4 and the 18 of the new generated corpus in
`crates/engine/tests/corpus`, made with ReportLab, Ghostscript, qpdf and a
small writer of its own (see its `MANIFEST.md`).

| Criterion | Result |
|---|---|
| `page_count` matches `pdf_oxide` and pypdf on the whole corpus | Met, and Poppler's `pdfinfo` too: wherever the references agree, the engine gives the same count. In the 3 files where they disagree, the engine agrees with the majority, or with `pdf_oxide` when pypdf and Poppler can't open the file. `tests/corpus.rs` repeats the comparison in every `cargo test`. |
| Deep, unbalanced and cyclic trees, and trees with a wrong `/Count` | Met: unit tests for each, property tests with random trees, a 20,000-level tree, and a `document` fuzz target that ran 192,000 inputs without a failure. |
| Page attributes | Met: the media box, crop box and rotation of 283 pages match pypdf. |

The published `page_count` switched to the engine in 0.2.0, **without a fallback
to `pdf_oxide`**, as the project owner decided on 2026-11-06: a PDF the engine
can't read is fixed in the engine. Its errors keep their exception types, with
new messages.

Known gaps:

- **Speed on large files.** The engine reads every page object, while `pdf_oxide`
  seems to read only the root's `/Count`. Measured with release builds, a 3-page
  file takes 0.08 ms against 0.10 ms, but 500 pages take 3.7 ms against 1.0 ms,
  and 1000 pages in object streams 5.2 ms against 0.7 ms. About 2.6 µs go into
  parsing each object, so the lexer and parser are the place to speed up, which
  phases 6 to 8 will need anyway.
- **A locked file with its page tree in an encrypted object stream** can't be
  counted without its password, as the phase 4 review says. `page_count` raises a
  `ValueError` that says so, as `pdf_oxide` did.
- **An encrypted file with its information dictionary held by the trailer**, not
  as an indirect object, gives no information, since the resolver only decrypts
  indirect objects.
- **`tests/damaged.pdf`**, whose page tree object is destroyed, can't be read. No
  reference reader can read it either. Rebuilding a page tree from loose
  `/Type /Page` objects, as some readers do, isn't done. Since 0.2.5, it is:
  when the root of the page tree is destroyed, `rebuild_pages` takes every
  `/Type /Page` object in file order, with what it inherits from the nodes that
  survive, and keeps unreadable page objects as damaged pages. The order is a
  guess, which the `PageTreeRebuilt` diagnostic says. A file with no catalog at
  all isn't rebuilt yet.
- **Hybrid files** are still only tested with files written by the tests.

### Phase 6 review

Checked against the completion criteria of phase 6, on the corpus of
`crates/engine/tests/corpus`, which got 8 `fonts-*` files for this phase:
written by ReportLab, cairo, Ghostscript, Poppler and `generate.py` with fontTools,
in Latin, Greek, Cyrillic, Chinese, Japanese, Korean, Hebrew and Arabic scripts,
with the standard 14 fonts, TrueType and CID fonts, and fonts without ToUnicode.
pdfminer is the reference, since it exposes the text and width of each code;
`compare.py` writes what it reads to `tounicode.tsv`, `fonts.tsv` and
`composite.tsv`, and `tests/corpus.rs` checks the engine against them.

| Criterion | Result |
|---|---|
| Each encoding | Met: the five tables were transcribed from Annex D and checked code by code against Adobe's AFM files and pdfminer's table. They differ from pdfminer only at WinAnsi code 173, where the engine follows note 6 of Annex D. |
| ToUnicode with `bfchar` and `bfrange` | Met: the 708 mappings of the corpus's ToUnicode CMaps are the same as pdfminer's, and the 995 of 28 more CMaps written by the same tools. A `cmap` fuzz target reads CMaps as ToUnicode and CID CMaps. |
| CID fonts with Identity-H | Met: the 133 CIDs of the 5 composite fonts match pdfminer's text and widths. |
| Fonts without ToUnicode | Met: `fonts-no-tounicode.pdf` has a TrueType CIDFont and a symbolic TrueType font whose text is only in their programs. The engine reads the 42 codes; pdfminer reads the CIDFont's, and PyMuPDF and pypdf neither. |
| The codes of each font map like the reference, at the percentage set by the project owner (99%, set on 2026-11-08) | Met, counting where the reference is right: the 48 fonts of the corpus read without diagnostics, and 5705 texts and 4728 widths of simple fonts are the same as pdfminer's. pdfminer differs in 1223 texts and 440 widths, all in five documented places where it departs from the standard: it reads Symbol and ZapfDingbats with the standard encoding (353 texts and 352 widths; pypdf reads them as the engine does), gives WinAnsi code 173 a space (21 and 8), names the unused codes of symbolic TrueType fonts without `/Encoding` and misreads the codes of `fonts-no-tounicode.pdf` (849 texts), replaces widths of 0 with the font's metrics (67 widths) and lacks the `Euro` glyph in its metrics (13 widths). Against pdfminer as it is, 82% of the texts and 91% of the widths agree. |

Reading a font takes 0.3 µs for a standard 14 font, about 20 µs for a composite
font of cairo and 230 µs for a TrueType font of ReportLab, whose compressed
ToUnicode CMap of 128 entries takes most of it, measured with release builds.
Fonts are read once per document, so this matters less than the parser's speed.

Known gaps:

- **Predefined CMaps other than Identity and Unicode**, such as `90ms-RKSJ-H` or
  `GBK-EUC-H`, and the CID to Unicode tables of Adobe's character collections,
  need Adobe's CMap data, several megabytes. Fonts that use them fall back to
  `Identity-H` with a diagnostic, and get their text only from a ToUnicode CMap.
- **CFF font programs** (`/FontFile3` with `Type1C` or `CIDFontType0C`) aren't
  read, so their built-in encodings and glyph names aren't used.
- **MacExpertEncoding** isn't supported: it falls back to the built-in encoding.
- **Vertical metrics** (`/W2`, `/DW2`) aren't read; phase 7 will need them for
  vertical text.
- **The corpus has no PDF written by Word or LaTeX**, the main writers of
  symbolic TrueType fonts and embedded Type 1 fonts with their own encodings.
  Those cases are covered by unit tests and `fonts-no-tounicode.pdf`.

### Phase 7 review

Checked against the completion criteria of phase 7. It was built in nine
steps, each with its own commit on `engine/phase-7`:

| Step | What it added |
|---|---|
| 7.1 | `ContentParser`: operators and their operands, inline images as one operation, and damaged syntax skipped with a diagnostic. |
| 7.2 | `Matrix` and `GraphicsStack`: `q`, `Q` and `cm`, with at most 1024 saved states. |
| 7.3 | `TextState` and `TextObject`: the text state parameters, the moves of `Td`, `TD`, `T*` and `Tm`, the text rendering matrix, and `Font`, one type over simple and composite fonts. |
| 7.4 | `Interpreter`: runs a page and gives each glyph of `Tj`, `TJ`, `'` and `"` with its text rendering matrix, font, size, text and width; `gs` with `/Font`; fonts read once per interpreter; `Limits::max_content_operations`. |
| 7.5 | Vertical text: `/W2` and `/DW2`, the vertical origin and the vertical width. |
| 7.6 | Form XObjects: their `/Matrix` and resources, cycles and forms nested more than 32 deep skipped, and states a form leaves saved dropped with it. |
| 7.7 | Marked content: `BMC`, `BDC` and `EMC`, with `/MCID`, `/ActualText` and `/Properties`. |
| 7.8 | Whole pages: `/Contents` arrays, streams that can't be read, locked files; the `content` fuzz target, and the `document` target running pages too. |
| 7.9 | `glyphs.tsv`, the corpus file `content-operators.pdf`, and this review. |

| Criterion | Result |
|---|---|
| Each operator | Met: `tests/content_operators.rs` reads every operator of Annex A, and `tests/interpreter.rs` checks each graphics state and text operator, with spacing, scaling, rise, leading, rotation, `gs`, compatibility sections and wrong operands. |
| Nested and recursive XObjects | Met: `tests/xobjects.rs` has forms in forms, forms that paint themselves directly and through another form, a chain of 50 forms and forms that paint the next one ten times over six levels, which stop at the operation limit. |
| Truncated content | Met: content cut inside a string, an array or an inline image, compressed content cut short, streams that can't be decoded and contents that aren't streams keep what can be read, in `tests/content_operators.rs` and `tests/page_content.rs`. |
| Every glyph in the corpus has its position, font and size | Met: the 6748 glyphs of the first 10 pages of 41 files have the same font, size and origin as in pdfminer, within 0.01 points. pdfminer departs from the standard in four places that the corpus reaches, where PyMuPDF places the glyphs as the engine does, so `compare.py` corrects them: `"` doesn't move to the next line, the character spacing doesn't follow the last glyph of a string, an `ExtGState` doesn't set the font, and forms start with a new text state. The width of 29 glyphs differs only where the phase 6 review documents that pdfminer's metrics depart from the standard (the `Euro` of the standard 14 fonts), and those glyphs move the rest of their line by the difference. The 101 glyphs of page 3 of `tests/page_error.pdf` are left out: a damaged byte in its page dictionary makes it a damaged page, as ozaru reads it today. |

Fuzzing: `content` ran 257,876 inputs and `document` 140,431, 10 minutes each,
without a failure. libFuzzer marked one `content` input as slow while the
machine was busy; run again, it takes 1 ms.

Running every page, fonts included, with a release build:

| File | Time | Per glyph |
|---|---|---|
| `report.pdf`, 3 pages | 0.12 ms | 0.58 µs |
| `many-pages.pdf`, 500 pages | 8.0 ms | 1.08 µs |
| `fonts-reportlab-ttf.pdf`, TrueType fonts | 0.59 ms | 3.77 µs |
| `fonts-cairo-cjk.pdf`, CID fonts | 0.27 ms | 1.27 µs |

The times include opening the document, 1.6 ms of the 8.0 for
`many-pages.pdf`, and reading each font once: most of the time of
`fonts-reportlab-ttf.pdf` goes to its compressed ToUnicode CMaps, as the phase
6 review found. `cargo bench -p ozaru-engine -- content` measures it.

Known gaps:

- **Type 3 glyphs aren't run**: a Type 3 glyph is placed with its width, but
  what its procedure paints isn't followed, so text drawn inside one isn't
  found.
- **Clipping isn't applied**: glyphs outside the clipping path or the
  `/BBox` of a form are listed like the others. Phase 9 may need it to leave
  out hidden text.
- **Optional content isn't followed**: text in a hidden layer, `/OC` in
  marked content or `/OC` of a form, is listed as visible. (Followed since
  0.16.0: see "Layers (0.16.0)".)
- **Annotations aren't run**: the appearance streams of form fields and
  other annotations aren't part of a page's content.
- **Images are skipped**: image XObjects and inline images are read but not
  decoded, which is phase 10.
- **Diagnostics of a content stream** are reported at the start of its data
  in the file, not where the problem is, since the stream is decoded first.
- **Vertical text is compared with pdfminer on one font only**, in
  `content-operators.pdf`; the corpus has no Japanese or Chinese text written
  vertically by a real writer.

### Phase 8 review

Checked against the completion criteria of phase 8, the migration criteria of
section 5. It was built in seven steps, each with its own commit on
`engine/phase-8`:

| Step | What it added |
|---|---|
| 8.1 | `text::characters`: the text of each glyph, where it starts and ends, its direction and size; `/ActualText` in place of the glyphs of its sequence; a glyph painted over itself kept once. |
| 8.2 | `text::lines`: characters on one baseline, within half an em of the line's first character, so superscripts and the cells of a table row stay on the line. |
| 8.3 | `text::needs_space`: a gap of 0.15 em or more between two characters is a space. |
| 8.4 | `text::page_text` and `text::document_text`: lines joined by line feeds, an empty line between paragraphs, text outside the visible area left out, and what kept each page from being read. |
| 8.5 | The text of ozaru 0.1.7, pypdf and PyMuPDF for each file in `tests/corpus/text`, and the comparison in `tests/corpus.rs`. |
| 8.6 | `extract_text` on the engine, and `pdf_oxide` removed. |
| 8.7 | The speed table of the README, the fuzz targets and benchmarks of text, and this review. |

| Criterion | Result |
|---|---|
| Zero panics and zero timeouts on the corpus | Met: every page of the 43 PDFs of the repository runs, and fuzzing with the text of each page, 582,445 inputs of `content` and 114,657 of `document` in 10 minutes each, found no failure. |
| Normalized text with a similarity of 0.98 or more to the reference, on at least 95% of the documents | Met: 39 of the 41 files that a reference reads, 95%, are 0.98 alike or more to one of them, once whitespace is normalized; 30 of the 36 that ozaru 0.1.7 reads give the same text, byte for byte. The other two are where the references are wrong: `fonts-no-tounicode.pdf`, whose text only the font programs give, as phase 6 found, and `fonts-cairo-rtl.pdf`, whose right-to-left words the engine reads from their `/ActualText` and the references letter by letter, backwards. `tests/damaged.pdf` has a destroyed page tree: only the engine gives its text. |
| No corpus document loses a page that the published version reads | Met: every page with text in ozaru 0.1.7 has text in the engine. The pages that both leave empty, like two of `sizes-and-rotations.pdf`, have their only line outside the crop box. |
| The documentation examples give the same output | Met: `tests/test_docs_src.py` runs them all. |

What the switch changes for users is in the changelog: files with a
destroyed page tree give their text, pages without content no longer warn,
text outside the page is left out, and spaces and empty lines may change in a
few files.

How the text is put together, and why, as it was tuned on the corpus:

- **Lines in the order they were painted**, not sorted by height: ozaru 0.1.7
  keeps the columns of a page apart, and sorting by height would mix them.
- **An empty line between paragraphs** where the gap to the next line is over
  1.3 times the lower quartile of the gaps of the page and 1.5 times the size
  of its text, with the same size on both lines, so a heading isn't a
  paragraph of its own: the rule that gives the empty lines of ozaru 0.1.7 in
  the corpus.
- **Text outside the crop box is left out**, character by character, as
  viewers, ozaru 0.1.7 and PyMuPDF do: `sizes-and-rotations.pdf`,
  `inherited-attributes.pdf` and their copies have a line above the top of
  some pages.

Extracting the text of every page, with a release build: 0.15 ms for
`report.pdf` (3 pages), 9.6 ms for `many-pages.pdf` (500 pages) and 0.30 ms for
`fonts-cairo-cjk.pdf`, `cargo bench -p ozaru-engine -- text`. From Python,
against ozaru 0.1.7, pypdf and PyMuPDF, the README has the table, made with
`benches/compare_libraries.py`.

Known gaps:

- **Reading order** is the order of painting: columns painted line by line
  across the page, and words written right to left, come out in that order.
  Phase 9 puts them in reading order.
- **Hyphenation** is kept: a word broken at the end of a line stays broken.
- **Spaces** come from a fixed gap of 0.15 em. Text with very wide letter
  spacing gets a space between letters, as in pdfminer.
- **Text of Type 3 glyphs, annotations and hidden layers** is as phase 7
  leaves it: Type 3 procedures and annotations aren't run, and hidden layers
  are read.

### Phase 9 review

Checked against the completion criteria of phase 9. It was built in eight
steps on `engine/phase-9`, released in two parts: 0.3.2 (9.1, 9.2 and
`extract_words`) and 0.3.3 (the rest).

| Step | What it added |
|---|---|
| 9.1 | `Font::extent`: how far glyphs reach above and below the baseline, from `/Ascent` and `/Descent`, the Adobe metrics of the standard 14 fonts, or `/FontBBox`; `Glyph::corners` and the box of each `TextChar`. |
| 9.2 | `text::line_words`, `page_words` and `document_words`: words with boxes, line by line; `words.tsv`, PyMuPDF's words of the corpus. |
| 9.3 | `text::page_blocks` and `document_blocks`: paragraphs, headings and pieces of a page that stand apart, with the line breaks of `page_text`. |
| 9.4 | `text::read_columns`: columns painted row by row, cut at their gutters and read one after the other. |
| 9.5 | `text::reading_order`: right-to-left text in reading order, with rule L2 of the Unicode Bidirectional Algorithm and `unicode-bidi`; `fonts-pango-rtl.pdf`. |
| 9.6 | Tests of vertical text as lines, words and blocks. |
| 9.7 | `extract_words` and `extract_blocks` in Python, with `Word` and `Block`. |
| 9.8 | Fuzzing of blocks, the speed check and this review. |

| Criterion | Result |
|---|---|
| Coordinates match PyMuPDF's within a tolerance | Met: the 1,252 words of the corpus that both read the same are where PyMuPDF puts them, within half a point along the text. With embedded fonts the boxes are the same; with the standard 14 fonts, which PyMuPDF replaces with its own and measures with their metrics, the engine's boxes are inside PyMuPDF's, as tall as Adobe's metrics say. On the user's 17 PDFs, 21,953 of PyMuPDF's 21,955 words are found, 21,943 of them within half a point. |
| The order is correct on the layout corpus | Met: two and three columns painted row by row, a heading over columns, shorter columns, and tables of short and long cells (`tests/text_columns.rs`); Hebrew and Arabic painted either way, with numbers and Latin words (`tests/text_word.rs`, and `fonts-pango-rtl.pdf` read exactly); vertical Japanese in columns (`tests/text_vertical.rs`). The text of every corpus file and of the user's PDFs is the same as before, but for the right-to-left lines of `fonts-cairo-rtl.pdf`. |
| Tests: two columns, simple tables, Arabic and Hebrew, vertical CJK | Met, as above. |

Decisions, and why:

- **Boxes as tall as the font says**, from its descent to its ascent, as
  PyMuPDF does, not the box of each glyph's outline: it needs no font program,
  and it is the same for every letter of a line. Fonts that declare a large
  extent, as LibreOffice writes them, get tall boxes, as in PyMuPDF.
- **Coordinates from the top left corner of the crop box, unrotated**, as
  PyMuPDF measures them, so that its users find the same numbers.
- **Columns only when sure**: a gutter through at least four lines, text on
  both sides of every line but the last ones, and prose, a median of four
  words or more on each side. A real two-column table of long cells in one of
  the user's PDFs is why the rows must all be full: a cell of several lines
  leaves the others empty beside it.
- **Right-to-left lines are read as seen**, from left to right, as PyMuPDF
  does. `fonts-cairo-rtl.pdf` paints its letters in reading order from left to
  right, so the page shows them backwards and the engine reads what is seen.
  What is ambiguous on the page stays so: in "שלום עולם 2026 ok", "2026 ok" and
  "ok 2026" look the same.
- **WinAnsiEncoding's unused codes are bullets** (Annex D.2, note 6), found
  with the user's PDFs: ReportLab writes bullets as code 127.

Extracting the text of every page, with a release build: 0.16 ms for
`report.pdf`, 9.4 ms for `many-pages.pdf` and 0.32 ms for
`fonts-cairo-cjk.pdf`, `cargo bench -p ozaru-engine -- text`: 3% to 5% more
than in 0.3.2, for the columns and the directions each line is checked for.

The `document` fuzz target also puts the blocks of each page together and
checks that every word is inside its block: 21,777 inputs in 10 minutes, from
the PDFs of the corpus, found no failure.

Known gaps:

- **Columns painted in other orders**, such as the right column first, come in
  the order they are painted.
- **Headings in the same size as their text**, set apart only by a bold font,
  are in the block of the paragraph under them.
- **Mirrored characters** in right-to-left text, such as parentheses, are kept
  as they are drawn.
- **Hyphenation, Type 3 glyphs, annotations and hidden layers** are as phase 8
  left them.

### Phase 10 review

Checked against the completion criteria of phase 10. It was built on
`engine/phase-10` and released in four parts, each something users could use:
0.4.0 (images and JPEG), 0.4.1 (color spaces), 0.4.2 (fax and masks) and 0.4.3
(XMP).

| Part | What it added |
|---|---|
| 10.1 | The images a page paints, image XObjects and inline images, with the matrix that places them (`PlacedImage`); `images::read_image`, with the abbreviations of inline images written out and every filter decoded but the image filter at the end. |
| 10.2 | Tiling patterns run once on a page, for the images they paint, as ONLYOFFICE writes them, from the default space of their content. |
| 10.3 | `images::image_file`: JPEG and JPEG 2000 as the PDF has them; a PNG writer of the engine's own, with `miniz_oxide`. |
| 10.4 | `images::read_color_space` and `images::pixels`: gray, RGB, CMYK, calibrated spaces, ICC by its components, Lab, palettes, 1 to 16 bits, `/Decode` and stencil masks. |
| 10.5 | `filters::decode_ccitt`, from ITU-T T.4 and T.6, and the masks of images, `/SMask` and `/Mask`, as the alpha of their PNG files. |
| 10.6 | `document::read_xmp`, with an XML reader of its own, and `metadata` completed from XMP. |
| 10.7 | `extract_images`, `Image` and `Metadata.xmp` in Python, with a tutorial and `docs/assets/brochure.pdf`. |
| 10.8 | `images.pdf` and `images.tsv` in the corpus, the `ccitt` and `xmp` fuzz targets, images and XMP in the `document` one, and this review. |

| Criterion | Result |
|---|---|
| The images in the corpus match the reference pixel for pixel, for the supported formats | Met: `images.tsv` has a CRC-32 of the pixels PyMuPDF decodes for the 36 images of the corpus, and the engine's are the same, JPEG files byte for byte, but for two kinds the review below explains: one CMYK image, which PyMuPDF turns into RGB with color management, and three Group 3 fax images of byte-aligned lines, which MuPDF misreads and the engine reads as their twins of the same pixels. On the user's PDFs, every image is in PyMuPDF's place, and the palette images are the same pixel for pixel. |

Decisions, and why:

- **JPEG and JPEG 2000 are given as they are**, without decoding them: exact,
  fast and without a dependency. A JPEG decoder, which the design allows, is
  left for rendering, which needs pixels. They come without their masks.
- **CMYK and ICC colors become RGB without a color profile**, with the formula
  of section 10.4.2: a color management module would be a large dependency.
- **A PNG writer and a fax decoder of the engine's own**, from the PNG
  specification and ITU-T T.4 and T.6, with no dependency but `miniz_oxide`,
  which the engine already had.
- **Tiling patterns are run once on a page**, without repeating their cells
  or clipping them to the area they fill: a single cell is what writers that
  paint images this way use.
- **Images only in the soft masks of graphics states aren't listed**: they
  are masks, not pictures. PyMuPDF lists them.
- **Damaged images can't make gigabytes**: their pixels are at most sixteen for
  each byte of data, and eight million more.
- **XMP completes /Info**, which comes first, as most readers do.

Speed, from Python, against PyMuPDF on the user's PDFs: `extract_images` takes
26 ms for `Constructor.pdf` (142 images), against 136 ms, 39 ms for
`Lideres.pdf`, against 847 ms, and 77 ms for `Nuevos.pdf`, which has palette
images to write as PNG files, against 941 ms.

Fuzzing found no failure: the `ccitt` target ran 2,391,556 inputs in 5
minutes, `xmp` 2,088,292, and `document`, which also reads the first images of
each page and the XMP of each file, 11,669 to 17,004 in each run of 5 minutes,
from the PDFs of the corpus.

Known gaps:

- **JBIG2** images and images in `/Separation` and `/DeviceN`, whose colors
  need functions, have no file. Rendering, phase 12, brings functions.
- **JPEG images keep their CMYK or YCCK colors and come without their masks**,
  as the PDF has them. Closed in 0.6.2: those with a mask or in CMYK are
  decoded and written as PNG.
- **An image painted many times** is in Python once for each time, with its
  data each time.
- **XMP** is read for the properties of `/Info` only; the rest is in its XML.

### Phase 11 review

Checked against the completion criteria of phase 11. It was built on
`engine/phase-11` and released in four parts, each something users could use:
0.5.0 (`rotate`), 0.5.1 (`extract_pages` and `split`), 0.5.2 (`merge`) and
0.5.3 (incremental updates).

| Step | What it added |
|---|---|
| 11.1 | `writer::write_object`, `write_dictionary` and `write_indirect`: every object as PDF syntax that reads back the same, reals without exponents, strings in the form they were read, names with `#xx` escapes. |
| 11.2 | `writer::FileWriter`: whole files, with a classic cross-reference table and a linked list of free entries, or with `Layout::Compressed`, object streams of 100 objects and a cross-reference stream. |
| 11.3 | `writer::Editor`: the objects changed or added, kept apart from the open document, and `save`, which writes the objects reached from the catalog and `/Info`, numbered again from 1, streams as they are, in the layout of the original. Damaged page trees are rebuilt flat, and pages get the `/MediaBox` and `/Resources` they lack. `rotate_page`, and `rotate` in Python. |
| 11.4 | `Editor::select_pages`: pages kept, moved and repeated; pages left out aren't written, references to them become null, and the catalog entries that point at pages are removed. `extract_pages` and `split` in Python. |
| 11.5 | `Editor::import_pages`: pages of other documents with everything they use, each object copied once. `merge` in Python. |
| 11.6 | `Editor::save_incremental` and `FileWriter::update`: the original bytes, the objects changed and a section with `/Prev`, a table or a stream as the file's last one. `rotate(incremental=True)` in Python. |
| 11.7 | The Python functions, each in its part, with a tutorial page, the API reference and examples. |
| 11.8 | The `write_object` and `save` fuzz targets in CI, external checks and this review. |

| Criterion | Result |
|---|---|
| Read, write and read again without losing information | Met: every PDF of the repository gives the same pages, boxes, rotation, text, images and information after saving, after reversing its pages, after being joined behind another PDF, and, when it isn't encrypted or damaged, after an incremental update (`tests/writer_save.rs`). Saving a saved file gives the same bytes. |
| Validation with external tools, in tests only | Met: qpdf (through pikepdf), MuPDF and pypdf open every file the engine wrote from the repository and from the user's PDFs, saved, rotated, split into 268 files, joined two by two and all together, 3,147 pages, and updated incrementally. They only warn about the damage the originals already have: corrupt Flate data in `damaged.pdf`, broken objects in `damaged-page.pdf` and `page_error.pdf`, the fax images MuPDF misreads in `images.pdf`, and a font without embedding in `content-operators.pdf`. |
| The documents it produces open without errors in the reference readers | Met, as above. |

Decisions, and why:

- **A new file has only what its document uses**, numbered again from 1,
  as qpdf and PyMuPDF with garbage collection do: objects left over from
  earlier edits go, and a page taken alone takes only what it uses.
- **Streams are copied as they are**, still compressed: exact and fast. A
  file is saved in the layout of its original, with object streams if it had
  them, so it doesn't grow.
- **Encrypted documents are saved decrypted**, as pypdf and `qpdf --decrypt`
  do; the password was needed to open them. Incremental updates of encrypted
  files are an error until phase 12 brings encryption.
- **Pages taken from a document leave its outline, forms, named destinations,
  structure tree, page labels and article threads behind**: they point at
  pages by their place or object, and would point at the wrong ones. Scripts
  and embedded files stay.
- **References to pages not saved become null**, so links, annotations and
  outlines can't pull the content of other pages into a file.
- **An incremental update follows the file's last section**: a table after a
  table, a stream after a stream. Its first identifier stays and the second
  changes, as the standard asks.
- **Incremental updates aren't faster here**: a full save copies streams
  without decoding them, so both take about as long. What they give is the
  original bytes, and with them digital signatures.

Speed, from Python, against PyMuPDF and pypdf on the user's PDFs: `rotate`
takes 6 ms for `Constructor.pdf`, against 7 and 96 ms, and 4 ms for
`many-pages.pdf`, against 29 and 132 ms; `split` of `Lideres.pdf` into its 41
pages takes 30 ms, against 61 and 238 ms, and of `many-pages.pdf` into 500
files 255 ms, against 4,759 and 264 ms; `merge` of the three Amway PDFs, 10 MB,
takes 34 ms, against 36 and 580 ms, for a file of the same size.

Fuzzing found no failure: `write_object` ran 1,909,465 inputs in 2 minutes,
and `save`, which saves each input with its first page turned, pages left out,
moved and repeated, the pages of a second copy imported, and an incremental
update, 4,022 in 5 minutes, from the PDFs of the corpus.

Known gaps:

- **Bookmarks, forms, named destinations, page labels and structure tags**
  are left out when pages are selected or imported.
- **Incremental updates of encrypted or damaged files** aren't possible yet.
- **A damaged page is saved empty**: where MuPDF recovers some of its content,
  as in `page_error.pdf`, the engine can't read it.
- **Saved files aren't linearized**, so they lose the fast web view of a
  linearized original.

### Performance work (0.2.1)

`crates/engine/benches/engine.rs` measures the engine with the standard
library only: `cargo bench -p ozaru-engine`. The baseline, on the development
laptop with a release build, before any optimization:

| Measurement | Time |
|---|---|
| Lexer, `many-pages.pdf` | 0.037 µs per token |
| Parser, one page dictionary | 1.8 µs |
| Resolver, every object of `many-pages.pdf` | 3.0 µs per object |
| `Document::open`, `report.pdf` (3 pages) | 27 µs |
| `Document::open`, `many-pages.pdf` (500 pages) | 3.0 ms |
| `Document::open`, `balanced-tree-compressed.pdf` (1000 pages) | 4.4 ms |

The median varied by 10 to 20% between runs, so the benchmark now reports the
fastest run, which varies by about 1%.

Results for 0.2.1, each change measured and committed on its own:

| Change | Effect |
|---|---|
| Keyword tokens point into the input instead of being copied | Lexer about 20% faster |
| Names of up to 22 bytes are stored inline | Allocations of a page dictionary from 19 to 8; documents about 17% faster |
| Integers of up to 18 digits are read in one pass | Lexer about 7% faster |
| Page attributes are read in place | `many-pages.pdf` about 10% faster |
| The cross-reference table is built at once | `Resolver::open` from 168 to 80 µs |
| A cache reserved up front in the resolver | No measurable effect, dropped |

`page_count` from Python, against ozaru 0.1.7 (`pdf_oxide`) and pypdf 7.0.0:

| File | 0.1.7 | 0.2.0 | 0.2.1 | pypdf |
|---|---|---|---|---|
| `report.pdf` (3 pages) | 0.094 ms | 0.080 ms | 0.066 ms | 0.63 ms |
| `many-pages.pdf` (500 pages) | 0.86 ms | 3.63 ms | 2.24 ms | 63 ms |
| `balanced-tree.pdf` (1000 pages) | 0.87 ms | 4.02 ms | 2.50 ms | 90 ms |
| `balanced-tree-compressed.pdf` (1000 pages) | 0.74 ms | 5.19 ms | 3.94 ms | 61 ms |

The project owner chose to release this and come back to the parser later,
since the engine is already much faster than pypdf. What is left is spread
through the core of the parser: moving large `Result`s between functions,
lookahead in a `VecDeque`, and dictionaries and arrays that grow one entry at a
time. `pdf_oxide` seems to read only the root's `/Count`, so matching it means
reading each page in under about 1.5 µs. Phases 6 to 8 will need a faster
parser anyway.


### Phase 13 review

Checked against the completion criteria of phase 13.

| Criterion | Result |
|---|---|
| The annotations and fields of the corpus read as pypdf and MuPDF read them | Met: `annotations.tsv` (subtype, rectangle, flags, contents, URI and target page of 11 annotations) and `forms.tsv` (name, type, flags and value of the fields of 4 files) are written by `compare.py` from pypdf, and `tests/annotations.rs` and `tests/forms.rs` compare the engine with them. MuPDF reads the same values from the files the engine fills. |
| Filled forms open with the values visible in MuPDF | Met: `forms-filled.pdf`, filled by `fill_form`, is in the render comparison: MuPDF draws the appearances the engine wrote within 1.1 of 255 per sample of the engine's own drawing (text, a multiline box, a combo, a list with its selected line, a check box and a radio button). |
| Files saved with a password open with pypdf and MuPDF only with it | Met: `aes-256-by-ozaru.pdf`, made by `encrypt`, is in the corpus, and `compare.py` reads it with pypdf and the user password. By hand, pypdf and MuPDF accept the user and the owner password, refuse another, and MuPDF reads the permissions that were set. |
| No input makes any of it panic or take unbounded time or memory | Met by limits and fuzzing: annotations (100 000 per page), fields (100 000, 64 levels deep, cycles skipped), name trees (10 000 nodes), quadrilaterals and drawn annotations (5 000) are bounded, and the `annotations`, `forms` and `encrypt` fuzz targets run in CI with seeds, besides `render_page`, which draws annotations. Fuzzing found no failure in these. |

What was built, and how it was checked:

- **Annotations** (13.1): `/Annots` with what each has (rectangle, text, author, dates, color, flags, quadrilaterals), links to URIs and pages, also through named destinations (`/Dests` and name trees), and the `/AP /N` appearance, with the state `/AS` chooses. `render_page` fits each appearance to its rectangle as algorithm 8.1 says; hidden and no-view annotations and pop-ups aren't drawn. Symbol and ZapfDingbats keep their own encoding whatever `/Encoding` says, as widgets declare WinAnsi on them.
- **Forms** (13.2): the field tree with what fields inherit, kinds, flags, options and widgets; filling sets `/V` and draws the appearance again from `/DA`, `/MK` and `/Q`, with wrapped multiline text, password dots, selected lines of lists, and check boxes and radio groups by their states (a check box without drawings gets them). Values the field can't hold are refused with nothing saved.
- **Encryption** (13.3): the standard security handler, revision 6, AES-256 (PDF 2.0): the keys, salts and vectors come from random bytes the caller gives (Python's `os.urandom`), since the engine has no source of its own. The file is written whole in a classic layout, because each object is encrypted on its own.

Known gaps, for later:

- **Fill** draws text only with Western European characters (others show as `?`) and with the form's own fonts or Helvetica, doesn't recalculate fields or run formats, and doesn't sign.
- **Annotations** without an appearance aren't drawn (links, and markup that depends on the viewer to draw it); text of annotations isn't part of the text of a page.
- **Encrypt** only writes AES-256: RC4 and AES-128 aren't offered, and public-key security isn't read or written.
- **Incremental updates** of encrypted files aren't possible.

## 5. Migration strategy

1. **Phases 1 to 4:** the engine grows on its own, as a workspace crate, and isn't
   included in the wheels.
2. **Phases 5 to 8:** a comparison test reads each corpus PDF with `pdf_oxide` and
   with the engine, and compares the results. pypdf and PyMuPDF are also used as
   references, but only in tests and never as distributed dependencies.
3. **Engine switch:** one function at a time, in this order:
   1. `page_count`, at the end of phase 5. Done in 0.2.0, with no fallback to
      `pdf_oxide`.
   2. `extract_text`, at the end of phase 8. Done for 0.3.0.
   3. Once the last use is gone, `pdf_oxide` is removed from `Cargo.toml`. Done
      with `extract_text`, for 0.3.0.

   **Proposed criteria** for switching `extract_text`:
   - Zero panics and zero timeouts on the corpus.
   - Normalized text with a similarity of 0.98 or more to the reference, on at least
     95% of the documents.
   - No corpus document loses a page that the published version reads.
4. **Release:** each engine switch is a `0.x.0` version with a clear changelog note,
   because spaces and line breaks may change.

The current public API (`extract_text`, `page_count` and `PageWarning`) is kept
throughout the migration.

## 6. First milestone: syntax parser

**Scope:** phase 1 only. Turn bytes into direct `Object`s, without xrefs, streams or
indirect objects (`n g R` references are recognized). Nothing is exposed in Python.

### Files

```text
crates/engine/
├── Cargo.toml              edition 2024, no dependencies
├── src/lib.rs              #![forbid(unsafe_code)], public modules
├── src/base/error.rs       Error { kind, offset }, ErrorKind
├── src/base/limits.rs      Limits { max_depth, max_string_length, ... }
├── src/syntax/mod.rs
├── src/syntax/token.rs     Token and its byte range
├── src/syntax/lexer.rs     Lexer<'a> over &[u8]
├── src/syntax/object.rs    Object, PdfString, Name, Dictionary, ObjectId
├── src/syntax/parser.rs    parse_object(&[u8], Limits) -> Result<ParsedObject>
├── tests/                  one file per module, apart from the code
└── fuzz/fuzz_targets/parse_object.rs
```

### Behavior, following ISO 32000-2 §7.2–7.3

| Element | Rules |
|---|---|
| Whitespace | NUL, HT, LF, FF, CR and SP. An EOL can be CR, LF or CR+LF. |
| Delimiters | `( ) < > [ ] { } / %` |
| Comments | From `%` to the end of the line, ignored. |
| Booleans and null | `true`, `false` and `null`. |
| Numbers | `123`, `-17`, `+5`, `0.5`, `.5`, `4.`, `-.002`. An integer overflow is an error, not a truncated value. |
| Literal strings | Nested parentheses, escapes `\n \r \t \b \f \( \) \\` and octal `\d`, `\dd` and `\ddd`. A backslash before an EOL continues the line. An unescaped EOL is normalized to LF. |
| Hexadecimal strings | Whitespace is ignored. With an odd number of digits, a 0 is appended. A non-hex character is an error. |
| Names | `/Name`, with `#xx` escapes. `/` alone is a valid empty name. |
| Arrays and dictionaries | Nesting is limited by `max_depth`, capped at `Limits::MAX_DEPTH` (1000): dropping, cloning or printing a deeper object would recurse and could overflow the stack. The parser itself uses an explicit stack, not recursion. Dictionary keys must be names, and a repeated key keeps the last value, with a `DuplicateDictionaryKey` diagnostic. |
| References | `n g R` is recognized with a two-token lookahead. |

### Completion criteria

| Criterion | How it's checked |
|---|---|
| Each rule in the table above has at least one test | Review of the files in `tests/` |
| No panic on random bytes | A property test over 100,000 inputs |
| Line coverage of 90% or more in `syntax/` | `cargo llvm-cov` |
| Fuzzing without failures | 1 hour locally and 60 seconds in every CI run |
| Limits work | Tests with 10,000 levels of nesting and huge strings that give an error without overflowing the stack |
| No `unsafe` and no dependencies | `#![forbid(unsafe_code)]` and `cargo tree` |
| The wheels don't change | The Python layer doesn't depend on the engine yet |
| CI | `cargo test`, `cargo clippy -D warnings` and `cargo fmt --check` for the workspace, on Linux, macOS and Windows |

### Out of scope for this milestone

Xref, indirect objects with `obj`/`endobj`, streams, filters, encryption and any
Python API.
