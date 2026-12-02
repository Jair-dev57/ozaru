# Draw a page as an image

`ozaru.render_page` draws a page of a PDF as a picture, PNG by default:

```python
--8<-- "docs_src/render_page.py"
```

Output:

```text
--8<-- "docs_src/render_page.out"
```

The arguments are the PDF and the number of the page, counted from 1, as
`page_info` numbers them. A page the PDF doesn't have raises an `IndexError`.
The result is the bytes of the PNG file: write them to a file, as above, or send
them somewhere without saving them.

## The size of the image

`scale` is how many pixels each point of the page takes. A point is 1/72 of an
inch, so the default, 1, draws 72 dots per inch, and 2 draws 144. The size in
pixels is rounded up: an A4 page, 595.28 by 841.89 points, is 596 by 842 pixels
at scale 1 and 1191 by 1684 at scale 2.

The image is of the page as a viewer shows it: its crop box, turned by the
rotation the page has. A scale that would make an image of more than 256 MB
raises a `ValueError`: use a smaller one.

Or by dots per inch, which is what printers and scanners count: `dpi=300` is `scale=300/72`. The dots per
inch go into the file, so other programs show it at its size.

## Formats, gray and transparency

```python
ozaru.render_page("report.pdf", 1, format="jpeg", quality=85, dpi=150)   # JPEG, smaller
ozaru.render_page("report.pdf", 1, format="tiff", gray=True, dpi=300)    # a gray TIFF for archives
ozaru.render_page("report.pdf", 1, alpha=True)                           # PNG with transparent paper
```

`format` is `"png"`, `"jpeg"` (with `quality` from 1 to 100), `"bmp"`, `"pnm"` (PPM, or PGM in gray) or
`"tiff"`. All are written by ozaru, the JPEG with its own encoder. `gray=True` gives shades of gray; `alpha=True`
leaves the paper transparent, so a page with a logo can go over something else (PNG and TIFF keep it; the other
formats are painted on white).

## Only a part of the page

`clip=(x0, y0, x1, y1)` draws only that box, in points from the top left corner of the page, as the boxes of words
and regions are measured. Only that part is drawn, so it is fast even at a large scale:

```python
table = next(r for r in ozaru.extract_regions("report.pdf") if r.kind == "table")
png = ozaru.render_page("report.pdf", table.page, clip=table.bbox, dpi=200)
```

## Many pages at once

`ozaru.render_pages` draws every page (or `pages=[...]`) to files in a folder, several at the same time, one for
each core of the computer, and returns their paths in the order of the pages:

```python
paths = ozaru.render_pages("catalog.pdf", "pictures", format="jpeg", dpi=100)
# [PosixPath('pictures/page-1.jpg'), PosixPath('pictures/page-2.jpg'), ...]
```

On a 34 page catalog at 100 dots per inch in JPEG it takes 0.11 seconds on a computer of 12 cores, and drawing them
one by one, 0.6 (PyMuPDF takes 0.7). From the terminal: `uvx ozaru render-pages catalog.pdf -o pictures --format
jpeg --dpi 100`, and `uvx ozaru render report.pdf 1 -o page.jpg` for one page (the extension says the format).

## What is drawn

Text, lines and shapes with their colors, transparency and clipping, and images,
including those with a mask. Transparency includes opacity, groups of objects
painted as a whole, blend modes such as Multiply, and soft masks. Patterns that
repeat and gradients (axial, radial and function-based) are drawn too. The page
is drawn on white paper, as the writer of the PDF saw it.

Annotations are drawn with their appearance: notes, highlights, shapes, and the
widgets of form fields with what they hold. Pass `annotations=False` to leave them
out. See [Read the annotations](read-annotations.md).

The fonts are the ones embedded in the PDF: TrueType, CFF, Type 1 and Type 3
fonts, simple and composite. A font that isn't embedded, such as Helvetica, is
drawn with a font of similar shape and the same measures.

Gradients of every kind are drawn: axial, radial and function-based, and the meshes of triangles and of
Coons and tensor-product patches that Illustrator, Inkscape, LibreOffice and Cairo write. What is left out is
listed in [Limitations](../reference/limitations.md).

## Protected and damaged PDFs

Pass `password` for a protected PDF, as with every function. A damaged page is
drawn empty, and a `PageWarning` tells you its number, as in
[Handle errors](handle-errors.md#pages-that-cant-be-read).
