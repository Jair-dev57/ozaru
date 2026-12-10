# Limitations

ozaru is in early development, so its API may change between releases. These are
the current limitations (checked again at 0.12.4):

| Limitation | What to do for now |
|------------|--------------------|
| No OCR, so scanned documents may return little or no text. | Run an OCR tool first. |
| Layers follow the configuration a PDF opens with: the states it asks for when printing or at a zoom (`/AS`), and its other configurations, aren't used, and reading a hidden layer means showing it with `set_layers` first (`search` has `hidden=True`). | Save a copy with `set_layers` that shows what you want to read. |
| `tags` reads the text of the marked content of pages; content an element takes from a form XObject by `/Stm` has none in `text`, and the attributes of `/A` and `/C` (a table cell's span, a list's numbering) aren't given yet. `set_tags` changes elements that are objects of their own, not those written inside their parent, and joining tagged PDFs keeps the first one's names for its own types (role map) where both have one. | Coming in later versions. |
| `extract_images` doesn't give yet JBIG2 scans that use halftones coded with MMR, or symbols refined in Huffman coded dictionaries, both rare: they come with their box and size, without `data`. CMYK colors are turned into RGB without a color profile. JPEG 2000 images that use progression order changes, packed packet headers or regions of interest other than the usual one aren't decoded (they are given as they are). JPEG images with arithmetic coding or 12-bit samples, which are very rare, are given as they are, even if they have a mask. | Coming in later versions. |
| `render_page` draws fonts that aren't embedded with a font of similar shape, and the edges of mesh gradients without smoothing, as Poppler and Ghostscript do. | Embed the fonts. |
| `fill_form` draws text in the field's own font only with Western European characters (others show as `?`), doesn't format numbers or dates by their scripts, and doesn't recalculate fields; signing is `sign`. | Coming in later versions. |
| `extract_pages`, `split` and `merge` leave out the bookmarks, forms, named links, and page labels of the document. `insert_pages`, `replace_pages` and `move_pages` keep the document and its bookmarks, but the bookmarks of inserted pages aren't brought. | Coming in later versions. |
| `rotate`, `extract_pages`, `split` and `merge` save a protected PDF without its password, and write the whole file again, which breaks digital signatures and the fast web view of a PDF. | For `rotate`, pass `incremental=True` to keep the original bytes. Use `encrypt` to protect the result again. |
| `incremental=True` doesn't work on protected or damaged PDFs. | Save a whole new file with `incremental=False`, or protect the PDF with `encrypt` as the last step. |
| `verify_signatures` doesn't check revocation unless asked (`revocation=True`), nor the revocation of the time stamp authority's certificate, nor say whether a change after signing other than validation data is harmless, nor check signatures with Ed25519, DSA, Brainpool curves or MD5. A certificate that names no OCSP server or revocation list can't be checked for revocation. ozaru has no list of authorities. | Pass the certificates you trust in `trusted`, and `revocation=True`. |
| `sign` doesn't sign protected or damaged PDFs, and signs with RSA (PKCS #1 v1.5) and ECDSA on P-256, P-384 and P-521 only. Its own private-key code isn't hardened against timing or power measurements. `ltv` keeps no per-signature `/VRI` entries. | Remove the protection first. On a server, keep the key in a token or key service and pass `signer`. Pass `timestamp` a function to reach an authority some other way. |
| `redact` removes text and images from the pages, not what is outside them: bookmarks, form values, tags, metadata and attachments, or the glyphs of Type 3 fonts and what tiling patterns paint. | Run `sanitize(..., everything=True)` on the result. |
| `redact` removes a JPEG 2000 or stencil image under an area whole, and writes a blanked image as 8-bit gray or RGB. | Coming in later versions. |
| Text you draw has no kerning, ligatures or shaping of complex scripts (Arabic, Indic), and form fields and text boxes use Helvetica. | Use a font of your own for text; fields in other alphabets come later. |
| `extract_headings` and `extract_regions` read the look of the page, not its tags: a title made like the text is a paragraph, and text in images isn't read. | Use the bookmarks, or `to_markdown`, which finds the same headings. |
| `compare` pairs pages by their words, so pages of pictures only are paired by position, and the visual comparison draws both files with ozaru's renderer. | Use `visual=True` and read the report. |
| Columns are read one after the other when the PDF paints them one after the other or row by row, but not in other orders. | Most documents paint their columns one after another, so their text keeps its order. |

Is one of these blocking you? Tell us in the
[issue tracker](https://github.com/Jair-dev57/ozaru/issues).
