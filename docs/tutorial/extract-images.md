# Extract images

`ozaru.extract_images` returns every image of a PDF as an `Image`: the page it
is on, its box, its size in pixels and the image itself, as a file you can save.

The examples use the [sample brochure](../assets/brochure.pdf){ download }, a
page with a photo and a logo.

## Save every image

```python
--8<-- "docs_src/extract_images.py"
```

Output:

```text
--8<-- "docs_src/extract_images.out"
```

`format` tells you what kind of file `data` holds, so you know which extension to
give it:

| `format` | What it is |
|----------|------------|
| `"jpeg"` | A JPEG photo, exactly as it is stored in the PDF, without losing quality. A photo with a transparency mask, or in CMYK, comes as `"png"` instead. |
| `"jp2"`  | A JPEG 2000 image, also as it is stored in the PDF. One with a mask, or with its own transparency (`/SMaskInData`), is given as a PNG with that transparency instead. |
| `"png"`  | An image ozaru writes as a PNG file from its pixels, with its transparency as the alpha channel. |

`save(path)` writes `data` to a file, and `data` gives you the same bytes, for
example to send them somewhere without saving them first.

## Where an image is

The box of an image, `x0`, `y0`, `x1` and `y1`, is measured as the box of a word
is: in points from the top left corner of the page, before the page is rotated.
An image painted several times, like a logo on every page, comes once for each
time it is painted.

## How an image is placed

Besides its box, an `Image` says how it sits on the page: `matrix` (the same
`(a, b, c, d, e, f)` as PyMuPDF's `transform`), the four corners in `quad`,
`rotation` in degrees counterclockwise, `flipped` if it is mirrored,
`display_size` in points and `dpi`, the resolution it has once placed:
a 2000-pixel photo drawn 5 inches wide has 400 dpi, and a scan placed small has
more than it needs. `opacity` is the one it was painted with, `colorspace` and
`bpc` describe its pixels, and `xref` is the number of its object in the file
(`None` and `inline` for one written in the page).

```python
for image in ozaru.extract_images("brochure.pdf"):
    if image.dpi and image.dpi[0] < 150:
        print(f"page {image.page}: {image.dpi[0]:.0f} dpi, too low to print")
```

If you only need where the images are, `ozaru.extract_images(path, data=False)`
doesn't decode them: it gives the place, size and color space of each one,
without a file (`data` and `format` are `None`), as fast as reading the pages.

`width` and `height` are the size of the image in pixels, which has nothing to do
with the size it has on the page: a large photo can be painted small.

## Scans, transparency and spot inks

Images with transparency, like a logo cut out of its background, come as PNG
files with an alpha channel, so the background stays transparent. Black and
white scans come as PNG files too, in fax encoding or in JBIG2, the compression
of many scanners. So do images in spot inks, such as a Pantone color,
`/Separation` and `/DeviceN`, with the colors the PDF gives for showing those
inks on screen.

## Images ozaru can't give yet

A damaged image comes with its page, box and size, but with `format` and
`data` set to `None`, and `save` raises `ValueError` for it. So do the few
images that use JBIG2 features ozaru doesn't read yet; see
[Limitations](../reference/limitations.md).

Next: [extract drawings](extract-drawings.md).
