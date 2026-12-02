# Make a PDF from pictures

`ozaru.images_to_pdf` puts JPEG and PNG pictures into a PDF, one page each, in the order you give them. It is what
you want to turn photos of a document, screenshots or scans into one file.

```python
import ozaru

ozaru.images_to_pdf(["page1.jpg", "page2.jpg", "page3.png"], "scan.pdf")
```

By default each page is **as big as its picture** (one point for each pixel). Choose the page instead:

```python
# Every picture on an A4 page, with a margin of 20 points, centered
ozaru.images_to_pdf(photos, "album.pdf", page_size="a4", margin=20)

# As big as the picture at 300 pixels per inch (a scan of 2480 x 3508 pixels is an A4 page)
ozaru.images_to_pdf(scans, "scan.pdf", dpi=300)

# Any size, in points
ozaru.images_to_pdf(photos, "cards.pdf", page_size=(400, 300))
```

`page_size` is `"image"` (the default), the name of a paper (`"a4"`, `"a3"`, `"a5"`, `"letter"`, `"legal"`,
`"tabloid"`...) or `(width, height)`. On a paper, the picture is scaled to fit inside the margin and centered, and
**the page is turned to the shape of the picture**: a wide photo gets a landscape page. Force it with
`orientation="portrait"` or `orientation="landscape"`.

## Photos from a phone

A phone saves its photos the way the sensor sees them and writes in the file (the Exif tag) which way to turn
them. ozaru reads that tag and draws the photo **upright**, as every viewer does, with the page the right shape.
(All eight tags are checked against Pillow, pixel for pixel.)

## What goes into the file

A JPEG is written **as it is**, without decoding it or compressing it again, so it costs no quality and no time:
the PDF is a little bigger than the pictures. A PNG keeps its colors and its transparency (a PNG with a
transparent background shows what is under it on the page). From memory or from a URL too:

```python
ozaru.images_to_pdf([photo_bytes, "https://example.com/logo.png"], "out.pdf")
```

From the terminal:

```console
$ uvx ozaru images-to-pdf *.jpg -o album.pdf --page-size a4 --margin 20
```

## Errors

If a picture can't be used, the message says which one and nothing is written: `Picture 2 isn't a JPEG or PNG
file`, or `photo.jpg is damaged`. GIF, TIFF, BMP and WebP aren't supported yet.

Next: [lines, headings and regions](headings-and-regions.md).
