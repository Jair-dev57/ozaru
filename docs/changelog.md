# Changelog

## Unreleased

- Prevent comparison reports and highlighted copies from overwriting input paths,
  named input files or each other in a single call.
- Read a shared input stream once in `compare` and keep a snapshot of mutable
  buffers for later reports and highlighted copies.
- Detect IPv4 addresses before a port and keep trailing periods outside IP and email
  matches. Earlier checks could report `verified` while those values remained.
- Avoid reporting the final groups of a payment card as a phone number when groups
  are separated by multiple spaces.

## 0.20.0 (2026-12-29)

- Fix `redact_text` and `replace_text` on binary streams by reading the input once,
  including when the stream cannot rewind.
- Locate sensitive text candidates with `ozaru.find_sensitive`, `Document.find_sensitive`,
  `Page.find_sensitive` and `ozaru sensitive`. Includes hidden layers by default.
  Review email addresses, phone numbers, payment card numbers, IP addresses and custom formats.
- Remove sensitive text in bulk with `ozaru.redact_sensitive` and `ozaru redact-sensitive`.
  Scan hidden layers, combine overlapping boxes on the same row and report counts without matched values.
- Reopen a saved PDF with `verify_redaction` or `ozaru verify-redaction` to check for residual
  pattern matches. The report separates findings from incomplete checks and omits matched values.
- Locate solid rectangles painted over earlier glyphs with `audit_redactions` and
  `ozaru audit-redactions`. Report locations, glyph counts and incomplete checks without
  including the underlying text. Also available on documents and pages.
- Combine residual text checks and overlay auditing with `redaction_report` or
  `ozaru redaction-report`. Export a PDF summary and JSON locations tied to the same
  input digest without including matched text, custom masks or page previews.
- Use the same pinned Rust, LLVM and cargo-llvm-cov versions locally and in CI
  for the 90% line coverage check. Test custom mask boundaries and detector limits.
- Stop decoding malformed JBIG2 symbol dictionaries that could stall image extraction
  or rendering. The decoder reports damaged data and continues with other segments.

## 0.19.2

- Fix a false `changed_after` result when a validation update adds a DSS and updates
  `/ModDate` using a cross-reference stream. The stream's trailer reference to the same
  information dictionary now behaves like a traditional trailer. Certificate trust is unchanged.

## 0.19.1

- A linked index of text changes containing decimal digits in comparison reports. Use
  `TextChange.has_digits` in Python and omit the index with `number_index=False` or `--no-number-index`.
- Keep CLI JSON valid when also writing highlighted copies.

## 0.19.0

- Save one bookmarked, side-by-side PDF with `Comparison.report(output)` or `ozaru compare OLD NEW --report PDF`.
  Review changed pages, additions and removals together. Use `--visual` to include graphics.
- Both `report` and `highlight` can reuse binary streams after the caller closes them.

## 0.18.5

- New `ozaru.RichText`, an item for `ozaru.draw`: text in a box whose pieces change style. `runs` are `ozaru.Run`
  objects (`bold`, `italic`, `color`, `size`, `font`) and plain strings, or one string with `**bold**` and
  `*italic*` marks (`ozaru.markup` gives the runs). Lines break over all the runs, a word can change style inside,
  a line is as tall as its biggest piece, and `align` (with `"justify"`), `valign`, `line_height`, `overflow`,
  `fit` (the same factor for every size), `kerning` and `ligatures` work as for `TextArea`.
- The engine gains `writer::wrap_rich`, `RichLine` and `RichItem`; the fuzz target `text_wrap` also breaks rich text.
- Review of block 0.18: see `design/engine.md`.

## 0.18.4

- New `ozaru.replace_text(path, output, old, new)`: takes the old text out of the PDF for good (a redaction with
  no box) and writes `new` where it began, with the size, color, baseline and angle of the first letter, in a
  standard font like the old one (Helvetica, Times or Courier; bold and italic kept). `font`, `size` and
  `color` choose others, and the text shrinks to the old width unless `shrink=False`.
- `Redaction(..., text="REDACTED")` writes a label in the middle of the box after the content is removed, with
  `font`, `size` and `color` (white over a dark fill, black over a light one, by default).
- A `Match` tells how its text is written: `origin`, `line_end`, `size`, `font`, `bold`, `italic`, `serif`,
  `monospaced` and `color` (the color only from `ozaru.search`).
- In the engine, `TextMatch` has a `style` (`MatchStyle`) with where the first line starts and ends and the
  size, font, flags and color of its first letter.

## 0.18.3

- Asian fonts without a font file: `font="china-s"`, `"china-t"`, `"japan"` and `"korea"` in `Text`, `TextArea`,
  `text_width` and `measure_text` write Chinese (simplified and traditional), Japanese and Korean with the
  font every reader has (`STSong-Light`, `MSung-Light`, `HeiseiMin-W3` and `HYSMyeongJo-Medium`, with the
  `Uni*-UCS2-H` CMaps). The text extracts as written, and a text with no spaces breaks between characters in a
  `TextArea`. PyMuPDF and MuPDF read the files and draw the four scripts.
- `kerning=True` and `ligatures=True` for `Text`, `TextArea`, `text_width` and `measure_text`: the pair
  adjustments of the font (`GPOS` `kern` with pairs and classes, or the old `kern` table) and its `liga`
  ligatures (`fi`, `fl`, `ffi`, the longest first). A ligature extracts as its letters.
- In the engine: `writer::CjkFont`, `Canvas::text_cjk`, `Canvas::text_shaped`, `EmbeddedFont::shape`,
  `shaped_width`, `has_kerning`, `has_ligatures` and `units_per_em`. The fuzz target `font` also shapes text.

## 0.18.2

- New `ozaru.Shape`, an item for `ozaru.draw` that builds a path: `move_to`, `line_to`, `curve_to`, `quad_to`,
  `arc`, `close`, `polygon`, `rect`, `rounded_rect`, `circle` and `ellipse`, with any number of figures painted
  as one piece. Style: `fill`, `stroke`, `width`, `dash`, `opacity`, `even_odd` (a figure inside another is a
  hole), `cap`, `join` and `miter_limit`.
- In the engine, `Canvas` gains `fill_even_odd`, `fill_and_stroke_even_odd` and `set_miter_limit`.

## 0.18.1

- `TextArea(fit=True)` shrinks the size, from `size` down to `min_size` (4 by default), to the biggest at which
  the text fits its box. A text that already fits keeps its size.
- New `ozaru.measure_text(text, width=..., font=..., size=..., line_height=...)`: the lines a text breaks
  into in a box of that width, the width of the widest and the height they take, without drawing.

## 0.18.0

- New `ozaru.TextArea` item for `ozaru.draw`: text that fills a rectangle. Lines break at spaces to fit the
  width, new lines start paragraphs, long words break between letters, and `align` (left, center, right or
  justify), `valign` and `line_height` place them. A text that needs more lines than the box has room for is a
  `ValueError` that says how many it takes and how many fit, or, with `overflow="clip"`, the lines that fit
  are drawn. Standard fonts and TrueType files both work.
- On the same text and box, the lines break at the same words as PyMuPDF's `insert_textbox`, and start and end
  at the same places (to a tenth of a point) for every alignment. The space between lines differs: PyMuPDF uses
  about 1.47 times the size, `TextArea` 1.2 by default, and `line_height` changes it.
- In the engine, `writer::wrap` and `Align` do the layout with no PDF in it.

## 0.17.5

- `extract_images(path, data=False)` only locates the images: their place, size and color space from their
  dictionaries, without decoding them. It is as fast as reading the pages (about 27 ms on illustrated catalogs
  where the files take 130 to 800 ms), and 1.5 times faster than PyMuPDF's `get_image_info`.
- New fuzz targets `drawings`, `text_tree` and `fonts_inventory`, with seeds.
- Review of the block of extraction parity in `design/engine.md`, and its speeds in the speed page.

## 0.17.4

- New `ozaru.extract_fonts`, `Document.fonts` and `Page.fonts`: the fonts of a PDF as `Font` objects with their name,
  kind (`Type1`, `TrueType`, `Type0` and its descendant, `Type3`), encoding, whether they are embedded or a subset,
  their object number, the pages that use them (also through forms and patterns) and, for embedded fonts, the font
  file (`data`, `extension`, `save`). The files are byte for byte what PyMuPDF's `extract_font` gives, on every
  embedded font of the Amway catalogs and of the test corpus.

## 0.17.3

- `Image` now says how it is placed on its page, as PyMuPDF's `get_image_info` does: `matrix` (the same six
  numbers as its `transform`), `quad` (the four corners, turned as the image is), `rotation`, `flipped`,
  `display_size`, `dpi` (the resolution it has as placed, not the one it declares), `opacity`, `colorspace`,
  `bpc`, `mask`, `xref` and `inline`. On the Amway catalogs and the WhatsApp guide the matrix equals MuPDF's for
  every image both find.
- The opacity of the graphics state (`/ca`) is now followed when reading the images of a page.

## 0.17.2

- New `ozaru.extract_trace`: the trace of the text of a page, as PyMuPDF's `get_texttrace`. Every string the page
  shows in the order it was painted, with how (fill, stroke, invisible, clip), font, color, opacity, line width,
  direction, ascender, descender and each glyph with its code, origin and box, and its place among everything
  the page painted (the same count as `Drawing.sequence`). On `factura.pdf` and the WhatsApp guide it gives
  MuPDF's spans one for one.
- New `ozaru.extract_text_in(path, page, rect)`, the text inside a rectangle, and `ozaru.extract_text_between`,
  the text a mouse selection between two points gives, in reading order across lines. `Page.text_in` and
  `Page.text_between` do the same on an open document.

## 0.17.1

- New `ozaru.extract_dict`: the text of a PDF as a tree of pages, blocks, lines, spans and (with `chars=True`)
  characters, as PyMuPDF's `get_text("dict")` and `"rawdict"` give it. Every level has its box and its quad (the
  four corners, turned as the text is), spans have font, size, flags (italic, serif, monospaced, bold), color,
  ascender, descender and origin, and a line says its direction and whether it is vertical. New `extract_json`,
  `extract_html` (each line placed where it is, with its fonts and colors) and `extract_xml` (down to each
  character with its quad). On the Amway catalogs it finds the same characters at the same origins as MuPDF
  (99.7 %), with the same boxes for embedded fonts, and is faster than PyMuPDF's `rawdict` (about 1.3 to 3 times).

## 0.17.0

- New `ozaru.extract_drawings`, `Document.drawings` and `Page.drawings`: the vector graphics of a page, as
  PyMuPDF's `get_drawings` gives them. Each `Drawing` has its pieces (lines, curves and rectangles), the box
  around them, fill and stroke colors, opacities, the even-odd rule, the line (width, caps, joins, miter limit,
  dashes) and its place among everything the page painted. A fill and a stroke of the same path come as one
  drawing; patterns are flagged; clips, Type 3 glyphs and hidden layers are left out. On the Amway catalogs
  (1,302, 1,620 and 1,272 drawings) it finds the same drawings as MuPDF in 99.8 %, 99.5 % and 99.2 %
  of them, and reads them about 3 times faster than PyMuPDF (40 to 49 ms against 136 to 167 ms).

## 0.16.5

- New `ozaru.convert_to_pdfa` and `ozaru to-pdfa`: convert a PDF to PDF/A-1, 2 or 3 (level b, u or a), saving a
  copy that looks the same. It writes the XMP metadata from the document information, adds an sRGB output intent,
  embeds Helvetica, Times and Courier (and Arial, Times New Roman, Courier New) with the bundled Liberation fonts of
  the same metrics, takes out what PDF/A forbids (JavaScript and other actions, additional actions, attachments the
  part doesn't allow, transfer functions, hidden annotations, XFA, signatures that would no longer be valid...),
  compresses LZW streams with Flate, and checks the file written: `PdfaConversion` says what was changed and what
  remains (`report`). On veraPDF's 1,555 PDF/A-1b and 2b test files, veraPDF accepts 1,341 after the conversion,
  and the pages draw the same.
- `check_pdfa`, compared with veraPDF on its 1,555 PDF/A-1b and 2b test files, now fails none that veraPDF
  accepts: XMP metadata in UTF-16 and UTF-32 is read, part 1 takes any version in the header, opacities such as
  0.9999999 count as 1, an object offset at the end of line before the object is taken, and `/HTP` is checked from
  part 2 (not in part 1). New rules: filters PDF doesn't define (`filter`), signatures of form fields that don't
  sign the whole file (`signature`), actions on fields' widgets (`form-action`), buttons' appearances by state,
  and page boxes smaller than 3 or larger than 14,400 units (`limits`).

## 0.16.4

- New `ozaru.check_pdfua` and `ozaru pdfua`: check a PDF against PDF/UA-1 (ISO 14289-1), the standard for
  accessible PDFs. The report, the same `ConformanceReport` as PDF/A's, names each rule broken with its clause:
  the tags (all content tagged or an artifact, standard types, the role map), the language of every text,
  headings, tables and their headers, lists, figures and formulas described, notes, annotations, links and form
  fields in their tags and described, the tab order, the metadata and title, and the fonts. On veraPDF's own
  PDF/UA-1 test files it gives veraPDF's verdict on 290 of 297.
- `check_pdfa` checks more of composite fonts: a `/CIDToGIDMap` that is a stream or `/Identity`, CMaps that
  aren't predefined embedded, the CMap and the CIDFont of the same character collection, the same `/WMode` in a
  CMap and its dictionary; symbolic TrueType fonts without `/Encoding` in every part; and, for levels u and a, no
  character mapped to U+0000, U+FEFF or U+FFFE.
- A report of one failure says "1 rule broken".

## 0.16.3

- New `ozaru.check_pdfa` and `ozaru pdfa`: check a PDF against PDF/A-1, 2 or 3, at levels b, u and a, at the level
  it claims or the one given. The report (`ConformanceReport`) names each rule broken (`font-not-embedded`,
  `device-colour`, `info-xmp`...), how many times, and the first page and object where it is: the file structure,
  limits, colours and output intents, transparency, images, fonts and Unicode, annotations, actions, forms,
  metadata, attachments, layers and, for level a, the tags. Each failure gives its clause of ISO 19005 for the
  part checked (`clause`), and the checks were compared with veraPDF: the same verdict on 93 files.

## 0.16.2

- New `ozaru.set_tags`, `Document.set_tags` and `ozaru tags --alt N=TEXT --language LANG -o OUT`: change the
  alternate description, title, language, actual text and expansion of tags, and the language of the document,
  also as an incremental update.
- **Changed:** `extract_pages`, `split`, `merge`, `insert_pages` and `replace_pages` keep the tags of tagged PDFs:
  the elements of the pages that stay, those of the pages put in (in their place, inside the first document's
  `Document`), and a parent tree made again, so each piece of content still leads to its element.
- `ozaru tags` numbers figures (`Figure #1`), for `--alt`.
- **Fixed:** saving linearized (`compress(linearize=True)`) a damaged file whose page points at something other than
  the page tree as its parent no longer writes that object's entries in the page.

## 0.16.1

- New `ozaru.tags`, `Document.tags` and `ozaru tags`: the tags of a PDF (its structure tree), each element with
  its standard kind after the role map, its own name, title, alternate description, language, actual text,
  expansion, pages and the elements inside it.
- Each element brings its text, read in the order of the tags rather than of the page: blocks on lines of their
  own, the cells of a table row joined by tabs, artifacts such as page headers left out, and what hidden layers
  have left out too.

## 0.16.0

- New `ozaru.layers`, `Document.layers` and `ozaru layers`: the layers of a PDF (optional content), with whether
  it opens with each shown.
- **Changed:** what a hidden layer has is no longer extracted, searched, listed or drawn, as viewers show the
  page: `extract_text`, `extract_words`, `search`, `extract_images`, `render_page` and the rest follow the layers,
  and the combinations of layers a PDF can make (`/OCMD` with `/P` and `/VE`), as Poppler does. `search` takes
  `hidden=True` to find text in hidden layers too.
- New `ozaru.set_layers`, `Document.set_layers` and `ozaru layers --show --hide -o`: save a PDF so that it opens
  with the layers you name shown or hidden, also as an incremental update.
- `redact` and `redact_text` reach every layer: text of a hidden layer is found and removed too.

## 0.15.5

- `sign` takes `timestamp`, a time stamp authority's URL or a function, to stamp the signature (PAdES baseline T),
  and `ltv=True` to keep in the file the certificates and the servers' answers about their revocation (baseline LT).
- New `ozaru.timestamp`, `Document.timestamp` and `ozaru timestamp`: a document time stamp over the whole file
  (baseline LTA).
- New `ozaru.add_validation_data`, `Document.add_validation_data` and `ozaru ltv`: keep certificates, OCSP responses
  and revocation lists in an already signed PDF, given or asked from the servers the certificates name.
- `verify_signatures` takes `revocation=True` to check that no certificate was revoked, with the data in the file,
  and `online=True` to ask the servers for what is missing; `ozaru verify` takes `--revocation` and `--online`. A
  `SignatureCheck` has `revocation_checked` and `revoked`.
- **Changed:** `SignatureCheck.ok` no longer needs the signature to cover the whole file: validation data and
  document time stamps added after it, which change nothing it signed, are allowed. The new `changed_after` says
  whether anything else was added, and `Signature.only_validation_after` says it without verifying.
- The files are checked by pyHanko, which rates what ozaru adds after a signature as validation updates only.
- Review of the 0.15 block (security): the fuzzing covers the answers of OCSP servers, revocation lists, time stamp
  authorities and the validation data of signed files.

## 0.15.4

- New `ozaru.sign`, `Document.sign` and `ozaru sign`: sign a PDF with a certificate, as an incremental update that
  keeps the original bytes and its earlier signatures. Keys come from `.p12` and `.pfx` files (also old ones with
  Triple DES and RC2) or from PEM and DER files, protected or not; RSA and ECDSA (P-256, P-384, P-521) sign.
  Signatures can be invisible or show in a box, certify the document (`certify`), follow PAdES (`pades=True`), and
  be made by a function of yours (`signer`) so the key can stay in a token or a key service. They are checked by
  pyHanko, OpenSSL and Poppler in the tests. The private-key code is ozaru's own and isn't hardened against timing
  or power measurements: on a server that signs for others, use `signer`. Time stamps and revocation data come in
  0.15.5.

## 0.15.3

- New `ozaru.verify_signatures`, `Document.verify_signatures` and `ozaru verify`: check that what a signature signs
  hasn't changed, that the signer's key signed it, and that its certificate leads to one you trust, with time stamps.
  RSA (PKCS #1 v1.5 and PSS) and ECDSA (P-256, P-384, P-521), written for ozaru and checked against thousands of
  signatures made by OpenSSL. **Revocation of certificates isn't checked.**

## 0.15.2

- New `ozaru.signatures`, `Document.signatures` and `ozaru signatures`: the digital signatures of a PDF, with who
  signed by their certificate, when, the reason and place, time stamps, what a certification allows, and whether
  the file changed after signing. **They are read, not verified**: don't trust a document because it lists one.
- Fixed: the signature of a protected PDF was decrypted as any other text, which damaged it, and saving with a
  password encrypted it, which the standard says not to.

## 0.15.1

- `encrypt` takes `algorithm`, and `ozaru encrypt` takes `--algorithm`: besides `aes-256`, which stays the default,
  it writes `aes-128` and `rc4-128`, for readers that can't open PDF 2.0. RC4 is broken: use it only if nothing
  else works.
- A password with characters such as `€` now opens a file protected with AES-128 or RC4 that another program made.

## 0.15.0

- **Breaking:** ozaru no longer downloads a string that looks like a URL. A string is always the path of a file,
  and `ozaru.page_count("https://...")` raises `TypeError`: write `ozaru.page_count(ozaru.fetch("https://..."))`.
  A server that passed on what a user typed could be made to request addresses of its own network.
- New `ozaru.fetch(url, max_bytes=..., timeout=...)`: downloads an `http` or `https` URL, with a limit of size and
  of the time of the whole download, and no redirects to other protocols. The command line still takes URLs.
- Fixed: a few kilobytes could make `render_page`, `extract_images` or `compress` ask for gigabytes of memory, and
  the process ended without an exception. Now:
    - an image of a PDF has at most 150 million pixels (an A0 sheet at 300 dpi); a larger one is left out;
    - drawing a page keeps at most 256 MB of its images, and reads the others again;
    - `compress` cleans the content of pages in small batches, leaves as it is content of more than 2.5 million
      operations or what would take over 256 MB to hold, and recompresses large streams one at a time.
- A document has a budget for data made to grow (a "decompression bomb"): what its streams decode to beyond a
  hundred times their size is limited to 1 GB in all, and the data of a small image can't grow far past its pixels.
  Real files don't come near either.
- New `ozaru.set_limits(timeout=..., max_image_pixels=..., max_stream_bytes=..., max_expansion=..., max_pages=...)`:
  the limits of everything ozaru reads, to make them stricter on a server or larger for huge files. Past `timeout`
  seconds a call raises `TimeoutError`.
- New `Attachment.safe_name`: a name to save an attachment with, as the ones in a PDF can be paths, hidden files or
  names that a system keeps for itself.
- Fixed: `ozaru attachments -o` failed with an attachment named `..`, replaced files of the folder that had the name
  of an attachment, and could make hidden files. It saves with safe names now, as `notes-2.txt` if `notes.txt` is
  there, and prints the names without the control characters of a PDF.
- Fixed: a bookmark that names its destination, as the ones LaTeX writes do, had no `page`. `bookmarks` looks the
  name up now, as the links of a page already did.
- `split` is faster on long documents: the check that keeps new objects clear of the numbers a damaged file refers
  to read the whole file again for every part, and is now made once per document. A 142-page file splits into its
  pages in 0.3 s instead of 4 s; the files written are the same.
- `annotations` and `form_fields` are faster on a document with many links to named destinations: every link read
  the whole name tree to find its name, and now follows the `/Limits` of the nodes (a tree whose limits are wrong
  is still read whole). On a 142-page file with 2,958 links, `annotations` takes 0.08 s instead of 0.66 s.
- Fixed: a title with its number before it, such as `1. Introduction`, was never a heading. `extract_headings`,
  `extract_regions` and `to_markdown` took it for an item of a list whatever its size, so a document with numbered
  sections had almost no headings. In a size larger than the body text it is a heading now; a number alone, a
  bullet, numbered lines one under another and a numbered line at the size of the text are still items of a list.
- Fixed: reading a damaged JPEG 2000 image could fail with an internal error, when one of its boxes said it had a
  long header that didn't fit, or when it started between two samples of a component at a lower resolution.
- Fixed: saving a damaged file that names objects with enormous numbers could give every new object the same
  one, and lose pages.
- Fixed: `compress` could damage a page with a small image written inside its content, followed by text in bytes
  above ASCII: cleaning it brought them close enough that the end of the image wasn't found. Such content is left
  as it is.

## 0.14.5

- `ozaru.validate(path)` reads all of a PDF as a reader would and reports what is wrong with it, without changing
  it: the cross-reference data and every object, the data of every stream, references to missing objects, the
  content of every page, every image decoded to the end, every font and its embedded program, and the
  linearization dictionary. Each `ValidationIssue` is an error or a warning, with a code, a message and the page,
  object and offset it is at; `ValidationReport.ok` is true without errors. From the terminal `ozaru validate FILE
  [--json]`, with exit status 1 on errors. It agrees with qpdf's check on 75 of 83 files; the others are a JBIG2
  picture qpdf doesn't decode and linearized files whose hint tables qpdf finds wrong.
- A JBIG2 picture whose data asks for far more than its size is stopped at a few times that size: a damaged one
  of 10 KB took 3 seconds to read, now a millisecond.

### OZARU ENGINE

- `validate::validate` with `ValidationReport`, `Issue` and `Severity`, and `validate::severity` for each
  `DiagnosticKind`, which is now `Hash`. JPEG pictures are decoded on several cores. Fuzz target `validate`.

## 0.14.4

- `compress(linearize=True)` writes the file for fast web view (linearized, ISO 32000-2 Annex F): the first page
  and what opening the document needs come first, with a hint table of where every page and its objects are, so
  a browser or viewer shows the first page before the rest has arrived. Bookmarks get their hint table, and come
  with the first page when the document opens showing them. It is off by default, and from the terminal
  `--linearize`; `CompressReport.linearized` tells whether it was done (a file without pages is written as
  usual). Objects aren't packed into object streams then: on 8 real files the result is 1 to 6 % larger than
  without it. qpdf's check of linearization passes on every file of the tests and 9 real ones, and MuPDF draws the
  same pages.

### OZARU ENGINE

- `SaveOptions::linearize` and `SaveReport::linearized`: the first-page section with its cross-reference table,
  the page offset, shared object and outline hint tables, inherited page attributes written on each page, and
  thumbnails left out of the first page. Fuzz target `linearize`.

## 0.14.3

- `compress` subsets embedded fonts (`subset_fonts=True`, on by default): TrueType, OpenType, CFF and Type 1
  fonts keep only the glyphs the document shows, on its pages, in the forms, patterns and soft masks they draw,
  in Type 3 glyphs and in the appearances of annotations, and get the subset prefix in their names. Glyph
  numbers stay, so nothing else in the file changes; fonts already subset lose the metrics, names and characters
  of the glyphs they left out. The fonts of a form (`/DR`) stay whole. On a page of text with Liberation Serif
  embedded whole, 218 KB become 19 KB; the pages MuPDF draws are the same, pixel for pixel, on 200 pages of real
  files. `CompressReport` tells `fonts_subset` and `font_bytes_saved`; `ozaru compress --no-subset` keeps them
  whole.

### OZARU ENGINE

- `Editor::subset_fonts` with a `FontReport`, and `fonts::subset_program`: subsetters of TrueType and OpenType
  (`glyf`, `hmtx`, `post`, `cmap`), CFF (charstrings and the subroutines nothing kept calls) and Type 1 (eexec
  decrypted and encrypted again). Each checks the glyphs it keeps are drawn as they were, or leaves the font as
  it is. Fuzz target `subset_fonts`.

## 0.14.2

- `compress` writes pictures again smaller without loss (with `deflate`): in gray when an RGB picture has only
  grays, with 1, 2 or 4 bits when it has that few levels, and with the PNG predictor each row suits best. The pages
  MuPDF draws from the result are the same, pixel for pixel, on the 40 files of the tests and 10 real ones.
- `compress(max_dpi=...)` gives pictures shown at more dots per inch than that fewer pixels, and their soft masks
  too; `compress(jpeg_quality=...)` writes photographs as JPEG at that quality when smaller. Both are off by
  default, and from the terminal `--max-dpi` and `--jpeg-quality`. `CompressReport` tells `images_optimized`,
  `images_downsampled`, `images_to_jpeg` and `image_bytes_saved`. At 150 dpi and quality 80, on 8 real files with
  photographs, the results are smaller than PyMuPDF's `rewrite_images` on 7 and 2 to 5 times faster.

### OZARU ENGINE

- `Editor::optimize_images` with `ImageOptions` (`max_dpi`, `jpeg_quality`, `lossless`) and an `ImageReport`: the
  pictures the pages show, at the largest size shown, worked out on every core in batches of at most 256 MB.
- `filters::deflate_zlib_parallel` compresses large data in pieces of 1 MB on every core, as one zlib stream;
  `compress` uses it for large streams. Fuzz target `optimize_images`.

## 0.14.1

- `compress` cleans the content of pages (`clean=True`, on by default): the drawing instructions of each page, and of
  the forms it draws, are written again in their shortest form, without those that change nothing (a color set to
  the color it already is, a matrix that moves nothing, a state saved and restored with nothing drawn in between,
  states set where nothing is drawn after them), and a page's content streams become one. The fonts, images and
  other resources a page lists but doesn't use are left out. The pages MuPDF draws from the result are the same,
  pixel for pixel, on the 40 files of the tests and 10 real ones. `CompressReport` tells
  `content_streams_cleaned`, `operations_removed` and `resources_removed`; `ozaru compress --no-clean` leaves the
  content as it is.
- Fixed: on a damaged file that refers to objects it doesn't have (a cut file, above all), the objects an edit adds
  could take their numbers, and the references to the missing ones then pointed at them: the content drawn on one
  page could appear on another. New objects are now numbered after every number the file refers to.

### OZARU ENGINE

- `writer::clean_content` cleans a content stream and lists the resources it names (`UsedNames`);
  `Editor::clean_content` cleans the pages and the forms they draw, on every core, and prunes their resources,
  with a `CleanReport`. Streams the editor writes for it are compressed when saving, on every core, once. Fuzz
  target `clean_content` (cleaning twice changes nothing), and `compress` cleans too.

## 0.14.0

- `compress` saves a PDF smaller without changing what its pages show: objects packed into compressed object
  streams, streams without compression compressed, compressed ones compressed again when smaller, the filters
  some programs put around JPEG, JPEG 2000, JBIG2 and fax images taken off, and objects that are the same, byte
  for byte, kept once (never pages, annotations or form fields). It returns a `CompressReport` with the sizes and
  what it did; `ozaru compress` does it from the terminal. On 11 real files it writes smaller files than PyMuPDF's
  `save(garbage=4, deflate=True, use_objstms=1)` on every one, and on the 40 files of the tests 17 % smaller in
  total; MuPDF, pypdf and qpdf read every result with the same pages and text.
- Object streams hold up to 256 objects, as MuPDF writes them, instead of 100: every file saved with object
  streams is a little smaller.

### OZARU ENGINE

- `writer::SaveOptions` and `Editor::save_with_options`, with a `SaveReport`: object streams asked for or not,
  streams compressed and compressed again on every core, and duplicates merged round after round until objects
  that point at duplicates are merged too. A `compress` fuzz target checks that the result opens with the same
  pages and text.

## 0.13.5

- JPEG 2000 decodes about eight times faster than in 0.13.3, and faster than Pillow and PyMuPDF: a page scanned at
  300 dots per inch in 81 ms with loss and 93 without (Pillow 144 and 152, PyMuPDF 140 and 150), with the same
  pixels. The code-blocks of every tile are shared by every core, the contexts of each sample are kept as it goes,
  and the wavelet works on whole rows.
- Review of block 4 (images and conversion) in `design/engine.md`, with what PyMuPDF and pypdf still do here that
  ozaru doesn't.

### OZARU ENGINE

- `filters::jpx`: one queue of code-blocks for all cores, flags with the significance and signs of the neighbors,
  the 5/3 and 9/7 wavelets lifted a step at a time over whole rows; the `jpx` example measures the decoder.

## 0.13.4

- `render_page` draws mesh gradients, the shading types 4 to 7: free-form and lattice triangle meshes, and Coons
  and tensor-product patches, with colors given or through a function, patches that share their edges, and data
  of any size of bits. Patches are cut finer where they are larger on the page. On a page with every type, ozaru
  is 1.2 of 255 from Poppler on average, closer than Ghostscript is (1.95); the meshes Cairo writes (Inkscape,
  GTK) are 0.56 from it. Every vertex and patch starts on a byte, as Poppler and Ghostscript read them (MuPDF
  reads them otherwise).

### OZARU ENGINE

- `render::mesh` (reading the four types, tessellating patches, painting triangles as PostScript fills: every
  pixel they touch); `read_shading` reads shadings of every type.

## 0.13.3

- JPEG 2000 is read by a decoder written for ozaru: `render_page` draws the JPEG 2000 images of a page (common in
  scans of banks, archives and government documents), `extract_images` gives one with a mask or with its own
  transparency (`/SMaskInData`) as a PNG with it, and `images_to_pdf` and `Picture` take `.jp2` and `.j2k` files.
  Every part of the standard's first part is read but progression order changes, packed packet headers and
  regions of interest other than the usual one: tiles, precincts, layers, the five progression orders, the
  reversible and irreversible wavelets, every mode of the code-blocks, palettes and alpha. 30 files made with
  OpenJPEG of every kind decode to its pixels: the lossless ones exactly, the lossy ones within 1 of 255.

- Fixed a TIFF whose entries point past the end of the file: reading it was an error that said the file was
  damaged, from a panic of the engine; now the values that aren't there are left out. Found by fuzzing.

### OZARU ENGINE

- `filters::{decode_jpx, JpxImage, JpxColor}` with tier 1 (EBCOT, the MQ decoder shared with JBIG2), tier 2 and the
  wavelets in `filters/jpx/`; `ErrorKind::InvalidJpxData`; the `jpx` fuzz target.

## 0.13.2

- Pages as pictures in other formats: `render_page(..., format=)` gives PNG, JPEG (with `quality`, from an encoder
  written for ozaru), BMP, PNM (PPM and PGM) and TIFF, with `dpi=` instead of `scale` (written into the file), `gray=`
  for shades of gray, `alpha=` for transparent paper, and `clip=(x0, y0, x1, y1)` to draw only a box of the page,
  measured as boxes of words are. All of them open in Pillow, and are within 0.6 of 255 of what MuPDF draws.
- `ozaru.render_pages` (and `Document.render_pages`) draws many pages to files in a folder, several at once: the 34
  pages of a catalog at 100 dots per inch in JPEG in 0.11 seconds on 12 cores, against 0.7 for PyMuPDF one by one.
  The commands `render` (the format from the extension, `--dpi`, `--gray`, `--clip`...) and `render-pages`.

### OZARU ENGINE

- `RenderOptions::{clip, transparent}`; `Pixmap::encode` with `PictureOptions` and `PictureFormat`;
  `images::{write_jpeg, write_bmp, write_pnm, write_tiff, with_dpi}`; the `render_page` fuzz target saves in every
  format and draws a part of the page.

## 0.13.1

- `ozaru.images_to_pdf` and `ozaru.Picture` read BMP, GIF and TIFF besides JPEG and PNG, with readers written for
  ozaru. A TIFF of several pages (a scan, a fax) gives a page for each: fax compression (CCITT modified Huffman,
  Group 3 and Group 4), LZW, Deflate, PackBits and JPEG, strips and tiles, samples of 1 to 16 bits in either byte
  order, the predictor, palette, CMYK and alpha. GIF keeps its transparency and interlacing (the first picture of an
  animation), and BMP reads every header (OS/2 and Windows), 1 to 32 bits, bit masks and RLE. 13 BMP, 10 GIF and
  25 TIFF files of every kind, made with Pillow and ImageMagick, read as Pillow reads them.

### OZARU ENGINE

- `images::{read_bmp, read_gif, read_tiff}`; `EmbeddedImage::parse_all` for every page of a file; the
  `image_formats` fuzz target.

## 0.13.0

- `ozaru.images_to_pdf` makes a PDF with a page for each JPEG or PNG, from paths, bytes or URLs. The page is as big
  as the picture (at the `dpi` you give) or a paper (`"a4"`, `"letter"`, a size in points) with a margin, the picture
  fitted and centered, and the page turned to the shape of the picture. A JPEG goes into the file as it is, without
  decoding it, and one that its Exif tag says is turned (a phone photo) is drawn upright: the eight tags give the
  same pixels as Pillow, and 35 pictures of a system are drawn within 3 of 255 per sample of Pillow's. MuPDF and
  pypdf read the results. The command `images-to-pdf`.

### OZARU ENGINE

- `writer::images_to_pdf` with `ImagesToPdf`, `PageSize`, `Orientation` and `exif_orientation`; the `images_pdf`
  fuzz target.

## 0.12.4

- Review of block 3 (pages and documents): the limitations page was checked against the code. It no longer says
  that only files on disk can be read (bytes in memory have worked for a long time), and it lists what is left in
  redaction, drawn text, headings and regions, and compare. `design/engine.md` has the review of 0.12.0 to 0.12.3
  with what was checked and the gaps for later.

## 0.12.3

- Lines, headings and regions of the pages. `ozaru.extract_lines` gives each line with its font, size, bold and
  italic; `ozaru.extract_headings` gives the headings with their level (the size of text over the body text, up to
  six levels, and titles in bold at the size of the text, one level under); `ozaru.extract_regions` cuts each page
  into headings, paragraphs, lists, tables and images with their boxes, the text of a table not repeated. `Document`
  and `Page` have `lines`, `headings` and `regions`, and the command line has `lines`, `headings` and `regions`.
  On a guide whose titles are in bold at the size of its text, it finds its 13 titles (by size alone it found none).

### OZARU ENGINE

- `text::{document_structure, page_structure, page_lines}` with `PageLine`, `Region`, `RegionKind`, `Heading` and
  `PageStructure`; the `text_analysis` fuzz target reads the structure too.

## 0.12.2

- Compare two PDFs: `ozaru.compare` pairs their pages by what they say (an added or removed page doesn't change the
  pages after it), finds the words that changed on each page and where, and compares the information, bookmarks,
  attachments and form field values. `visual=True` also draws the pages and compares them as pictures, finding
  changes of images and graphics, with the share of the page that differs and the places; pages whose contents are
  the same aren't drawn (a 41 page file with a mark on one page compares in 4 seconds, and identical, in 0.6).
  `Comparison.summary()`, `Comparison.highlight(a, b)` to save both PDFs with the differences marked, and
  `ozaru.diff_page` for a PNG of the differences. The command `compare` (exit status 1 if they differ, as `diff`;
  `--json`, `--visual`, `--highlight`).

- Fixed a damaged JBIG2 image that asked for a region of a thousand million pixels and made `extract_images`,
  `render_page` and `redact` spend half a minute on it: the work a JBIG2 image may take is now twice what its
  size limit allows (it was 16 times), so such an image is refused at once.

### OZARU ENGINE

- `compare` module: `compare_documents` with `CompareOptions`; Myers' difference algorithm (`hunks`), page alignment
  by the similarity of their words with pages rewritten between pages that stay paired, a content fingerprint that
  leaves out object numbers (`page_fingerprint`) so pages that draw the same aren't drawn, `visual_difference` and
  `diff_image`; the `compare` fuzz target.

## 0.12.1

- `ozaru.sanitize` takes out of a PDF what it carries besides its pages: metadata (information, XMP, private data,
  thumbnails), scripts and actions that run things, and attached files by default; bookmarks, comments, form
  values and the tags of tagged files when asked (`everything=True` for all). The pages look the same: on 45 files
  (corpus and real ones) MuPDF draws them identically, and finds no metadata, XMP or attachments left. It returns
  a `SanitizeReport`, can keep entries such as the title, is also the command `sanitize`, and cleans what
  `redact` doesn't reach.

### OZARU ENGINE

- `Editor::sanitize` with `SanitizeOptions` and `SanitizeReport`: the catalog, the form and its fields, the pages,
  their annotations and the images and drawings they use are walked for actions (a chain of them is checked to its
  end), metadata and attachments; the `sanitize` fuzz target.

## 0.12.0

- Pages of other PDFs: `ozaru.insert_pages` (pages of another PDF, before any page of this one),
  `ozaru.replace_pages` (the pages that go aren't in the saved file) and `ozaru.move_pages` (to before any
  page, nothing left out, so bookmarks and destinations follow the pages). Passwords for each file, also on
  `Document`, and the commands `insert`, `replace` and `move`. MuPDF and pypdf read the results of
  inserting, replacing and moving pages of 41, 3 and 1 page files with the right number of pages.

### OZARU ENGINE

- `Editor::insert_pages`, `replace_pages` and `move_pages`: `import_pages` is split so inserting keeps the
  catalog's bookmarks, forms and destinations (only page labels go when pages shift); the `page_moves` fuzz
  target.

## 0.11.4

Review of the blocks of drawing on pages and of annotations and redaction (0.10.0 to 0.11.3); no new
function. What was checked, and what is left, is in `design/engine.md` ("Review of blocks 1 and 2").

- Checked that drawing, annotating, redacting and adding fields land on the right place of pages that are
  rotated (0, 90, 180 and 270 degrees) and have an offset crop box, with the boxes of words and search
  results as they are; redaction of the pixels of images of every kind in the corpus (fax, JBIG2, spot colors);
  redacting every page of a file of 500 pages (one second); and that the names the stub file and the
  documentation mention exist.
- The README and the front page of the documentation say what ozaru does to pages now.

## 0.11.3

- Form fields can be created: `ozaru.add_fields` with `TextField`, `CheckBox`, `RadioGroup`, `Dropdown`,
  `ListBox`, `Button` and `SignatureField`, each with its own look (colors, border, text size,
  alignment) and its appearance, in the form of the document (made if it has none). They are read by
  `form_fields` and filled by `fill_form`; MuPDF and pypdf read them with their types and values and
  Poppler draws them.
- Flattening: `ozaru.flatten_form` puts the drawing of the fields on the page and removes the fields
  (all, some by name, or on some pages; a field without a drawing gets one from its value), and
  `ozaru.flatten_annotations` does it for annotations (links and form fields stay). The flattened page
  renders as MuPDF renders the original, pixel for pixel, and the values are text of the page. Also on
  `Document`, and as the command `flatten`.

### OZARU ENGINE

- `writer::NewField` (`NewFieldKind`, `NewButton`) and `Editor::add_field`; `Editor::flatten_widgets`
  and `flatten_annotations` (Algorithm 8.1 of the standard to place each drawing; the field tree is
  pruned, and the form removed when it is empty) with a `FlattenReport`; the `fields` fuzz target.

## 0.11.2

- Real redaction: `ozaru.redact` (with `Redaction(page, box, fill=)`) and `ozaru.redact_text` take
  what is under an area **out of the file**, not just under a box. Letters are removed from the text
  (the rest of the line keeps its place), the pixels under the area are blanked in images (or whole
  images are removed), covered or touched lines and shapes are removed, the reusable drawings a page
  paints are copied and rewritten for that page, the annotations under the area are removed, and a
  box is drawn there. A report says what went. Never saved incrementally. The command `redact`.
  Checked with MuPDF on 16 files: no word is left under the areas and no other word is lost or moved.
  Not reached: bookmarks, form fields, tagged structure, metadata, attachments, Type 3 glyphs and
  patterns (documented).

### OZARU ENGINE

- `Interpreter::trace_page` and `trace_form` say what each operation of a content stream painted;
  `writer::Rewriter` writes the stream again without what is under the areas (glyphs out of strings
  with `TJ` adjustments for the spaces they leave, `/ActualText` cleaned, paths ended, images
  blanked, forms copied), and `Editor::redact` applies it with `RedactArea`, `RedactOptions` and a
  `RedactReport`; `Matrix::inverse`; a page too complex to check is a `RedactionIncomplete` error.
  The `redact` fuzz target.

## 0.11.1

- More annotations: `Note` (sticky notes), `Link` (to a web address or a page, with an optional
  frame), `Box`, `Oval`, `Arrow`, `Ink` (freehand) and `TextBox` (Helvetica, wrapped), all in
  `ozaru.annotate`, with their own appearance. MuPDF reads them with their types and links, and
  Poppler draws them.
- Remove and edit what a PDF has: `ozaru.delete_annotations` (by page, subtype, name, author or text
  of the comment; form fields are never removed) and `ozaru.update_annotations` (comment, author,
  subject, hidden), both returning how many they reached, also on `Document` and as the command
  `delete-annotations`. Commands `add-note` and `add-link`.

### OZARU ENGINE

- `writer::AnnotationShape` has `Note`, `Link` (`LinkTarget`), `Square`, `Circle`, `Line`, `Ink` and
  `FreeText`; appearances are drawn with a `Canvas`. `Editor::remove_annotations` and
  `Editor::update_annotations` with an `AnnotationFilter` and `AnnotationChanges`; the pop-ups of
  what is removed go with it. The `annotate` fuzz target covers all of them.

## 0.11.0

- Marks on text: `ozaru.annotate` with `Highlight`, `Underline`, `StrikeOut` and `Squiggly` (boxes from
  the top left of the page, as those of `search` and `extract_words`; color, opacity, note, author,
  subject and date), `ozaru.highlight` to mark every place a text is found, `Document.annotate`, and
  the command `highlight`. Each mark is a standard annotation with its own appearance (a highlight
  multiplies with the page so the text stays dark): MuPDF and pypdf read it back with its type, color
  and comment, and Poppler draws all four kinds.

### OZARU ENGINE

- `writer::NewAnnotation` (`AnnotationShape::TextMarkup` with a `MarkupKind`) and
  `Editor::add_annotation`, which writes the annotation, its form XObject and its entry in the
  page's `/Annots` (an array or a reference to one), keeping the annotations the page had; the
  `annotate` fuzz target. More shapes come in 0.11.1.

## 0.10.2

- Pictures on pages: `ozaru.Picture` draws a JPEG or PNG file (a path or bytes) with its top left
  corner at a position, with `width` and/or `height` (the other keeps the shape), `opacity` and
  `rotation`, in `ozaru.draw` and `Document.draw`; and the command `add-image`. JPEG files (gray, RGB
  and CMYK, baseline or progressive) go into the PDF as they are; PNG files of every color type, bit
  depth and interlacing are decoded, with their transparency kept. A picture used several times is
  in the file once. The PNG reader matches ImageMagick's on 25 files made for it.

### OZARU ENGINE

- `images::read_png`: an own PNG reader (all color types, 1 to 16 bits, palettes with `tRNS`, color
  keys, Adam7), refusing headers that ask for more pixels than the data could hold.
- `writer::EmbeddedImage` (a JPEG kept as it is, or a PNG as Flate pixels plus a soft mask),
  `Canvas::image` and its use in `Editor::draw`; the `image` fuzz target.

## 0.10.1

- Fonts of your own: `font="path/to/font.ttf"` in `Text`, `add_watermark` and `text_width` (and
  `--font` in the `watermark` and `add-text` commands). The text can use any alphabet the font has
  (Cyrillic, Greek, Latin Extended...) and the PDF gets only the glyphs it draws, as a subset of the
  font, with the widths and the characters for selecting and extracting text. Fonts whose license
  forbids embedding or subsetting are refused; OpenType fonts with PostScript outlines aren't
  supported yet. Checked with 250 fonts installed on a system: MuPDF and pypdf extract the text,
  Poppler lists the fonts as embedded subsets, MuPDF draws them and fonttools opens every subset.

### OZARU ENGINE

- `writer::EmbeddedFont`: reads a TrueType file (`cmap`, `hmtx`, `OS/2`, `name`, `post`), measures
  text, and writes the subset as a `Type0`/`CIDFontType2` font with `Identity-H`: it keeps the
  numbers of the glyphs, drops the outlines of the others (composite glyphs keep their parts),
  truncates the tables after the last glyph, recomputes the checksums, and adds the widths and a
  `ToUnicode`. `Canvas::text_embedded` and its use in `Editor::draw`, which names each font after the
  glyphs it ends up with so drawing twice on a page keeps both subsets; the `font` fuzz target.

## 0.10.0

- Drawing on pages: `ozaru.draw` with `Text`, `Line`, `Rect`, `Ellipse` and `Polygon` (colors, opacity,
  dashes, rotation), positions measured from the top left of the page as the boxes of words are;
  `ozaru.add_watermark`; `ozaru.text_width`. Also as methods of `Document` and as the commands
  `watermark` and `add-text`. Text uses the standard 14 fonts. MuPDF, pypdf and Poppler read what is
  drawn, and ozaru's own drawing of it differs from MuPDF's by 1.2 out of 255 on average.

### OZARU ENGINE

- `writer::Canvas`, the content of a page as operators (colors, lines, paths, rectangles, ellipses,
  opacity, text with the standard fonts and `text_width`), and `Editor::draw`, which adds it to a page
  between a saved graphics state and the page's own content, copying inherited resources; a fuzz
  target for it.

## 0.9.5

- Text for analysis: `ozaru.search` (the boxes of what it finds, over several lines too),
  `ozaru.extract_spans` (font, size, color, bold and italic of each piece of text),
  `ozaru.extract_tables` (grids of lines, and text that lines up in columns) and
  `ozaru.to_markdown` (headings, emphasis, lists and tables, with a comment before each page if
  wanted, to give to a language model). Also on `Document` and `Page`, and as the commands
  `search`, `spans`, `tables` and `markdown`. The spans of 40 PDFs agree with MuPDF's, the searches
  find what MuPDF finds, and the tables are those pdfplumber finds in files with lines.

### OZARU ENGINE

- `text::page_spans`, `page_search`, `page_tables`, `page_markdown` and their `document_*`
  forms; `TextChar` has its font and color; `Interpreter::coloring` follows colors without keeping
  paths. A fuzz target for them. Text extraction takes about 3 % to 5 % longer, for the font each
  character now carries; it is still faster than PyMuPDF.

## 0.9.4

- Writing: `ozaru.set_metadata` (title, author, subject, keywords, creator, producer, dates and
  XMP), `set_bookmarks`, `set_page_labels`, `add_attachment` and `remove_attachment`, `crop`,
  `delete_pages` and `add_blank_page`, also as methods of `Document` and as the commands
  `set-metadata`, `delete-pages`, `crop`, `blank-page` and `attach`. What they write is read by
  MuPDF, pypdf and Poppler as written.

### OZARU ENGINE

- The `Editor` can set the information dictionary (`set_info_text`, `set_info_date`) and XMP,
  replace the outline, the page labels and the attachments, and crop, delete and insert pages;
  a fuzz target for them.

## 0.9.3

- Bookmarks, page labels, named destinations and attached files, read: `ozaru.bookmarks`,
  `ozaru.page_labels`, `ozaru.named_destinations` and `ozaru.attachments`, also as properties
  of `Document` (and `page.label`), and as the commands `bookmarks`, `labels` and
  `attachments` of the terminal. Checked against what MuPDF reads from a file made by pypdf.

### OZARU ENGINE

- `Document::outlines`, `page_labels`, `named_destinations` and `attachments`, in the
  `document` module, with limits on the size of every tree and the depth of the outline, and
  a fuzz target for them.

## 0.9.2

- The `ozaru` command: `uvx ozaru text report.pdf` with nothing installed, or `ozaru` and
  `python -m ozaru` once it is. Commands for the text, page count, metadata, words, blocks,
  annotations, form fields, images, drawing a page, rotating, extracting, splitting, merging,
  encrypting and filling forms. A PDF can be a path, a URL or `-` for the standard input.
- The package is now a folder (`ozaru/`) with the Rust module inside; `import ozaru` works as
  before.

## 0.9.1

- `ozaru.open(path)` (or `ozaru.Document(path)`) opens a PDF once and gives its pages:
  `pdf[0].text`, `pdf[2].render()`, `for page in pdf: page.words`, `len(pdf)`, slices and
  negative indexes. The text, words, blocks, images and annotations are read the first time
  they are asked for and kept, so going through every page doesn't read the file again.
  It has the same functions as methods (`pdf.metadata`, `pdf.rotate(...)`, `pdf.split(...)`),
  and it is a context manager. The one-line functions stay.

## 0.9.0

- Every function reads a PDF from where it is, not only from a file on disk: `bytes`,
  `bytearray`, `memoryview`, a file opened in binary mode (`io.BytesIO`, an upload from a web
  framework) or an `http://` or `https://` URL. `ozaru.extract_text(response.content)` and
  `ozaru.page_count("https://example.com/file.pdf")` work with nothing else installed.

## 0.8.4

- Review of phase 14: the engine has no dependencies, the replacements are verified
  against outside tools, and the known gaps (`page_count` and `metadata` on very large
  files, less review of the own cryptography) are written down. The plan now lists
  phases 15 to 18.

## 0.8.3

- Text extraction is about 1.6 times faster on pages full of text, and `extract_words`
  too: ozaru now takes about 25 % less time than PyMuPDF on them. The documentation
  has new, fairer speed tables, made by a script anyone can run
  (`crates/engine/benches/compare_libraries.py`), and the bars of the README are
  redrawn with them.

### OZARU ENGINE

- The interpreter looks up the text of each code of a font once, shares the paint
  state of the glyphs of a string (`Glyph::text` is an `Arc<str>` and
  `Glyph::paint` an `Arc<PaintState>`), lines keep the size of their largest
  character instead of looking for it, and right-to-left text is looked for only
  from the Hebrew block on.

## 0.8.2 (2026-11-24)

- ozaru's engine has no dependencies left: the `cmap` and `post` tables of embedded
  TrueType and OpenType fonts and the Unicode Bidirectional Algorithm, which puts
  Arabic and Hebrew lines in reading order, are its own code (`ttf-parser` and
  `unicode-bidi` are gone). Text extraction gives the same results, and the
  algorithm passes all 91,707 cases of the Unicode Consortium's conformance test.

### OZARU ENGINE

- `text::bidi_levels`, `paragraph_level` and `bidi_class` (UAX #9, with the tables
  generated from the Unicode Character Database 18.0.0), `TrueType::parse_tables`,
  `glyph_name` and `CharacterMap::is_unicode`, formats 10 and 13 of `cmap`, and a
  `bidi` fuzz target.

## 0.8.1 (2026-11-24)

- ozaru writes and reads its own Flate (the compression of most PDF streams) and
  its own encryption: six dependencies are gone (`miniz_oxide`, `md-5`, `rc4`,
  `sha2`, `aes`, `cbc`). Files, drawn pages and encrypted PDFs are read and written
  as before. Compression is as small as zlib's, within a fifth, at every level; the
  fastest level, which `render_page` uses for its PNG, makes files up to 15 % larger
  on photographs, to draw them as fast as before.

### OZARU ENGINE

- `filters::inflate`, `deflate`, `deflate_zlib` and `adler32` (Deflate, RFC 1951,
  and the zlib wrapper, RFC 1950), and the `crypto` module: `Md5`, `Rc4`, `Sha256`,
  `Sha384`, `Sha512`, `Aes` and `cbc_encrypt` and `cbc_decrypt`, with vectors from
  Python's `zlib`, `hashlib` and `cryptography`, and `deflate` and `crypto` fuzz
  targets.

## 0.8.0 (2026-11-20)

- The README and the documentation have the ozaru logo and a new look, put `uv`
  first to install, and compare ozaru with PyMuPDF and pypdf.
  The repository has a security policy, a code of conduct, and templates for
  issues and pull requests. The README is short, with speed bars and a comparison
  at the top; the full speed numbers moved to the documentation.

### OZARU ENGINE

- The engine's folder is now `crates/engine` (the package is still `ozaru-engine`).
  The examples that the Python API replaced and the audit of version 0.1 are gone,
  and the engine's README lists every module.

## 0.7.3 (2026-11-20)

- Phase 13 is closed: `design/engine.md` has its review, checked against pypdf and
  MuPDF, and the plan for what comes next, up to 1.0.0.

### OZARU ENGINE

- The corpus has a file protected by the engine's `encrypt`, which `compare.py`
  reads with pypdf, and `forms.tsv` and `annotations.tsv` with what pypdf reads.

## 0.7.2 (2026-11-20)

- New `ozaru.encrypt` saves a copy of a PDF protected with a user password, an
  owner password and permissions, using AES-256 (PDF 2.0), and `ozaru.permissions`
  tells what a protected PDF allows. pypdf and MuPDF open the files with each
  password and read their permissions.

### OZARU ENGINE

- `Editor::save_encrypted` writes the standard security handler, revision 6
  (`writer::Encryption`, `Encrypter`): the keys come from random bytes the caller
  gives, `Document::permissions` reads the flags, and an `encrypt` fuzz target
  runs in CI.

## 0.7.1 (2026-11-20)

- New `ozaru.form_fields` reads the fields of a form (text, check boxes, radio
  groups, combos, lists, buttons and signatures) with their values, options and
  flags, and `ozaru.fill_form` fills them and saves another file, drawing the
  appearance of each widget again so every reader shows the values.

### OZARU ENGINE

- `Document::form_fields` reads the field tree with what fields inherit
  (`document::FormField`), `writer::fill_field` sets a value and draws the
  widgets (`/AP`) with the default appearance, `/MK` colors, quadding, wrapping
  and password dots, and there is a `forms` fuzz target.

## 0.7.0 (2026-11-19)

- New `ozaru.annotations` returns the annotations of every page as `Annotation`
  objects: links to the web and to pages of the PDF (named destinations
  included), notes, highlights and the widgets of form fields, with their
  rectangle, text, author, dates, color and flags.
- `render_page` draws annotations and form widgets with their appearance, as
  viewers do; `annotations=False` leaves them out. Symbol and ZapfDingbats keep
  their own encoding even if a PDF declares another, so check boxes show their
  tick.

### OZARU ENGINE

- `Document::annotations` reads the `/Annots` of a page (`document::Annotation`,
  `Link`), and `RenderOptions::annotations` draws their `/AP /N` fitted to their
  rectangle (ISO 32000-2, 12.5.5). There is an `annotations` fuzz target.

## 0.6.5 (2026-11-19)

- `render_page` is up to 2 times faster: clips and fills that are rectangles,
  images that aren't turned, and the glyphs of a page are drawn without sweeping
  their edges again each time, JPEG images drawn small are decoded at a fraction
  of their size, and the PNG is written with a faster compression. It takes
  about as long as PyMuPDF does, files and PNG included.
- `render_page` honors `/Interpolate` in images, and text in the clipping
  rendering modes (4 to 7) cuts what is painted after it.

### OZARU ENGINE

- `filters::decode_jpeg_scaled` decodes a JPEG at 1/2, 1/4 or 1/8 of its size
  with an inverse DCT of the lowest frequencies, and `render::jpeg_scale` picks
  the scale for the size an image is drawn at. `render::rect_mask` gives the
  coverage of a rectangle along the axes without sweeping edges.
- A clip made by text keeps its glyphs (`ClipNode::glyphs`), and images know
  `/Interpolate`.

## 0.6.4 (2026-11-19)

- `render_page` draws transparency: shapes, text and images with opacity, groups of
  transparency painted with opacity as a whole, the sixteen blend modes, and soft
  masks of luminosity and alpha. It also draws patterns that repeat, colored and
  uncolored, used to fill and stroke shapes and text, and gradients: axial,
  radial and function-based shadings, with the `sh` operator and as patterns.
  The translucent circles on the covers of the Amway playbooks, and the images
  painted as patterns of the WhatsApp guide, come out as in other readers.

### OZARU ENGINE

- The interpreter that paints keeps blend modes, soft masks, patterns with the
  matrix of their content stream and the color of uncolored ones, `sh`
  shadings, and where a transparency group painted with opacity, a blend mode
  or a mask starts and ends. `Interpreter::run_form` and `run_pattern` run the
  form of a soft mask and the cell of a tiling pattern on their own.
- `render::read_shading` reads shadings of types 1, 2 and 3, and
  `render::paint_shading` draws them; meshes (types 4 to 7) aren't read yet.
  Against MuPDF, the transparency and patterns test pages differ by under 1 of
  255 per sample.

## 0.6.3 (2026-11-19)

- `render_page(path, page, scale=1.0)` draws a page as a PNG image: text, lines,
  shapes, colors, transparency, clipping and images. Embedded TrueType, CFF,
  Type 1 and Type 3 fonts, and the standard 14 fonts and other fonts that aren't
  embedded, drawn with substitutes. It doesn't draw gradients, patterns that
  repeat, transparency groups or blend modes yet.

### OZARU ENGINE

- The new `render` module is the engine's own rasterizer, written from the
  geometry of the PDF specification: it cuts paths with curves into lines,
  fills them with the non-zero and even-odd rules with anti-aliasing, where
  each pixel gets the exact area of it inside the shape, and strokes them with
  line widths under any matrix, butt, round and square caps, miter, round and
  bevel joins with the miter limit, and dashes with their phase. Clips keep
  the coverage of each pixel, and a pixmap blends colors through coverage,
  clip and opacity, and writes a PNG file.
- `render::render_page` draws a page. The interpreter, made with
  `Interpreter::painting`, keeps the paths that are filled, stroked and clipped
  with their colors, opacity, line style and clip, and the order everything is
  painted in, glyphs and images included; Type 3 glyphs are run as content. Fonts
  have outlines of their own: `fonts::outline` reads `glyf` outlines (simple and
  composite glyphs, cmap formats 0, 4, 6 and 12), CFF with Type 2 charstrings
  (subroutines, hints, flex, `seac`-like endchar, CID fonts) and Type 1 (eexec,
  charstrings, flex, `seac`). Fonts that aren't embedded use `OzaruStd` fonts,
  subsets of Liberation (SIL Open Font License) for Helvetica, Times and Courier
  and of DejaVu Sans for Symbol and ZapfDingbats, 490 KB in all.
- Against MuPDF, on 20 pages of the corpus (text of every font kind, rotated
  pages, JBIG2 and spot color images), the mean difference is under 0.5 of 255
  per sample on all but three pages, which have text without embedded fonts or
  hinting differences; the JBIG2 page is identical. `outlines` and `render_page`
  fuzz targets run in CI.
- Against cairo, on 22 shapes (fills with both rules, curves, thin lines,
  every cap and join, dashes), no pixel is more than 76 of 255 apart and the
  mean difference is under 0.1 of 255; a page-sized circle takes 13 ms, and
  5000 small rectangles 8 ms. A `render` fuzz target runs in CI. Nothing draws
  a page yet: that comes with the text and `render_page`.

## 0.6.2 (2026-11-18)

- `extract_images` gives JPEG images that have a transparency mask, or that are
  in CMYK, as PNG files, with their mask as the alpha channel and the colors
  in RGB. Any other JPEG is still given byte for byte, as the PDF has it.

### OZARU ENGINE

- `filters::decode_jpeg` decodes JPEG, written for the engine from ITU-T T.81:
  baseline, extended sequential and progressive DCT with Huffman coding,
  gray, YCbCr, CMYK and YCCK, any sampling of the components, restart
  intervals and the Adobe marker. Samples are repeated by the triangle filter
  where they are doubled. Arithmetic coding, 12-bit samples and lossless JPEG
  aren't read. Damaged data keeps what could be decoded, with a
  `DamagedJpegData` diagnostic.
- Its pixels are libjpeg's, at most 3 levels apart in any sample, on 19 files
  made with Pillow and ImageMagick in every sampling and mode, and on the JPEG
  images of the user's PDFs. It decodes 3000 by 2000 pixels in 140 ms. A
  `jpeg` fuzz target runs in CI.

## 0.6.1 (2026-11-18)

- `extract_images` gives black and white scans in JBIG2, the compression of
  many scanners and scanned books, as PNG files.

### OZARU ENGINE

- `filters::decode_jbig2` decodes JBIG2, written for the engine from ITU-T
  T.88: the MQ arithmetic decoder, generic regions with their four templates,
  typical prediction and adaptive pixels, MMR, refinement, symbol dictionaries
  and text regions with the arithmetic coder or Huffman tables, the fifteen
  standard tables and custom ones, and halftones with their patterns. Damaged
  regions are left out with a `DamagedJbig2Data` diagnostic, and every region
  counts against the limits. Halftones coded with MMR, and refinement in
  Huffman coded symbol dictionaries, aren't read yet.
- The arithmetic decoder decodes the test sequence of the standard. The corpus
  gets `images-jbig2.pdf`, written by `tests/corpus/jbig2.py`, an encoder of
  its own that codes that sequence too: the engine's pixels are MuPDF's,
  every one. A `jbig2` fuzz target runs in CI.

## 0.6.0 (2026-11-14)

- `extract_images` gives images in spot inks, such as Pantone colors,
  `/Separation` and `/DeviceN`, as PNG files, in the colors the PDF gives for
  showing those inks.

### OZARU ENGINE

- The new `functions` module reads and evaluates the four kinds of PDF
  functions, written for the engine: tables of samples, interpolated in up to
  eight inputs; exponential; stitching; and the PostScript calculator, with its
  arithmetic, relational, boolean and stack operators and `if` and `ifelse`.
  Evaluating never fails: a calculator program that does gives the lowest
  values of its range.
- `images::ColorSpace::Tinted` holds `/Separation` and `/DeviceN`, and
  `images::pixels` turns their tints into colors through their function, once
  for each tint found. `/None` paints nothing.
- The corpus gets `images-separation.pdf`, with a function of each type; the
  engine reads the tints PyMuPDF does, and gives colors within 1 of MuPDF's,
  but for CMYK. A `functions` fuzz target runs in CI.

## 0.5.3 (2026-11-14)

- `rotate` takes `incremental=True`, which keeps every byte of the original PDF
  and adds the turned pages at its end, as PDF editors do when they save:
  digital signatures stay valid. Protected and damaged PDFs raise a
  `ValueError` asking to save them without it.

### OZARU ENGINE

- `Editor::save_incremental` writes an incremental update: the original file,
  then the objects changed or added, and a cross-reference section with
  `/Prev`, a table or a stream as the file's last one is. The first file
  identifier stays, the second changes. Encrypted files are an
  `EncryptedUpdate` error, files whose cross-reference data was repaired a
  `DamagedUpdate` error. `FileWriter::update` writes such sections.
- Every PDF of the repository that isn't encrypted or damaged reads the same
  after an update, with its pages turned, and qpdf, MuPDF and pypdf read the
  updates.

## 0.5.2 (2026-11-13)

- `merge` joins several PDFs into one file, in order. What the pages of a PDF
  share, such as fonts and images, is saved once, so the joined file is about
  as large as the PDFs together. The password is used for the PDFs that need
  one, and an error names the PDF that couldn't be opened.

### OZARU ENGINE

- `Editor::import_pages` adds pages of another document, with everything they
  use copied as new objects, each once, even objects that refer to each other.
  References to pages not imported become null, and so does an object that
  can't be read.
- Every PDF of the repository reads the same joined after another one, and
  joining all of them, 3,147 pages, gives a file that qpdf, MuPDF and pypdf
  open. The `save` fuzz target imports pages too.

## 0.5.1 (2026-11-13)

- `extract_pages` saves the pages given, in their order, to a new file: pages
  can be left out, moved and repeated. `split` saves a PDF as one file for each
  page, or for each group of `pages_per_file` pages, in a folder, and returns
  their paths. Only what the pages saved use goes into each file, so a page
  taken from a large PDF makes a small file. The bookmarks, forms, named links,
  page labels and accessibility tags of the document are left out.

### OZARU ENGINE

- `Editor::select_pages` keeps the pages given, in order, copying a page
  repeated. Pages left out aren't written, nor what only they use, references
  to them become null, and the entries of the catalog that point at pages are
  removed.
- Every PDF of the repository reads the same with its pages reversed, and the
  files it splits into open without errors in qpdf, MuPDF and pypdf. The `save`
  fuzz target selects pages too.

## 0.5.0 (2026-11-13)

- `rotate` turns pages of a PDF clockwise, all of them or the ones given, and
  saves the result to another file, or to the same one. The new file has the
  whole document, written again without the objects it doesn't use: a damaged
  PDF comes out repaired, and a protected one without its password.

### OZARU ENGINE

- The new `writer` module writes PDF files: `write_object` gives each object
  as PDF syntax that reads back the same; `FileWriter` writes whole files, with
  a classic cross-reference table or with object streams and a cross-reference
  stream; and `Editor` keeps the changes to an open document apart from it, and
  saves both as a new file. Files with object streams are saved with them.
- `Editor::rotate_page` turns a page from the rotation it has or inherits. A
  damaged page tree is saved as a new, flat one, made from the pages the engine
  reads, and pages get the `/MediaBox` and `/Resources` they lack.
- `Page::attribute` gives a page's inheritable attributes as the file has them,
  and `Dictionary::remove` removes an entry.
- Every PDF of the repository reads the same after saving, and the files it
  writes open without errors in qpdf, MuPDF and pypdf. New fuzz targets:
  `write_object` and `save`.

## 0.4.3 (2026-11-13)

- `metadata` reads the XMP metadata of a PDF too: what the information
  dictionary leaves out, such as the title of many PDFs from Word, InDesign or
  ONLYOFFICE, comes from it, and `Metadata.xmp` gives the whole XML.

### OZARU ENGINE

- `document::read_xmp` reads the XMP packet of the catalog's `/Metadata` with
  a small XML reader of its own: the properties of the information dictionary,
  as elements or attributes, with any prefix, `rdf:Alt` in the default
  language, `rdf:Seq` and `rdf:Bag` joined, and ISO 8601 dates.

## 0.4.2 (2026-11-13)

- `extract_images` gives black and white scans as PNG files: fax images in
  Group 3 and Group 4, the CCITT encodings of most scanners. ozaru also reads
  those with lines aligned on bytes, which PyMuPDF misreads.
- Images with transparency come as PNG files with an alpha channel: their soft
  mask, `/SMask`, even of another size, and their `/Mask`, a stencil mask or
  color key ranges. JPEG images keep coming as the PDF has them, without their
  mask.

### OZARU ENGINE

- `filters::decode_ccitt` decodes `/CCITTFaxDecode`, written from ITU-T T.4
  and T.6: Group 3 one- and two-dimensional, Group 4, end-of-line codes,
  byte-aligned lines and `BlackIs1`. Damaged data gives the rows read, and the
  rest white.
- `images::read_image` gives the opacity of an image from its mask, and
  `images::image_file` writes it as the alpha of the PNG file.
- The corpus gets `images.pdf`, and `compare.py` writes `images.tsv`, the
  pixels of each image as PyMuPDF decodes them: the engine's are the same, but
  for CMYK, which PyMuPDF turns into RGB with color management.

## 0.4.1 (2026-11-11)

- `extract_images` gives images in every common color space as PNG files: CMYK,
  palettes, ICC profiles, Lab and calibrated gray and RGB, with 1, 2, 4, 8 or 16
  bits for each component and their `/Decode`, and stencil masks, black where
  they paint. The pixels are the same as PyMuPDF's. CMYK and ICC colors are
  turned into RGB without a color profile.

### OZARU ENGINE

- `images::read_color_space` reads the color space of an image, and
  `images::pixels` turns its samples into gray or RGB of 8 bits. Palettes are
  turned into colors once, and gray and RGB of 8 bits are copied as they are.

## 0.4.0 (2026-11-11)

- `extract_images` returns every image of a PDF with its page, its box and its
  size in pixels, and the image as a file you can `save`: JPEG and JPEG 2000
  photos exactly as the PDF has them, and gray and RGB images as PNG files.
  Images painted through patterns, as ONLYOFFICE writes them, are found too.
  See [Extract images](tutorial/extract-images.md).

### OZARU ENGINE

- Phase 10 starts: the content of a page gives its images, image XObjects and
  inline images, each with the matrix that places it, so its box on the page.
  `images::read_image` reads what an image is, its size, bits, color space and
  whether it is a stencil mask, with the abbreviations of inline images written
  out, and its data, with every filter decoded but the image filter at the end,
  such as `/DCTDecode`, which is given with its parameters.
- `images::image_file` gives an image as a file: JPEG and JPEG 2000 images as
  the PDF has them, byte for byte, and images of gray or RGB pixels of 8 bits
  as PNG files, written by the engine. `images::document_images` gives every
  image of every page with its box and its file, reading an image painted
  several times once.
- Images painted through tiling patterns, as ONLYOFFICE paints them, are found
  too: a tiling pattern that fills an area is run once on the page, with its
  matrix from the default space of what uses it. Its text isn't text of the
  page.

## 0.3.3 (2026-11-09)

- `extract_blocks` returns the blocks of text of a PDF, its paragraphs,
  headings and the pieces of a page that stand apart, each with its page, its
  text and its box. Every `Word` has the `block` it is in.

- `extract_text` and `extract_words` read columns painted row by row, the
  first line of each column and then the second, one column after the other,
  as a person reads them. Before, each row of the columns came as one line.
  Tables, whose cells are short or span several lines, stay row by row.
- Arabic and Hebrew come in reading order, from right to left, however the PDF
  paints their letters, and the numbers and Latin words inside them keep
  theirs.

### OZARU ENGINE

- Blocks: `text::page_blocks` and `text::document_blocks` put the lines of a
  page together into paragraphs, headings and cells, each with its box. A
  block ends where a paragraph does, after a heading in another size, where the
  text turns, and where the next line is beside the block instead of under it.
- Columns painted row by row are found by the gutter between them, the space
  that runs down through their rows, and read one after the other:
  `text::read_columns`. Only when every row has text on both sides but the last
  ones, and the text reads as prose.
- Lines with letters of scripts written right to left are read as they are
  seen, from left to right, and put in reading order with the Unicode
  Bidirectional Algorithm, with the `unicode-bidi` crate. The corpus gets
  `fonts-pango-rtl.pdf`, written by Pango.
- Vertical text is checked as lines, words and blocks: each column is a line
  read from the top down, with boxes down the page, and a column further left
  than usual starts a paragraph.

## 0.3.2 (2026-11-09)

- `extract_words` returns every word of a PDF with its page, its line and its
  box, in points from the top left corner of the page, as PyMuPDF measures
  them. See [Find words on the page](tutorial/find-words.md).
- Bullets that PDFs write with the unused codes of WinAnsiEncoding, as
  ReportLab does, are read as `•`, as the standard says. Before they were
  lost, and the text after them was placed too far left.
- Text that a PDF paints further back on the same line, as some footers do,
  is separated by a space from the text before it. Before, the two were
  joined into one word.

### OZARU ENGINE

- Phase 9 starts: each character has a box on the page, as wide as its glyph
  and as tall as its font, from the `/Ascent` and `/Descent` of the font, the
  Adobe metrics of the standard fonts, or the `/FontBBox`. Boxes turn and scale
  with the text, and run down the page in vertical writing.
- Words, with their boxes, line by line: `text::page_words` and
  `text::document_words`. A word ends at a space, painted or found in a gap.
  They are compared with PyMuPDF's on the corpus: the same words, with the
  same box for embedded fonts.

## 0.3.1 (2026-11-09)

- `extract_text` leaves out the spaces at the start of each line, as it
  already did at the end. Some PDFs paint them to indent a line.
- `page_count` and `extract_text` are faster on long documents: pages that
  share their fonts and other resources no longer copy them when the PDF is
  opened. `page_count` takes about 10% less on a PDF of 500 pages, and
  `extract_text` about 25% less.

## 0.3.0 (2026-11-09)

- `extract_text` reads every PDF with OZARU ENGINE, ozaru's own engine, and
  `pdf_oxide` is gone: ozaru no longer has any other PDF library inside. The
  text is the same as in 0.2.5 on almost every PDF we test with, but spaces
  and line breaks may change in some files.
- `extract_text` reads PDFs whose page tree is destroyed, as `page_count` and
  `page_info` already did. Before, they raised `ValueError`.
- Pages without content are empty without a `PageWarning`. Before, some of
  them made the reader crash and were reported as damaged.
- Text outside the visible area of a page, which no viewer shows, is left
  out, and `extract_text` uses the text a PDF gives for ligatures and words
  drawn as shapes, its `/ActualText`.
- A `PageWarning` also reports a page whose content could only be read in
  part.

### OZARU ENGINE

- Phase 6 starts: fonts map character codes to glyph names with the standard
  encodings of PDF (Standard, MacRoman, WinAnsi, Symbol and ZapfDingbats) and
  the `/Differences` of each font.
- Glyph names map to Unicode with the Adobe Glyph List, including names such as
  `uni00F1`, `f_f_i` and `a.sc`.
- The wheels include `THIRD_PARTY_NOTICES.md`, with the notice of the Adobe
  Glyph List that the engine uses.
- ToUnicode CMaps are read, the tables that map character codes to text in
  most PDFs with embedded fonts, including codes that map to several characters.
- Simple fonts (Type 1, TrueType and Type 3) give the text and width of each
  character code.
- The standard 14 fonts, such as Helvetica or Times, have their glyph widths
  from Adobe's metrics when a PDF doesn't give them, also under the names that
  writers use for them, like Arial or Times New Roman.
- Composite fonts (Type 0), the ones used for Chinese, Japanese, Korean and most
  embedded fonts of modern PDFs, give the text and width of each code, with the
  Identity and Unicode CMaps and the CMaps embedded in the file.
- Fonts whose PDF doesn't say what their characters are get their text from the
  embedded font: the built-in encoding of Type 1 fonts, as in many PDFs made
  with LaTeX, and the tables of TrueType fonts without a ToUnicode CMap.
- Phase 6 is complete: the 48 fonts of the test corpus are read without
  problems, and they match pdfminer wherever pdfminer follows the PDF standard.
  The review is in `design/engine.md`.
- Phase 7 starts: content streams, the programs that paint each page, are read
  as operators and their operands, including inline images, and syntax that
  can't be read is skipped instead of stopping the page.
- The graphics state is tracked: `q` and `Q` save and restore it, and `cm`
  moves, scales and rotates what is painted after it.
- The text state is tracked too: the font and size, character and word
  spacing, horizontal scaling, leading, rise and rendering mode, and the text
  matrices that `Td`, `TD`, `T*` and `Tm` move.
- Content streams run in the engine: `Tj`, `TJ`, `'` and `"` give each glyph
  with its position on the page, its font and size, its text and its width,
  and a page with several content streams is read as one.
- Vertical text, as in Japanese or Chinese written top to bottom, is placed
  with the vertical metrics of its font, `/W2` and `/DW2`.
- Form XObjects, the reusable pieces of content that headers, footers, logos
  and stamps are often made of, are painted with their own matrix and
  resources. Forms that paint themselves, or are nested too deeply, are
  skipped instead of hanging the engine.
- Marked content is followed: each glyph knows the `BMC`/`BDC` sequences it
  is in, with their tags, `/MCID` and `/ActualText`, the text that a ligature
  or a drawn word stands for.
- Pages whose content is damaged, cut short, in streams that can't be decoded
  or locked by a password give what can be read, and every page of the
  repository's PDFs runs. A new fuzz target, `content`, runs random content
  streams, and the `document` target runs the content of its pages too.
- Phase 7 is complete: every glyph of the test corpus is placed with the font,
  size and position that pdfminer gives it, wherever pdfminer follows the PDF
  standard. The review is in `design/engine.md`.
- Phase 8 starts: the glyphs of a page become text, with the `/ActualText`
  of marked content in place of the glyphs it stands for, and glyphs painted
  twice to look bold kept once.
- The characters of a page are put together into lines: those on the same
  baseline are one line, superscripts and subscripts included, and so are the
  cells of a table row.
- Spaces are found where a PDF leaves a gap between words instead of painting
  a space, as many writers do with `TJ`, while kerning stays inside words.
- The text of each page and of a whole document is put together: lines in the
  order they were painted, an empty line between paragraphs, pages separated
  by a form feed as `extract_text` does, and text outside the visible area of
  the page left out, as viewers don't show it.
- The text the engine extracts is compared with ozaru 0.1.7, pypdf and PyMuPDF
  on every PDF of the repository: 39 of 41 are 98% alike or more once spaces
  are normalized, and the other two are where the engine reads the text
  right and the others don't.
- Phase 8 is complete: `extract_text` runs on the engine. The review is in
  `design/engine.md`, and the README compares its speed with ozaru 0.1.7,
  pypdf and PyMuPDF.

## 0.2.5 (2026-11-08)

- Passwords with special characters work as they are typed: they are normalized
  with SASLprep, as the standard says for AES-256 PDFs, so that, for example, a
  no-break space is a space. Before, only `extract_text` normalized them.
- `page_count` and `page_info` read PDFs whose page tree is destroyed, which
  pypdf, Poppler and ozaru 0.2.4 can't open: the pages are rebuilt from the file.
  `extract_text` can't read them yet.
- `Metadata` and `PageInfo` can be compared with `==`, and used in sets and as
  dictionary keys. Before, two equal ones compared as different.

### OZARU ENGINE

- When the root of the page tree is destroyed, the pages are rebuilt from the
  page objects of the file, in the order they appear in it, keeping what they
  inherit from the page tree nodes that survive.

## 0.2.4 (2026-11-08)

- Add a `password` keyword argument to every function, for PDFs protected with a
  password. Either the user or the owner password works.
- Raise `ozaru.PasswordError`, a new subclass of `ValueError`, when a PDF needs
  a password and none was given, or the password is incorrect. Before, a missing
  password raised a plain `ValueError`.

### OZARU ENGINE

- The owner password of an encrypted PDF opens it too, like its user password,
  as the standard allows. Before, only the user password did.

## 0.2.3 (2026-11-08)

- Add `ozaru.page_info`, which returns the size and rotation of every page of a
  PDF as a list of `ozaru.PageInfo`. `width` and `height` are in points, as a
  viewer shows the page, rotated, and `media_box` and `crop_box` give the boxes
  the PDF defines. A page too damaged to read emits a `PageWarning`. It reads
  with OZARU ENGINE and, like `page_count`, works on most PDFs protected with a
  password.

## 0.2.2 (2026-11-08)

- Add `ozaru.metadata`, which returns the title, author, subject, keywords,
  creator, producer and dates of a PDF as an `ozaru.Metadata` object. The dates
  are `datetime` objects, with their time zone when the PDF gives one. It reads
  with OZARU ENGINE, also when the pages of the PDF are too damaged to count, and
  raises `ValueError` for PDFs protected with a password.

## 0.2.1 (2026-11-06)

- `page_count` is faster than in 0.2.0: about 17% on small files and 24 to 38%
  on files with hundreds of pages. It is many times faster than pypdf, and
  faster than ozaru 0.1.7 on small files, but about three to five times slower
  than 0.1.7 on files with hundreds of pages, because it reads every page
  instead of trusting the declared page count.
- Test the Apple Silicon wheel with Python 3.10 only, since GitHub has few of
  those machines and a test that waits too long for one stopped two releases.

## 0.2.0 (2026-11-06)

- `page_count` now uses OZARU ENGINE, ozaru's own PDF engine, instead of
  `pdf_oxide`. It counts the same pages on every PDF we test with, and it walks
  the page tree instead of trusting the page count a file declares, which is
  often wrong in damaged files. `extract_text` still uses `pdf_oxide`, until 0.3.0.
- The messages of the `ValueError` that `page_count` raises have changed. They
  now say where the file is damaged, such as `Could not open the PDF: missing
  startxref at byte 6533`. The exception types are the same.
- `page_count` raises `ValueError` with "protected with a password" for the rare
  encrypted PDFs whose pages can't be counted without the password.

### OZARU ENGINE

- **Phase 5, pages:** finds the document catalog, the entry point to the pages,
  also in files where it is missing or damaged, and lists the pages in order,
  even from page trees that are very deep, loop back on themselves or have a
  wrong page count. Each page gets its size, visible area, rotation and
  resources, including the ones it inherits from the page tree. The document
  information (title, author, dates) is read, including in encrypted files. Its
  page counts match ozaru 0.1.7, pypdf and Poppler on every test PDF, including
  new ones with deep page trees, incremental updates, AES encryption and PDF 1.0
  to 2.0.

## 0.1.7 (2026-11-06)

- Stop printing Rust's `panicked at` messages to the terminal when a damaged page
  crashes the PDF library. The crash was already handled, and is still reported
  as a `PageWarning` or a `ValueError`.
- Test the wheels for Linux, macOS and Windows on their own platforms, with
  Python 3.10 and 3.14, before every release.

### OZARU ENGINE

ozaru is getting its own PDF engine, written in Rust, to replace `pdf_oxide`. It
isn't used by `extract_text` or `page_count` yet: they will switch to it one at a
time, starting with `page_count` in 0.2.0. Its plan is in
[design/engine.md](https://github.com/Jair-dev57/ozaru/blob/main/design/engine.md).

- **Phase 1, syntax:** reads the objects a PDF is made of: numbers, strings,
  names, arrays and dictionaries.
- **Phase 2, indirect objects and streams:** reads numbered objects
  (`4 0 obj ... endobj`) and the data of streams.
- **Phase 3, document loading:** finds every object of a file through its
  cross-reference data, including incremental updates and compressed object
  streams, decompresses Flate data, and repairs files whose cross-reference data
  is broken.
- **Phase 4, filters and decryption:** decodes every compression filter used for
  text (Flate, LZW, RunLength, ASCIIHex and ASCII85) and decrypts encrypted PDFs:
  RC4 and AES-128 and AES-256, from the oldest revision of the standard to the
  newest. Files that open without a password are decrypted on the fly.
## 0.1.6 (2026-11-02)

- Raise the same exceptions as Python's `open()` for file problems:
  `PermissionError` and `IsADirectoryError` instead of `ValueError`, plus
  `NotADirectoryError` and `OSError`. They include `errno` and `filename`.
- Raise `ValueError` for a path that contains a null byte, instead of
  `FileNotFoundError`.
- Change the `FileNotFoundError` message to match Python's: `[Errno 2] No such
  file or directory: 'report.pdf'`.

## 0.1.5 (2026-11-02)

- Keep the text of the other pages when one page can't be read, and emit an
  `ozaru.PageWarning` with the page number and the reason. The page used to be
  dropped silently, and a crash in one page lost the whole document.

## 0.1.4 (2026-11-01)

- Raise `ValueError` in `extract_text` for PDFs that need a password, instead of
  silently returning an empty string.
- Create a GitHub release for each new version.

## 0.1.3 (2026-11-01)

- Release the GIL while reading a PDF, so other Python threads keep running and
  several PDFs can be read in parallel.

## 0.1.2 (2026-11-01)

- Fix a bug where a damaged PDF could make later PDFs silently lose text in the
  same process.
- Raise `ValueError` for damaged PDFs that used to raise `PanicException`, which
  `except Exception` can't catch.

## 0.1.1 (2026-11-01)

- Accept `pathlib.Path` and other path-like objects in `extract_text` and
  `page_count`.
- Translate error messages to English.
- Rewrite the README in English.
- Add this documentation site.

## 0.1.0 (2026-11-01)

First release.

- Add `extract_text` to get the text of a PDF.
- Add `page_count` to get the number of pages of a PDF.
