# Make a PDF smaller

`ozaru.compress` saves a PDF smaller **without losing anything**: the pages show the same, pixel for pixel, and the
text, images, fonts, forms and bookmarks stay.

```python
import ozaru

report = ozaru.compress("catalog.pdf", "catalog-small.pdf")
print(report.size_before, report.size_after)   # 16703824 15652209
print(f"{1 - report.ratio:.0%} smaller")       # 6% smaller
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
- **Fonts subset** (`subset_fonts=True`): a font embedded whole, as some programs do, keeps only the glyphs
  the document shows, on its pages, in what they draw and in the appearances of annotations; and a font
  already subset loses the metrics and names its missing glyphs still had. The font gets the subset prefix in
  its name (`ABCDEF+Arial`). Text reads and copies the same; adding new text with that font later may lack
  letters, so the fonts of a form (`/DR`), which filling a field needs, stay whole.
- **Pictures without loss** (with `deflate`): pictures that aren't JPEG are written again smaller with the same
  pixels: in gray when an RGB picture has only grays, with fewer bits when it has only two or four levels, and with
  the PNG predictor that suits each row.

Objects nothing points at are always left out, and a damaged file is written repaired. A protected PDF needs its
`password=` and is saved without it.

How much it saves depends on the file. Files made by programs that write little compression (some generators of
invoices, contracts and reports) get a quarter to a half smaller, and those with fonts embedded whole much more:
a page of text in Liberation Serif saved by PyMuPDF's `insert_font` goes from 218 KB to 19 KB. Files of photographs change little, since their
pictures are already compressed; making those smaller means lowering the quality of the pictures, which `compress`
does only when asked.

## Fast web view

A PDF on a website opens faster linearized: the first page comes first in the file, with a table of where every
other page is, so a browser shows it while the rest is still arriving.

```python
report = ozaru.compress("catalog.pdf", "catalog-web.pdf", linearize=True)
print(report.linearized)   # True
```

It is off unless given. The objects aren't packed into object streams then, so the file comes out a little larger
than without it: 1 to 6 % on the real files above. Bookmarks come with the first page when the document opens
showing them. A file without pages is written as usual, with `linearized` false. Saving the file again with
another program usually undoes it.

## Pictures with fewer pixels or as JPEG

Two options make pictures smaller by losing detail, and both are off unless given:

```python
report = ozaru.compress("catalog.pdf", "catalog-web.pdf", max_dpi=150, jpeg_quality=80)
print(report.images_downsampled, report.images_to_jpeg)   # 3 11
print(f"{1 - report.ratio:.0%} smaller")                  # 30% smaller
```

- **`max_dpi`**: a picture shown at more dots per inch than this (with a margin of 10 %) gets fewer pixels, the
  average of those it had, at the largest size the pages show it. 150 is enough for a screen, 300 for printing.
  A JPEG that gets fewer pixels is written as JPEG again; any other picture stays without loss.
- **`jpeg_quality`** (1 to 100): photographs are written as JPEG at this quality when that makes them smaller.
  Pictures of text, drawings and flat colors usually stay without loss, which is smaller for them.

Soft masks (transparency) get as few pixels as their pictures and are never written as JPEG. Left as they are:
pictures with a `/Decode` array or a color key mask, CMYK, spot colors and Lab, 16 bits, JPEG 2000, JBIG2 and fax
pictures, and the pictures inside the content of a page.

From the terminal: `uvx ozaru compress catalog.pdf -o small.pdf [--no-deflate] [--keep-duplicates] [--no-clean] [--keep-layout] [--no-subset] [--linearize] [--max-dpi 150] [--jpeg-quality 80]`.

## Against PyMuPDF

On 11 real files (catalogs with photographs, guides, invoices, contracts) `compress` writes smaller files than
PyMuPDF's `save(garbage=4, deflate=True, use_objstms=1)` on every one, and on the 40 files of the engine's tests
17 % smaller in total (on four of them with images PyMuPDF's is up to 0.6 % smaller). MuPDF, pypdf and qpdf read
every result, with the same pages and text. It is slower on files with large images, which it compresses again:
0.5 s for a catalog of 17 MB, against 0.1 s.

Against PyMuPDF's `subset_fonts()` before the same save: on the files above, smaller or at most 2 % larger; it
also subsets Type 1 and OpenType fonts PyMuPDF leaves whole (a page from Ghostscript without subsetting: 44 KB
against 139 KB). The pages MuPDF draws are the same, pixel for pixel, on every page of these files.

Linearized, against qpdf's `--linearize --object-streams=generate`: smaller on 5 of 9 real files, and qpdf's
check of linearization passes on every one.

With `max_dpi=150, jpeg_quality=80`, against PyMuPDF's `rewrite_images(dpi_threshold=165, dpi_target=150,
quality=80)` and the same save, on 8 real files with photographs: smaller on 7 (on the other, 1 KB larger), 2 to 5
times faster, with pages that differ from the original by a PSNR of 36 to 57 dB. Ghostscript's `/ebook` writes
some files smaller, at 31 to 42 dB and 10 to 100 times slower.

Next: [check that a PDF is sound](validate.md).
