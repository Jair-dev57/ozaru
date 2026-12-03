# Make a PDF smaller

`ozaru.compress` saves a PDF smaller **without losing anything**: the pages show the same, pixel for pixel, and the
text, images, fonts, forms and bookmarks stay.

```python
import ozaru

report = ozaru.compress("catalog.pdf", "catalog-small.pdf")
print(report.size_before, report.size_after)   # 16703824 15935105
print(f"{1 - report.ratio:.0%} smaller")       # 5% smaller
```

What it does, all on by default:

- **Object streams** (`object_streams=True`): the objects that aren't streams (the dictionaries of pages, fonts,
  annotations...) are packed together and compressed, with a compressed cross-reference table. Readers since PDF
  1.5 (2003) read them. `False` writes a classic table; `None` writes it as the original was.
- **Compression** (`deflate=True`): streams without compression are compressed, and compressed ones are compressed
  again when that makes them smaller. JPEG, JPEG 2000, JBIG2 and fax images keep their data as it is, without the
  extra filters some programs put around it. XMP metadata stays readable.
- **Duplicates** (`merge_duplicates=True`): objects that are the same, byte for byte, are kept once: a font or
  picture embedded twice, the same logo on every page, the pages of a document merged with itself. Pages,
  annotations and form fields are never merged.

- **Clean content** (`clean=True`): the drawing instructions of each page, and of the forms it draws, are
  written again in their shortest form, without the ones that change nothing (a color set to the color it already
  is, a state saved and restored with nothing drawn in between); the fonts, images and other resources a page lists
  but never uses are left out. A page's several content streams become one. Content with errors is left as it is.

Objects nothing points at are always left out, and a damaged file is written repaired. A protected PDF needs its
`password=` and is saved without it.

How much it saves depends on the file. Files made by programs that write little compression (some generators of
invoices, contracts and reports) get a quarter to a half smaller. Files of photographs change little, since their
pictures are already compressed; making those smaller means lowering the quality of the pictures, which `compress`
never does.

From the terminal: `uvx ozaru compress catalog.pdf -o small.pdf [--no-deflate] [--keep-duplicates] [--no-clean] [--keep-layout]`.

## Against PyMuPDF

On 11 real files (catalogs with photographs, guides, invoices, contracts) `compress` writes smaller files than
PyMuPDF's `save(garbage=4, deflate=True, use_objstms=1)` on every one, and on the 40 files of the engine's tests
17 % smaller in total (on four of them with images PyMuPDF's is up to 0.6 % smaller). MuPDF, pypdf and qpdf read
every result, with the same pages and text. It is slower on files with large images, which it compresses again:
0.4 s for a catalog of 17 MB, against 0.1 s.

Next: [compare two PDFs](compare-pdfs.md).
