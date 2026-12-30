# API

ozaru has its functions, the `Word`, `Block`, `Image`, `Metadata`, `PageInfo`, `Annotation` and `FormField` classes they return,
one exception and one warning class. Every function takes a PDF as its first argument: the path of a file (a `str` or a
`pathlib.Path`), its `bytes` (also a `bytearray` or a `memoryview`), a file opened in
binary mode (`open("file.pdf", "rb")`, `io.BytesIO`, an upload). For a PDF on the web,
pass [`fetch(url)`](#fetch): ozaru never downloads anything by itself. The functions that save a file
(`rotate`, `extract_pages`, `fill_form`, `encrypt`, `split` and `merge`) read their
input the same way and write to a path.

Every function releases Python's GIL while it reads, so you can call them from
several threads at the same time.

`PdfSource` stands for `str | os.PathLike[str] | bytes | bytearray | memoryview | BinaryIO`. `split` names the files of a PDF that isn't a file `part-1.pdf`, `part-2.pdf`... and `merge` says "the PDF from memory" in the message about a damaged one.

## `fetch`

```python
ozaru.fetch(url: str, *, max_bytes: int = 268435456, timeout: float = 60) -> bytes
```

Downloads an `http://` or `https://` URL and returns its bytes, to give to any function:
`ozaru.extract_text(ozaru.fetch("https://example.com/report.pdf"))`.

A string given to another function is always the path of a file; one that starts with `http://` or `https://`
raises `TypeError`. `fetch` asks whatever address it is given, also one inside your network (`http://127.0.0.1`,
a cloud's metadata service): if the URL comes from someone else, check it before calling.

| Argument | Meaning |
|---|---|
| `max_bytes` | The most it downloads (256 MiB); more raises `ValueError`. |
| `timeout` | Seconds for the whole download (60); longer raises `TimeoutError`. |

It raises `ValueError` for another kind of URL, also one a server redirects to, and `OSError` if the server
can't be reached or answers with an error.

## `set_limits`

```python
ozaru.set_limits(*, timeout=None, max_image_pixels=None, max_stream_bytes=None, max_expansion=None, max_pages=None)
```

Sets the limits of everything ozaru reads after this call. They are for the whole process, every thread of it. What
isn't given goes back to its default, so `ozaru.set_limits()` undoes an earlier call. A server that reads files
from strangers may call it once when it starts:

```python
ozaru.set_limits(timeout=10, max_image_pixels=30_000_000, max_pages=2000)
```

| Argument | Meaning | Default |
|---|---|---|
| `timeout` | Seconds each call has. Past them it raises `TimeoutError` and writes no PDF; of `render_pages`, `split` and other calls that write several files, those already written stay. | no limit |
| `max_image_pixels` | Pixels of an image of a PDF; a larger one is left out. | 150,000,000 |
| `max_stream_bytes` | Bytes one stream can decode to, and the size of a drawn page. | 268,435,456 |
| `max_expansion` | Bytes the streams of a document can decode to beyond a hundred times their size, all together. | 1,073,741,824 |
| `max_pages` | Pages of a document; one with more can't be opened. | 1,000,000 |

These limits don't cap the memory of the process: for that, use what your system has (a container's limit,
`ulimit`). The time of `fetch` has its own argument.

## `extract_text`

```python
ozaru.extract_text(path: PdfSource, *, password: str | None = None) -> str
```

Returns the text of the whole document. Pages are separated by a form feed
character (`\f`).

The text of each page is laid out like this:

- Lines come in the order the PDF paints them, which is the reading order of
  most documents, separated by `\n`. Spaces at the start and end of a line
  are left out.
- Columns of text come one after the other, from left to right, also when the
  PDF paints them row by row. Tables stay row by row.
- Arabic and Hebrew come in reading order, from right to left, with the
  numbers and Latin words inside them in theirs.
- Vertical text, as in Japanese and Chinese, comes column by column, each
  from the top down, in the order the PDF paints the columns: from right to
  left in most documents.
- An empty line separates paragraphs: lines further apart than the usual
  distance between the lines of the page.
- Spaces are added where the PDF leaves a gap between words instead of a
  space, and the pieces of a table row are one line, separated by spaces.
- Text outside the visible area of the page, which viewers don't show, is
  left out.
- Where the PDF says what some glyphs stand for, such as a ligature or a word
  drawn as shapes, that text is used.

A PDF whose list of pages is destroyed still gives its text: the pages are
found among the objects of the file.

**Parameters**

| Name       | Type                        | Description          |
|------------|-----------------------------|----------------------|
| `path`     | `PdfSource` | The PDF: a path, bytes or a binary file |
| `password` | `str` or `None`             | The user or owner password of a protected PDF, as a keyword argument. Ignored if the PDF isn't protected. |

**Returns**

`str`: the text of the document. A page that could not be read is an empty
string, and a page whose content is partly damaged gives the text that could
be read.

All the file errors are subclasses of `OSError` and have `errno` and `filename`
attributes, like the ones Python's `open()` raises.

**Warns**

`PageWarning`, once for each page that could not be read, or whose content
could only be read in part.

**Raises**

| Exception            | When it happens                                         |
|----------------------|---------------------------------------------------------|
| `FileNotFoundError`  | The path does not exist.                                |
| `PermissionError`    | You don't have permission to read the file.             |
| `IsADirectoryError`  | The path is a folder, not a file.                       |
| `NotADirectoryError` | Part of the path is a file used as if it were a folder. |
| `OSError`            | The file could not be read for another reason.          |
| `PasswordError`      | The PDF is protected and no password was given, or the password is incorrect. |
| `ValueError`         | The file is not a valid PDF, it is too damaged to find its pages, or the path contains a null byte. |
| `TypeError`          | `path` is not a valid path type.                        |

## `extract_words`

```python
ozaru.extract_words(path: PdfSource, *, password: str | None = None) -> list[ozaru.Word]
```

Returns every word of the document, with the page and line it is on and its
box, in the order of `extract_text`: page by page, and line by line. See
[Find words on the page](../tutorial/find-words.md).

A word ends at a space, whether the PDF paints it or only leaves a gap, so
joining the words of a page with single spaces gives its text. Text outside
the visible area of a page is left out, as in `extract_text`.

**Parameters**

| Name       | Type                        | Description          |
|------------|-----------------------------|----------------------|
| `path`     | `PdfSource` | The PDF: a path, bytes or a binary file |
| `password` | `str` or `None`             | The user or owner password of a protected PDF, as a keyword argument. Ignored if the PDF isn't protected. |

**Returns**

`list[Word]`: the words of the document. A page that could not be read has no
words.

**Warns**

`PageWarning`, once for each page that could not be read, or whose content
could only be read in part, as `extract_text` does.

**Raises**

The same exceptions as `extract_text`.

## `Word`

```python
class ozaru.Word
```

A word of a PDF, returned by `extract_words`. Its attributes are read-only.

| Attribute | Type    | Description |
|-----------|---------|-------------|
| `page`    | `int`   | The number of its page, from 1 |
| `block`   | `int`   | The number of its block on the page, from 1, as `extract_blocks` numbers them |
| `line`    | `int`   | The number of its line on the page, from 1 |
| `text`    | `str`   | The word |
| `x0`      | `float` | The left side of its box |
| `y0`      | `float` | The top of its box |
| `x1`      | `float` | The right side of its box |
| `y1`      | `float` | The bottom of its box |
| `bbox`    | `tuple[float, float, float, float]` | `(x0, y0, x1, y1)` |

The box is in points, 1/72 of an inch, from the top left corner of the visible
area of the page, its crop box, before the page is rotated: `x` grows to the
right and `y` down. It is as wide as the word and as tall as its font, from the
font's descent to its ascent, as the PDF gives them or, for the standard fonts,
as Adobe's metrics do.

Two `Word` are equal when all their attributes are, and they can be used in
sets and as dictionary keys.

## `extract_blocks`

```python
ozaru.extract_blocks(path: PdfSource, *, password: str | None = None) -> list[ozaru.Block]
```

Returns every block of text of the document, with its page and its box, in the
order of `extract_text`. A block is a run of lines: a paragraph, a heading, or
a piece of the page that stands apart, like the name and the date of a header.
A block ends where `extract_text` leaves an empty line, after a heading in
another size, where the text turns, and where the next line is beside the
block instead of under it. See [Find words on the page](../tutorial/find-words.md#blocks).

**Parameters**

| Name       | Type                        | Description          |
|------------|-----------------------------|----------------------|
| `path`     | `PdfSource` | The PDF: a path, bytes or a binary file |
| `password` | `str` or `None`             | The user or owner password of a protected PDF, as a keyword argument. Ignored if the PDF isn't protected. |

**Returns**

`list[Block]`: the blocks of the document. A page that could not be read has
no blocks.

**Warns**

`PageWarning`, as `extract_text` does.

**Raises**

The same exceptions as `extract_text`.

## `Block`

```python
class ozaru.Block
```

A block of text of a PDF, returned by `extract_blocks`. Its attributes are
read-only.

| Attribute | Type    | Description |
|-----------|---------|-------------|
| `page`    | `int`   | The number of its page, from 1 |
| `number`  | `int`   | The number of the block on the page, from 1 |
| `text`    | `str`   | Its lines, separated by `\n` |
| `x0`      | `float` | The left side of its box |
| `y0`      | `float` | The top of its box |
| `x1`      | `float` | The right side of its box |
| `y1`      | `float` | The bottom of its box |
| `bbox`    | `tuple[float, float, float, float]` | `(x0, y0, x1, y1)` |

The box is measured as the box of a `Word` is, and holds every word of the
block. Two `Block` are equal when all their attributes are, and they can be
used in sets and as dictionary keys.

## `extract_dict`

```python
ozaru.extract_dict(path: PdfSource, *, chars: bool = False, pages: Sequence[int] | None = None, password: str | None = None) -> list[dict]
ozaru.extract_json(path, *, chars=False, pages=None, password=None, indent=None) -> str
ozaru.extract_html(path, *, pages=None, password=None) -> str
ozaru.extract_xml(path, *, pages=None, password=None) -> str
```

`extract_dict` returns the text of the document as a tree, one dictionary for each
page: blocks of lines of spans (and, with `chars=True`, of characters), each with
its box, its quad, its origin and its font. The keys of every level are in
[Text as a tree](../tutorial/extract-dict.md). `extract_json` is the same as JSON,
`extract_html` places each line on a `div` the size of its page, and `extract_xml`
gives every character with its quad.

`pages` are the pages to read, counted from 1 (all by default); a page that
doesn't exist is an `IndexError`.

**Warns / Raises**: as `extract_text`.

## `extract_trace`

```python
ozaru.extract_trace(path: PdfSource, *, pages: Sequence[int] | None = None, password: str | None = None) -> list[dict]
ozaru.extract_text_in(path: PdfSource, page: int, rect: tuple[float, float, float, float], *, password: str | None = None) -> str
ozaru.extract_text_between(path: PdfSource, page: int, start: tuple[float, float], end: tuple[float, float], *, password: str | None = None) -> str
```

`extract_trace` returns one dictionary for each page with its `spans`: the strings the page
shows in the order they were painted, each with its `type` (fill, stroke, invisible,
clip...), font, color, opacity, line width and glyphs. `extract_text_in` is the text whose
characters have their center in a rectangle, and `extract_text_between` the text a mouse
selection from one point to another gives. `page` counts from 1 and points are measured as the
box of a `Word` is. A page that doesn't exist is an `IndexError`. See
[Text trace and selections](../tutorial/extract-trace.md).

`Page.text_in(rect)` and `Page.text_between(start, end)` do the same on an open document.

**Warns / Raises**: as `extract_text`.

## `extract_fonts`

```python
ozaru.extract_fonts(path: PdfSource, *, password: str | None = None) -> list[ozaru.Font]
```

Returns the fonts in the resources of the pages, and of the forms and patterns they
paint. A font used on several pages is one `Font` with all its `pages`. For embedded
fonts, `data` is the font file and `extension` its kind. See
[Fonts](../tutorial/extract-fonts.md). `Document.fonts` and `Page.fonts` give the same.

## `Font`

```python
class ozaru.Font
```

| Attribute | Type | Description |
|-----------|------|-------------|
| `name` | `str` or `None` | `/BaseFont`, with the subset tag `ABCDEF+` if it has one |
| `subtype` | `str` | `"Type1"`, `"TrueType"`, `"Type0"`, `"Type3"`, `"MMType1"` |
| `descendant` | `str` or `None` | `"CIDFontType0"` or `"CIDFontType2"` for `"Type0"` |
| `encoding` | `str` or `None` | The name of its encoding |
| `embedded`, `subset` | `bool` | Whether its program is in the file, and has only some glyphs |
| `xref` | `int` or `None` | The number of its object |
| `pages` | `list[int]` | The pages that have it, from 1 |
| `extension` | `str` or `None` | `"ttf"`, `"otf"`, `"cff"` or `"pfa"` |
| `data` | `bytes` or `None` | The font file |

`save(path)` writes `data` to a file; it is a `ValueError` for a font that isn't embedded.

## `extract_images`

```python
ozaru.extract_images(path: PdfSource, *, password: str | None = None) -> list[ozaru.Image]
```

Returns every image of the document, page by page, in the order they are
painted, with its box, its size in pixels and its file. An image painted several
times comes once for each time. Images painted through a tiling pattern, as some
writers paint them, are found too. Images that only make the mask of something
else, through the soft mask of a graphics state, aren't listed. See
[Extract images](../tutorial/extract-images.md).

**Parameters**

| Name       | Type                        | Description          |
|------------|-----------------------------|----------------------|
| `path`     | `PdfSource` | The PDF: a path, bytes or a binary file |
| `password` | `str` or `None`             | The user or owner password of a protected PDF, as a keyword argument. Ignored if the PDF isn't protected. |

**Returns**

`list[Image]`: the images of the document. A page that could not be read has no
images.

**Warns**

`PageWarning`, once for each page that could not be read, or whose content
could only be read in part.

**Raises**

The same exceptions as `extract_text`.

## `Image`

```python
class ozaru.Image
```

An image of a PDF, returned by `extract_images`. Its attributes are read-only.

| Attribute | Type    | Description |
|-----------|---------|-------------|
| `page`    | `int`   | The number of its page, from 1 |
| `number`  | `int`   | The number of the image on the page, from 1, in the order they are painted |
| `x0`, `y0`, `x1`, `y1` | `float` | Its box, measured as the box of a `Word` is |
| `bbox`    | `tuple[float, float, float, float]` | `(x0, y0, x1, y1)` |
| `width`   | `int` or `None` | Its width in pixels. `None` if the image is damaged |
| `height`  | `int` or `None` | Its height in pixels. `None` if the image is damaged |
| `format`  | `str` or `None` | `"jpeg"`, `"jp2"` or `"png"`: the format of `data` |
| `data`    | `bytes` or `None` | The image as a file |
| `matrix`  | `tuple` of 6 floats | Where it is placed: the matrix `(a, b, c, d, e, f)` that takes the unit square of the image, from its top left corner with `y` down, to the page, in points from the top left corner. An image not turned or mirrored is `(width, height)` on the diagonal: `(w, 0, 0, h, x, y)` |
| `quad`    | 4 points | Its corners as placed, turned as the image is: upper left, upper right, lower left, lower right |
| `rotation` | `float` | How far it is turned, counterclockwise, from 0 up to 360 degrees |
| `flipped` | `bool` | Whether it is mirrored |
| `display_size` | `tuple[float, float]` | Its size on the page, in points |
| `dpi`     | `tuple[float, float]` or `None` | Its resolution as placed, pixels per inch across and down |
| `opacity` | `float` | The opacity it was painted with, 0 to 1 |
| `colorspace` | `str` or `None` | `"DeviceRGB"`, `"ICCBased"`, `"Indexed"`, `"Separation"`... |
| `bpc`     | `int` or `None` | Bits of each color component |
| `mask`    | `bool`  | Whether it is a stencil mask |
| `xref`    | `int` or `None` | The number of its object in the file; `None` for an inline image |
| `inline`  | `bool`  | Whether it is an inline image |

JPEG and JPEG 2000 images are given as the PDF has them, byte for byte, except
JPEG images with a mask or in CMYK, which are decoded and written as PNG like
the images of pixels. Images
of pixels are written as PNG files in gray or RGB, from every common color space:
gray, RGB, CMYK, palettes, ICC profiles, Lab and calibrated gray and RGB, with
1 to 16 bits for each component. CMYK and ICC colors are turned into RGB without
a color profile. A stencil mask is black where it paints and white elsewhere.
Black and white scans in CCITT fax encoding and in JBIG2 are written as PNG
files too, and so are images in spot inks, `/Separation` and `/DeviceN`, in the
colors their functions give. Images with a mask, `/SMask` or `/Mask`, get it as
the alpha channel of their PNG file; JPEG 2000 images come without their mask.
Damaged images, and the rare JBIG2 features ozaru doesn't read yet, have
`format` and `data` set to `None`.

### `save`

```python
Image.save(path: PdfSource) -> None
```

Writes `data` to the file `path`, replacing it if it exists. Raises
`ValueError` if `data` is `None`, and the same `OSError` subclasses as Python's
`open()` if the file can't be written.

Two `Image` are equal when all their attributes are, and they can be used in
sets and as dictionary keys.

## `extract_drawings`

```python
ozaru.extract_drawings(path: PdfSource, *, password: str | None = None) -> list[ozaru.Drawing]
```

Returns the vector graphics of the document, page by page, in the order they are
painted: every path the page fills or strokes, with its lines, curves and
rectangles, its colors and its line. A fill and then a stroke of the same path,
with nothing between, are one drawing. Paths that only clip, the glyphs of Type 3
fonts and the paths of hidden layers aren't listed. See
[Extract drawings](../tutorial/extract-drawings.md).

**Parameters**: the same as `extract_images`.

**Returns**

`list[Drawing]`: the drawings of the document. A page that could not be read has
none.

**Warns**

`PageWarning`, once for each page that could not be read, or whose content
could only be read in part.

**Raises**

The same exceptions as `extract_text`.

## `Drawing`

```python
class ozaru.Drawing
```

A path of a page, returned by `extract_drawings`. Its attributes are read-only.
Two `Drawing` are equal when all their attributes are, and they can be used in
sets and as dictionary keys.

| Attribute | Type    | Description |
|-----------|---------|-------------|
| `page`    | `int`   | The number of its page, from 1 |
| `number`  | `int`   | The number of the drawing on the page, from 1 |
| `items`   | `list[tuple]` | Its pieces: `("l", from, to)`, `("c", from, control1, control2, to)` or `("re", (x0, y0, x1, y1))`. Points are `(x, y)` |
| `kind`    | `str`   | `"f"` filled, `"s"` stroked, `"fs"` both |
| `bbox`    | `tuple[float, float, float, float]` | The box around it, `(x0, y0, x1, y1)`, measured as the box of a `Word` is |
| `fill`    | `tuple[float, float, float]` or `None` | The fill color, each from 0 to 1. `None` if it was not filled with a color |
| `stroke`  | `tuple[float, float, float]` or `None` | The stroke color. `None` if it was not stroked with a color |
| `fill_pattern`, `stroke_pattern` | `bool` | Whether a pattern painted the fill, or the stroke |
| `fill_opacity`, `stroke_opacity` | `float` | From 0 to 1 |
| `even_odd` | `bool` | Whether the fill used the even-odd rule |
| `width`   | `float` | The line width in points. 0 if it was not stroked |
| `line_cap` | `str`  | `"butt"`, `"round"` or `"square"` |
| `line_join` | `str` | `"miter"`, `"round"` or `"bevel"` |
| `miter_limit` | `float` | |
| `dashes`  | `list[float]` | The lengths of dashes and gaps in points. Empty for a solid line |
| `dash_phase` | `float` | |
| `closed`  | `bool`  | Whether its last subpath was closed |
| `sequence` | `int`  | Its place among everything the page painted (paths, text and images), from 0 |

`Document` and `Page` have a `drawings` attribute.

## `page_count`

```python
ozaru.page_count(path: PdfSource, *, password: str | None = None) -> int
```

Returns the number of pages in the document. It also works on PDFs protected with
a password, except the rare ones whose list of pages is encrypted too.

The pages are counted by walking the document's page tree, so a damaged file
whose declared page count is wrong still gives the pages it really has.

**Parameters**

| Name       | Type                        | Description          |
|------------|-----------------------------|----------------------|
| `path`     | `PdfSource` | The PDF: a path, bytes or a binary file |
| `password` | `str` or `None`             | The user or owner password of a protected PDF, as a keyword argument. Ignored if the PDF isn't protected. |

**Returns**

`int`: the number of pages.

**Raises**

| Exception            | When it happens                                         |
|----------------------|---------------------------------------------------------|
| `FileNotFoundError`  | The path does not exist.                                |
| `PermissionError`    | You don't have permission to read the file.             |
| `IsADirectoryError`  | The path is a folder, not a file.                       |
| `NotADirectoryError` | Part of the path is a file used as if it were a folder. |
| `OSError`            | The file could not be read for another reason.          |
| `PasswordError`      | The list of pages is encrypted and no password was given, or the password is incorrect. |
| `ValueError`         | The file is not a valid PDF, it is too damaged to find its pages, or the path contains a null byte. |
| `TypeError`          | `path` is not a valid path type.                        |

## `metadata`

```python
ozaru.metadata(path: PdfSource, *, password: str | None = None) -> ozaru.Metadata
```

Returns the document information of the PDF: its title, author and dates. See
[Read the metadata](../tutorial/read-metadata.md).

**Parameters**

| Name       | Type                        | Description          |
|------------|-----------------------------|----------------------|
| `path`     | `PdfSource` | The PDF: a path, bytes or a binary file |
| `password` | `str` or `None`             | The user or owner password of a protected PDF, as a keyword argument. Ignored if the PDF isn't protected. |

**Returns**

`Metadata`: the document information. A PDF without any has every attribute set
to `None`. It is read even when the pages of the PDF are too damaged to count.

**Raises**

| Exception            | When it happens                                         |
|----------------------|---------------------------------------------------------|
| `FileNotFoundError`  | The path does not exist.                                |
| `PermissionError`    | You don't have permission to read the file.             |
| `IsADirectoryError`  | The path is a folder, not a file.                       |
| `NotADirectoryError` | Part of the path is a file used as if it were a folder. |
| `OSError`            | The file could not be read for another reason.          |
| `PasswordError`      | The PDF is protected and no password was given, or the password is incorrect. |
| `ValueError`         | The file is not a valid PDF, or the path contains a null byte. |
| `TypeError`          | `path` is not a valid path type.                        |

## `Metadata`

```python
class ozaru.Metadata
```

The document information of a PDF, returned by `metadata`. Its attributes are
read-only, and each one is `None` when the PDF doesn't have it.

| Attribute           | Type               | Description |
|---------------------|--------------------|-------------|
| `title`             | `str` or `None`    | The title of the document |
| `author`            | `str` or `None`    | Who wrote it |
| `subject`           | `str` or `None`    | What it is about |
| `keywords`          | `str` or `None`    | Keywords, as one string |
| `creator`           | `str` or `None`    | The application that created the original document |
| `producer`          | `str` or `None`    | The application that converted it to PDF |
| `creation_date`     | `datetime` or `None` | When it was created |
| `modification_date` | `datetime` or `None` | When it was last changed |
| `xmp`               | `str` or `None`    | The XMP metadata, as the XML the PDF has |

Each attribute comes from the document information dictionary, `/Info`, or,
when it doesn't have it, from the XMP metadata: `dc:title`, `dc:creator`,
`dc:description`, `pdf:Keywords` or `dc:subject`, `xmp:CreatorTool`,
`pdf:Producer`, `xmp:CreateDate` and `xmp:ModifyDate`. Several authors are
separated by `; `.

The dates are aware `datetime` objects when the PDF gives its time zone, and
naive ones when it doesn't. A date the PDF writes in a form that can't be read
is `None`.

Two `Metadata` are equal when all their attributes are, and they can be used in
sets and as dictionary keys.

## `page_info`

```python
ozaru.page_info(path: PdfSource, *, password: str | None = None) -> list[ozaru.PageInfo]
```

Returns the size and rotation of every page, in order. See
[Page sizes](../tutorial/page-sizes.md). Like `page_count`, it works on PDFs
protected with a password, except the rare ones whose list of pages is encrypted
too.

**Parameters**

| Name       | Type                        | Description          |
|------------|-----------------------------|----------------------|
| `path`     | `PdfSource` | The PDF: a path, bytes or a binary file |
| `password` | `str` or `None`             | The user or owner password of a protected PDF, as a keyword argument. Ignored if the PDF isn't protected. |

**Returns**

`list[PageInfo]`: one for each page, in order.

**Warns**

`PageWarning`, once for each page that is too damaged to read. It still gets a
`PageInfo`, with the size and rotation it inherits, or US Letter.

**Raises**

| Exception            | When it happens                                         |
|----------------------|---------------------------------------------------------|
| `FileNotFoundError`  | The path does not exist.                                |
| `PermissionError`    | You don't have permission to read the file.             |
| `IsADirectoryError`  | The path is a folder, not a file.                       |
| `NotADirectoryError` | Part of the path is a file used as if it were a folder. |
| `OSError`            | The file could not be read for another reason.          |
| `PasswordError`      | The list of pages is encrypted and no password was given, or the password is incorrect. |
| `ValueError`         | The file is not a valid PDF, it is too damaged to find its pages, or the path contains a null byte. |
| `TypeError`          | `path` is not a valid path type.                        |

## `PageInfo`

```python
class ozaru.PageInfo
```

The size and rotation of one page, returned by `page_info`. Its attributes are
read-only. Sizes are in points, 1/72 of an inch.

| Attribute   | Type    | Description |
|-------------|---------|-------------|
| `number`    | `int`   | The page number, starting at 1 |
| `width`     | `float` | The width of the visible area, as a viewer shows it, rotated |
| `height`    | `float` | The height of the visible area, as a viewer shows it, rotated |
| `rotation`  | `int`   | How many degrees the page is turned clockwise: 0, 90, 180 or 270 |
| `media_box` | `tuple[float, float, float, float]` | The page's media box as `(left, bottom, right, top)`, not rotated |
| `crop_box`  | `tuple[float, float, float, float]` | The visible area as `(left, bottom, right, top)`, not rotated |

Two `PageInfo` are equal when all their attributes are, page number included,
and they can be used in sets and as dictionary keys.

## `render_page`

```python
ozaru.render_page(path: PdfSource, page: int, *, scale=1.0, dpi=None, format="png", quality=85, gray=False, alpha=False, clip=None, annotations=True, password=None) -> bytes
```

Draws a page of the PDF as a picture. See
[Draw a page as an image](../tutorial/render-pages.md).

**Parameters**

| Name       | Type                        | Description          |
|------------|-----------------------------|----------------------|
| `path`     | `PdfSource` | The PDF: a path, bytes or a binary file |
| `page`     | `int`                       | The number of the page, starting at 1 |
| `scale`    | `float`                     | Pixels for each point of the page, as a keyword argument: 1, the default, is 72 dots per inch. It must be a positive number. |
| `dpi`      | `float` or `None`           | Dots per inch instead of `scale` (`dpi / 72`). Written into the file. |
| `format`   | `str`                       | `"png"` (default), `"jpeg"` or `"jpg"`, `"bmp"`, `"pnm"` (PPM, or PGM in gray) or `"tiff"`. |
| `quality`  | `int`                       | Of a JPEG, from 1 to 100; 85 by default. |
| `gray`     | `bool`                      | Shades of gray instead of colors. |
| `alpha`    | `bool`                      | Transparent paper, in PNG and TIFF. |
| `clip`     | `(x0, y0, x1, y1)` or `None` | Only this box, in points from the top left of the page; the picture is its size. |
| `annotations` | `bool`                   | Whether annotations and the widgets of form fields are drawn, as a keyword argument. `True` by default. |
| `password` | `str` or `None`             | The user or owner password of a protected PDF, as a keyword argument. Ignored if the PDF isn't protected. |

**Returns**

`bytes`: the picture file. The page as a viewer shows it, its crop box turned by
its rotation, on white (or transparent with `alpha`).

`Document.render(page, ...)` and `Page.render(...)` take the same arguments.

**Warns**

`PageWarning` if the page is too damaged to read. It is drawn empty.

**Raises**

- `IndexError` if the PDF doesn't have the page.
- `ValueError` if the scale isn't a positive number, if the image would be
  larger than 256 MB, or if the file is damaged or not a PDF.
- `ozaru.PasswordError` (a `ValueError`) if the PDF is protected and the password
  is missing or wrong.
- `OSError` subclasses if the file can't be read.

## `render_pages`

```python
ozaru.render_pages(path: PdfSource, folder, *, pages=None, scale=1.0, dpi=None, format="png", quality=85, gray=False, alpha=False, annotations=True, prefix="page", password=None) -> list[Path]
```

Draws pages of the PDF (all, or `pages`, counted from 1) as files `page-1.png`, `page-2.png`... in `folder` (made if
it isn't there), several at once, one for each core, and returns their paths in the order of the pages. The names
start with `prefix`, and their extension is that of the format (`.jpg`, `.tif`, `.pgm`...). The other arguments are
those of `render_page`. `Document.render_pages(folder, ...)` does the same.

## `annotations`

```python
ozaru.annotations(path: PdfSource, *, password: str | None = None) -> list[Annotation]
```

Returns the annotations of every page of the PDF, page by page, in the order
the PDF lists them. See [Read the annotations](../tutorial/read-annotations.md).

**Parameters**

| Name       | Type                        | Description          |
|------------|-----------------------------|----------------------|
| `path`     | `PdfSource` | The PDF: a path, bytes or a binary file |
| `password` | `str` or `None`             | The user or owner password of a protected PDF, as a keyword argument. Ignored if the PDF isn't protected. |

**Returns**

`list[Annotation]`: empty if no page has annotations.

**Warns**

`PageWarning` for each page that is too damaged to read: it has no annotations.

**Raises**

- `ValueError` if the file is damaged or not a PDF.
- `ozaru.PasswordError` (a `ValueError`) if the PDF is protected and the password
  is missing or wrong.
- `OSError` subclasses if the file can't be read.

## `Annotation`

```python
class ozaru.Annotation
```

An annotation of a page, returned by `annotations`. Its attributes are read-only.

| Attribute | Type | Description |
|-----------|------|-------------|
| `page` | `int` | The number of its page, from 1 |
| `subtype` | `str` | `Link`, `Text`, `Highlight`, `FreeText`, `Widget`... as the PDF names it |
| `rect` | `tuple[float, float, float, float]` | `(x0, y0, x1, y1)`, in points from the top left corner of the visible area, before rotation, as for `Word` |
| `contents` | `str` or `None` | The text of a note, or its description |
| `name` | `str` or `None` | The name that identifies it in its page |
| `author` | `str` or `None` | Who wrote it |
| `subject` | `str` or `None` | A short summary |
| `modified` | `datetime` or `None` | When it was last changed, aware when the PDF gives its time zone |
| `flags` | `int` | The flags of the PDF standard: 2 is hidden, 4 is print |
| `color` | `list[float]` or `None` | 1, 3 or 4 numbers from 0 to 1 |
| `quad_points` | `list[tuple]` | The four corners, as 8 numbers, of each line a highlight, underline or strike-out covers, in the same coordinates as `rect` |
| `uri` | `str` or `None` | Where a link to the web goes |
| `target_page` | `int` or `None` | The page of this PDF a link goes to, from 1 |
| `has_appearance` | `bool` | Whether it has a drawing that `render_page` shows |

Two `Annotation` are equal when all their attributes are, and they can be used
in sets and as dictionary keys.

## `form_fields`

```python
ozaru.form_fields(path: PdfSource, *, password: str | None = None) -> list[FormField]
```

Returns the fields of the form of the PDF, in the order of its field tree, with
their values. See [Read and fill forms](../tutorial/fill-forms.md).

**Returns**

`list[FormField]`: empty if the PDF has no form.

**Warns**

`PageWarning` for each page that is too damaged to read: its widgets may be missing.

**Raises**

- `ValueError` if the file is damaged or not a PDF.
- `ozaru.PasswordError` (a `ValueError`) if the PDF is protected and the password
  is missing or wrong.
- `OSError` subclasses if the file can't be read.

## `FormField`

```python
class ozaru.FormField
```

A field of a form, returned by `form_fields`. Its attributes are read-only.

| Attribute | Type | Description |
|-----------|------|-------------|
| `name` | `str` | The full name, with the names of its groups joined by dots |
| `kind` | `str` | `text`, `checkbox`, `radio`, `button`, `combo`, `list`, `signature` or `unknown` |
| `value` | `str`, `bool`, `list[str]` or `None` | A `str` for text, combos and lists, a `bool` for check boxes, the chosen button for radio groups, a list for lists that allow several |
| `default_value` | same, or `None` | The value the field goes back to when reset |
| `read_only` | `bool` | Whether the PDF marks it read-only |
| `required` | `bool` | Whether the PDF marks it required |
| `multiline` | `bool` | Whether a text field has several lines |
| `max_length` | `int` or `None` | The most characters a text field takes |
| `options` | `list[tuple[str, str]]` | The choices of a combo or list, as `(value, label)` |
| `page` | `int` or `None` | The page of its first widget, from 1 |
| `rect` | `tuple` or `None` | The rectangle of its first widget, as for `Annotation.rect` |

## `fill_form`

```python
ozaru.fill_form(path: PdfSource, output: str | os.PathLike[str], values: dict[str, str | bool | list[str] | None], *, password: str | None = None, incremental: bool = False) -> None
```

Fills fields of the form and saves the result to another file, drawing their
appearance again. See [Read and fill forms](../tutorial/fill-forms.md).

**Parameters**

| Name | Type | Description |
|------|------|-------------|
| `path` | `str` or `os.PathLike[str]` | Path to the PDF file |
| `output` | `str` or `os.PathLike[str]` | Where the filled PDF is saved |
| `values` | `dict` | Field names and the values to give them: `str`, `bool`, `list[str]` or `None` to clear |
| `password` | `str` or `None` | The user or owner password of a protected PDF. The result has no password. |
| `incremental` | `bool` | Add the changes to the end of the original file instead of writing it again |

**Warns**

`PageWarning` for each page that is too damaged to read: it is saved empty.

**Raises**

- `ValueError` if a field isn't in the PDF or can't hold its value, or the file
  is damaged or not a PDF.
- `ozaru.PasswordError` (a `ValueError`) if the PDF is protected and the password
  is missing or wrong.
- `OSError` subclasses if a file can't be read or written.

## `encrypt`

```python
ozaru.encrypt(path: PdfSource, output: str | os.PathLike[str], *, user_password: str = "", owner_password: str | None = None, permissions: Collection[str] | None = None, encrypt_metadata: bool = True, password: str | None = None, algorithm: str = "aes-256") -> None
```

Protects the PDF with passwords and saves the result to another
file. See [Protected PDFs](../tutorial/protected-pdfs.md#protect-a-pdf).

**Parameters**

| Name | Type | Description |
|------|------|-------------|
| `path` | `str` or `os.PathLike[str]` | Path to the PDF file |
| `output` | `str` or `os.PathLike[str]` | Where the protected PDF is saved |
| `user_password` | `str` | What opens the file, as a keyword argument. Empty by default: anyone can open it |
| `owner_password` | `str` or `None` | What opens it with every permission. The user password if left out |
| `permissions` | collection of `str` or `None` | What to allow: `print`, `modify`, `copy`, `annotate`, `fill_forms`, `accessibility`, `assemble`, `print_high_quality`. `None` allows all |
| `encrypt_metadata` | `bool` | Whether the XMP metadata is encrypted too. `True` by default |
| `password` | `str` or `None` | The password of the PDF, if it is protected already |
| `algorithm` | `str` | `aes-256`, the default, or `aes-128` or `rc4-128` for [old readers](../tutorial/protected-pdfs.md#for-old-readers) |

**Warns**

`PageWarning` for each page that is too damaged to read: it is saved empty.

**Raises**

- `ValueError` if a permission or the algorithm isn't one of the names, a password has characters
  the algorithm doesn't allow, or the file is damaged or not a PDF.
- `ozaru.PasswordError` (a `ValueError`) if the PDF is protected and the password
  is missing or wrong.
- `OSError` subclasses if a file can't be read or written.

## `signatures`

```python
ozaru.signatures(path: PdfSource, *, password: str | None = None) -> list[ozaru.Signature]
```

Returns the digital signatures of the PDF, in the order they were made, or an empty
list. **Nothing is verified**: this is what the file says. See
[Read and verify signatures](../tutorial/read-signatures.md). Also `Document.signatures`.

A `Signature` has `field`, `page`, `signer`, `reason`, `location`, `contact`, `date`,
`timestamped`, `timestamp`, `is_document_timestamp`, `certification`,
`covers_whole_file`, `only_validation_after`, `signed_length`, `format`, `digest`, `certificate` and
`certificates`.

A `Certificate` has `name`, `subject`, `issuer_name`, `issuer`, `serial_number`,
`not_before`, `not_after`, `key` and `der`.

**Raises**

- `ValueError` if the file is damaged or not a PDF.
- `ozaru.PasswordError` (a `ValueError`) if the PDF is protected and the password
  is missing or wrong.
- `OSError` subclasses if the file can't be read.

## `verify_signatures`

```python
ozaru.verify_signatures(path: PdfSource, *, trusted=None, password: str | None = None,
                        revocation=False, online=False) -> list[ozaru.SignatureCheck]
```

Checks each signature against the certificates you trust. `trusted` is one
certificate or a collection of them, each as `bytes` or a path, in PEM or DER; a PEM
file may hold several. With `revocation`, also checks that no certificate was
revoked, with the validation data in the file and the signatures; with `online`
too, it asks the servers the certificates name for what is missing. Also
`Document.verify_signatures(trusted=..., revocation=..., online=...)`. See
[Verify them](../tutorial/read-signatures.md#verify-them).

A `SignatureCheck` has `signature`, `ok`, `intact`, `trusted`, `covers_whole_file`,
`changed_after`, `timestamp_trusted`, `revocation_checked`, `revoked` and
`problems`.

**Raises**

- `ValueError` if a trusted certificate can't be read, the file is damaged or not
  a PDF, or `online` is given without `revocation`.
- `ozaru.PasswordError` (a `ValueError`) if the PDF is protected and the password
  is missing or wrong.
- `OSError` subclasses if a file can't be read.

## `sign`

```python
ozaru.sign(path: PdfSource, output, *, key=None, key_password=None, certificate=None, chain=None,
           signer=None, field=None, page=1, rect=None, reason=None, location=None, contact=None,
           name=None, text=None, certify=None, pades=False, hash="sha256", timestamp=None,
           ltv=False) -> None
```

Signs the PDF and saves the result to `output`, adding the signature at the end of
the file. Also `Document.sign(output, ...)`. See [Sign a PDF](../tutorial/sign.md).

| Parameter | Type | Description |
|---|---|---|
| `key` | path or `bytes` | A `.p12` or `.pfx` file, or a PEM or DER private key (PKCS #8, PKCS #1, SEC 1). RSA, or ECDSA on P-256, P-384 or P-521. |
| `key_password` | `str` | The password of `key`, if it has one. |
| `certificate` | path or `bytes` | The signer's certificate, in PEM or DER, if `key` doesn't have it. |
| `chain` | path, `bytes` or a collection of them | Certificates between the signer's and the authority, sent with the signature. |
| `signer` | `Callable[[bytes], bytes]` | Instead of `key`: signs the bytes it is given with `hash` (RSA PKCS #1 v1.5, or ECDSA in DER). Needs `certificate`. |
| `field` | `str` | An empty signature field to sign, or the name of a new one. By default a new `Signature1`, `Signature2`... |
| `page`, `rect` | `int`, `(x0, y0, x1, y1)` | Where a new field shows: page from 1, box in points from the top left corner. Invisible without `rect`. |
| `reason`, `location`, `contact`, `name` | `str` | What the signature says. |
| `text` | `str` | The lines the box shows, instead of who signed, when, why and where. |
| `certify` | `"no_changes"`, `"forms"`, `"annotations"` | Certifies the document, saying what may change afterwards. Only the first signature can. |
| `pades` | `bool` | A PAdES signature (`ETSI.CAdES.detached`) instead of `adbe.pkcs7.detached`. |
| `hash` | `"sha256"`, `"sha384"`, `"sha512"` | The hash of the signature. |
| `timestamp` | `str` or `Callable[[bytes], bytes]` | A time stamp authority to stamp the signature: its `http` or `https` URL, or a function that takes the request and returns the answer. |
| `ltv` | `bool` | Keep the certificates and the answers of the servers they name about revocation in the file. |

**Raises**

- `ozaru.PasswordError` (a `ValueError`) if `key` needs a password and none was
  given, or it is wrong.
- `ValueError` if the key or a certificate can't be read, the key isn't the
  certificate's, the field is already signed or isn't a signature field, the
  document is certified against more signatures or a new box, the PDF is
  protected or damaged, or an argument is wrong.
- `ValueError` if the time stamp authority's answer isn't one to the request, or,
  with `ltv`, if no server of a certificate answers.
- `IndexError` if `page` doesn't exist.
- Whatever `signer` or a `timestamp` function raises.
- `OSError` subclasses if a file can't be read or written, or a server can't be
  reached.

## `timestamp`

```python
ozaru.timestamp(path: PdfSource, output, authority, *, field=None, hash="sha256") -> None
```

Adds a document time stamp: a time stamp authority's stamp of the whole file, in
a new invisible field (`Timestamp1` by default). `authority` is the authority's
`http` or `https` URL, or a function that takes the request and returns the
answer. Also `Document.timestamp(output, authority, ...)`. See
[Valid for years](../tutorial/sign.md#valid-for-years-ltv).

**Raises** `ValueError` if the answer isn't one to the request or the field
exists, whatever an `authority` function raises, and `OSError` subclasses if a
file can't be read or written or the server can't be reached.

## `add_validation_data`

```python
ozaru.add_validation_data(path: PdfSource, output, *, certificates=None, ocsps=None, crls=None,
                          online=True) -> None
```

Keeps in the PDF's document security store (`/DSS`) what shows that the
certificates of its signatures weren't revoked: the given `certificates` (PEM or
DER), `ocsps` (OCSP responses) and `crls` (revocation lists), each one or several
as `bytes` or paths, and, if `online`, the answers of the servers the certificates
name. What the file has isn't added twice. Also
`Document.add_validation_data(output, ...)`.

**Raises** `ValueError` if, `online`, no server of a certificate that names some
answers, or a certificate can't be read; `OSError` subclasses if a file can't be
read or written.

## `permissions`

```python
ozaru.permissions(path: PdfSource, *, password: str | None = None) -> list[str] | None
```

Returns what the PDF allows, as a list of the names `encrypt` takes, or `None` if
the PDF isn't protected.

## `rotate`

```python
ozaru.rotate(path: PdfSource, output: str | os.PathLike[str], degrees: int, *, pages: Sequence[int] | None = None, password: str | None = None, incremental: bool = False) -> None
```

Turns pages of the PDF clockwise and saves the result to `output`. See
[Rotate pages](../tutorial/rotate-pages.md). Each page's rotation becomes the
one it had plus `degrees`. The new file has the whole document, without the
objects it doesn't use, and without a password. `output` can be `path` itself.

**Parameters**

| Name       | Type                        | Description          |
|------------|-----------------------------|----------------------|
| `path`     | `PdfSource` | The PDF: a path, bytes or a binary file |
| `output`   | `str` or `os.PathLike[str]` | Path of the file to write. It is replaced if it exists. |
| `degrees`  | `int`                       | How much to turn the pages clockwise: a multiple of 90, negative to turn them counterclockwise |
| `pages`    | sequence of `int` or `None` | The numbers of the pages to turn, starting at 1, as a keyword argument. `None`, the default, turns every page. |
| `password` | `str` or `None`             | The user or owner password of a protected PDF, as a keyword argument. Ignored if the PDF isn't protected. |
| `incremental` | `bool`                   | As a keyword argument: `True` keeps every byte of the original and adds the changed pages at its end, which keeps digital signatures valid. `False`, the default, writes the whole file again. |

**Warns**

`PageWarning`, once for each page that is too damaged to read. It is saved as
an empty page of its size.

**Raises**

| Exception            | When it happens                                         |
|----------------------|---------------------------------------------------------|
| `FileNotFoundError`  | `path` does not exist, or the folder of `output` doesn't. |
| `PermissionError`    | You don't have permission to read `path` or write `output`. |
| `IsADirectoryError`  | `path` or `output` is a folder, not a file.             |
| `NotADirectoryError` | Part of a path is a file used as if it were a folder.   |
| `OSError`            | A file could not be read or written for another reason. |
| `PasswordError`      | The PDF is protected and no password was given, or the password is incorrect. |
| `IndexError`         | A number in `pages` is not a page of the PDF.           |
| `ValueError`         | `degrees` is not a multiple of 90, the file is not a valid PDF, or it is too damaged to find its pages. With `incremental=True`, also when the PDF is protected or damaged. |
| `TypeError`          | A path is not a valid path type.                        |

## `extract_pages`

```python
ozaru.extract_pages(path: PdfSource, output: str | os.PathLike[str], pages: Sequence[int], *, password: str | None = None) -> None
```

Saves the pages numbered in `pages`, in that order, to `output`. See
[Extract and split pages](../tutorial/split-pages.md). Pages can be repeated.
Only what those pages use is saved, with the document information. The
bookmarks, forms, named destinations and page labels of the document are left
out; its tags are kept, with the elements of those pages. The new file has no
password. `output` can be `path` itself.

**Parameters**

| Name       | Type                        | Description          |
|------------|-----------------------------|----------------------|
| `path`     | `PdfSource` | The PDF: a path, bytes or a binary file |
| `output`   | `str` or `os.PathLike[str]` | Path of the file to write. It is replaced if it exists. |
| `pages`    | sequence of `int`           | The numbers of the pages to save, starting at 1, in the order to save them |
| `password` | `str` or `None`             | The user or owner password of a protected PDF, as a keyword argument. Ignored if the PDF isn't protected. |

**Warns**

`PageWarning`, once for each page that is too damaged to read. It is saved as
an empty page of its size.

**Raises**

| Exception            | When it happens                                         |
|----------------------|---------------------------------------------------------|
| `FileNotFoundError`  | `path` does not exist, or the folder of `output` doesn't. |
| `PermissionError`    | You don't have permission to read `path` or write `output`. |
| `IsADirectoryError`  | `path` or `output` is a folder, not a file.             |
| `NotADirectoryError` | Part of a path is a file used as if it were a folder.   |
| `OSError`            | A file could not be read or written for another reason. |
| `PasswordError`      | The PDF is protected and no password was given, or the password is incorrect. |
| `IndexError`         | A number in `pages` is not a page of the PDF.           |
| `ValueError`         | `pages` is empty, the file is not a valid PDF, or it is too damaged to find its pages. |
| `TypeError`          | A path is not a valid path type, or `pages` is not a sequence of integers. |

## `split`

```python
ozaru.split(path: PdfSource, folder: str | os.PathLike[str], *, pages_per_file: int = 1, password: str | None = None) -> list[pathlib.Path]
```

Saves the PDF as several files in `folder`, one for each page, or for each
group of `pages_per_file` pages. See
[Extract and split pages](../tutorial/split-pages.md). The folder is created
if it doesn't exist. Each file is named after the PDF and the number of its
part, padded with zeros so the files sort in order: `report-1.pdf`, or
`report-01.pdf` when there are ten parts or more. Files with those names are
replaced. Each file keeps what `extract_pages` keeps.

**Parameters**

| Name             | Type                        | Description          |
|------------------|-----------------------------|----------------------|
| `path`           | `str` or `os.PathLike[str]` | Path to the PDF file |
| `folder`         | `str` or `os.PathLike[str]` | The folder to write the files in |
| `pages_per_file` | `int`                       | How many pages each file has, as a keyword argument. The last file has the pages left over. |
| `password`       | `str` or `None`             | The user or owner password of a protected PDF, as a keyword argument. Ignored if the PDF isn't protected. |

**Returns**

`list[pathlib.Path]`: the files written, in order.

**Warns**

`PageWarning`, once for each page that is too damaged to read. It is saved as
an empty page of its size.

**Raises**

| Exception            | When it happens                                         |
|----------------------|---------------------------------------------------------|
| `FileNotFoundError`  | `path` does not exist.                                  |
| `PermissionError`    | You don't have permission to read `path`, or to write in `folder`. |
| `IsADirectoryError`  | `path` is a folder, or a folder has the name of a file to write. |
| `NotADirectoryError` | `folder`, or part of a path, is a file.                 |
| `OSError`            | A file could not be read or written for another reason. |
| `PasswordError`      | The PDF is protected and no password was given, or the password is incorrect. |
| `ValueError`         | `pages_per_file` is less than 1, the file is not a valid PDF, or it is too damaged to find its pages. |
| `TypeError`          | A path is not a valid path type.                        |

## `merge`

```python
ozaru.merge(paths: Sequence[PdfSource], output: str | os.PathLike[str], *, password: str | None = None) -> None
```

Joins the PDFs of `paths`, in that order, into `output`. See
[Merge PDFs](../tutorial/merge-pdfs.md). What the pages of a PDF share is
saved once, and the document information comes from the first PDF. The
bookmarks, forms, named destinations and page labels of the documents are left
out; their tags are joined, in order, in the first one's. The new file has no
password. `output` can be one of `paths`.

**Parameters**

| Name       | Type                        | Description          |
|------------|-----------------------------|----------------------|
| `paths`    | sequence of `PdfSource` | The PDFs, in the order to join them |
| `output`   | `str` or `os.PathLike[str]` | Path of the file to write. It is replaced if it exists. |
| `password` | `str` or `None`             | The user or owner password of the protected PDFs, as a keyword argument. Used only for the PDFs that need one. |

**Warns**

`PageWarning`, once for each page that is too damaged to read, with its number
in the joined file. It is saved as an empty page of its size.

**Raises**

| Exception            | When it happens                                         |
|----------------------|---------------------------------------------------------|
| `FileNotFoundError`  | A path does not exist, or the folder of `output` doesn't. |
| `PermissionError`    | You don't have permission to read a PDF or write `output`. |
| `IsADirectoryError`  | A path or `output` is a folder, not a file.             |
| `NotADirectoryError` | Part of a path is a file used as if it were a folder.   |
| `OSError`            | A file could not be read or written for another reason. |
| `PasswordError`      | A PDF is protected and no password was given, or the password is incorrect. The message starts with its path. |
| `ValueError`         | `paths` is empty, or a file is not a valid PDF or is too damaged to find its pages. The message starts with its path. |
| `TypeError`          | A path is not a valid path type, or `paths` is a single path instead of a sequence. |

## Inserting, replacing and moving pages

```python
ozaru.insert_pages(path: PdfSource, output, source: PdfSource, *, at=None, pages=None, password=None, source_password=None)
ozaru.replace_pages(path: PdfSource, output, source: PdfSource, *, at, count=None, pages=None, password=None, source_password=None)
ozaru.move_pages(path: PdfSource, output, pages, *, to=None, password=None)
```

All the numbers of pages count from 1. `insert_pages` puts `pages` of `source` (all by default) before page
`at` of the PDF (from 1 to one past the last page, which is the default: the end). `replace_pages`
replaces the `count` pages from page `at` with `pages` of `source` (`count` is as many as are put in by
default; 0 only inserts); the pages that go aren't in the saved file. `move_pages` puts `pages` before
page `to` (the end by default), in the order given, keeping the order of the others.

Bookmarks, forms and destinations stay right when pages are inserted or moved, and are removed when
pages are replaced (they could point at the pages that go); page labels are removed when pages come
before others. Tags follow the pages: those of pages put in come with them, in their place, and those
of pages that go are removed. An `IndexError` names a page or place that doesn't exist, a `PasswordError` a locked
file whose password wasn't given. `Document` has the same three methods, without `path`.

## `open`, `Document` and `Page`

```python
ozaru.open(path: PdfSource, *, password: str | None = None) -> ozaru.Document
```

Reads the PDF once and gives a `Document` (`ozaru.Document(path)` is the same). It raises
what `page_count` raises, and `PasswordError` if the password is wrong.

A `Document` has the length of its pages, `pdf[i]` (from 0, negative from the end, `IndexError`
past the end), slices, iteration and `with`. Its properties, `text`, `words`, `blocks`, `images`,
`annotations`, `form_fields`, `page_info`, `bookmarks`, `page_labels`, `named_destinations`, `attachments`, `metadata`, `permissions` and `page_count`, give what
the function of the same name gives. `render(page, *, scale, annotations)`, `rotate`,
`extract_pages`, `split`, `fill_form`, `encrypt` and `save(output)` (a copy of the PDF as it was
read) take the arguments of their functions, except the PDF and its password.

A `Page` has `number` (from 1), `text`, `words`, `blocks`, `images`, `annotations`,
`form_fields` (those whose first widget is on it), `label`, `info`, `width`, `height`, `rotation` and
`render(*, scale, annotations)`.

What is read is kept by the document, once: the text, words, blocks, images and annotations of
every page are read the first time any of them is asked for, and a `PageWarning` for a page that
can't be read is raised then, once.

## `bookmarks`

```python
ozaru.bookmarks(path: PdfSource, *, password: str | None = None) -> list[ozaru.Bookmark]
```

Returns the bookmarks, the outline a viewer shows beside the pages, in the order it shows
them: each one followed by its children. Empty if the PDF has none.

A `Bookmark` has `title`, `level` (1 for the top ones, 2 for their children...), `page` (from 1,
`None` if it doesn't go to a page of the PDF), `uri` (for a bookmark that opens an address) and
`open` (whether a viewer shows its children).

## `page_labels`

```python
ozaru.page_labels(path: PdfSource, *, password: str | None = None) -> list[str]
```

Returns the label of every page as a viewer shows it: `i`, `ii`, `1`, `2`, `A-1`... A PDF
without page labels gives its page numbers as text, `["1", "2", "3"]`.

## `named_destinations`

```python
ozaru.named_destinations(path: PdfSource, *, password: str | None = None) -> list[ozaru.NamedDestination]
```

Returns the names that links can use to go to a page. A `NamedDestination` has `name` and
`page` (from 1, `None` if it isn't a page of the PDF).

## `attachments`

```python
ozaru.attachments(path: PdfSource, *, password: str | None = None) -> list[ozaru.Attachment]
```

Returns the files attached to the PDF. An `Attachment` has `name`, `filename`, `description`,
`mime_type`, `size` (as the PDF says it), `creation_date`, `modification_date` and `data` (the
contents, `None` if they can't be read), `safe_name`, and `save(path)` writes it to a file.

!!! warning "Don't trust the file name"
    `name` and `filename` come from the PDF and can be anything, such as `../../file`. Save a file
    with `safe_name`, or a name of your own: `attachment.save(folder / attachment.safe_name)`.
    `safe_name` is never a path, a hidden file or a name Windows keeps for itself, but two
    attachments can have the same one, and `save` replaces what is there.

## Writing the information, bookmarks, labels, attachments and pages

These functions take a PDF as the others do, and save the result to `output`, another
file, as `rotate` does. They take `password` and `incremental` too (see `rotate`), except
`delete_pages`. What they don't change stays as it was.

```python
ozaru.set_metadata(path, output, values: dict)
ozaru.set_bookmarks(path, output, bookmarks: Sequence[Bookmark | tuple])
ozaru.set_page_labels(path, output, labels: Sequence[dict])
ozaru.add_attachment(path, output, name: str, data: bytes | PdfSource, *, filename=None, description=None, mime_type=None)
ozaru.remove_attachment(path, output, name: str)
ozaru.crop(path, output, box: tuple[float, float, float, float], *, pages=None)
ozaru.delete_pages(path, output, pages: Sequence[int])
ozaru.add_blank_page(path, output, *, position=None, width=None, height=None)
```

**`set_metadata`**: `values` maps `title`, `author`, `subject`, `keywords`, `creator` and `producer`
to a `str`, `creation_date` and `modification_date` to a `datetime` (aware ones keep their time
zone) and `xmp` to the XML text. A `None` removes the value, and what `values` doesn't name stays.
The names are checked: `ValueError` for a name that doesn't exist, `TypeError` for a value of the
wrong type.

**`set_bookmarks`**: replaces the outline. Each item is a `Bookmark` (as `bookmarks` returns them)
or a tuple `(level, title, target)`, where `target` is a page number (from 1), an address (`str`) or
`None`. Items come in the order a viewer shows them; `level` is 1 for the top ones and at most one
more than the item before, or `ValueError`. An empty list removes the outline.

**`set_page_labels`**: replaces the labels. Each item is a `dict` with `page` (the first page of the
range, from 1; the first range must start at 1) and, if wanted, `style` (`"decimal"`, `"roman"`,
`"roman_lower"`, `"letters"` or `"letters_lower"`), `prefix` and `start` (the number of its first
page). `[{"page": 1, "style": "roman_lower"}, {"page": 3, "style": "decimal"}]` labels the pages
`i`, `ii`, `1`, `2`... An empty list removes them.

**`add_attachment`**: `data` is the contents as `bytes`, or the path of a file. `name` is what the
attachment is called in the PDF: one with that name is replaced. `filename` (by default the name of
the file given, or `name`) is what it is saved as, and `mime_type` is guessed from it if not given.

**`crop`**: `box` is `(x0, y0, x1, y1)`, measured from the top left corner of the visible area of
each page, as the boxes of words are. The text and drawings outside stay in the file, but viewers
and ozaru don't show them. `pages` are counted from 1 (all by default).

**`delete_pages`**: removes the pages, as `extract_pages` keeps some: the bookmarks, form and
named destinations are dropped. `ValueError` if no page would be left.

**`add_blank_page`**: `position` is the number the new page will have, from 1 (at the end by
default); `width` and `height` are in points, those of the first page by default. If the page isn't
added at the end, the page labels are removed, as they count pages by place.

`Document` has all of them as methods, with the PDF and its password left out:
`pdf.set_metadata(output, values)`, `pdf.crop(output, box)`...

## `find_sensitive`

```python
ozaru.find_sensitive(path, *, patterns=None, pages=None, password=None, hidden=True) -> list[SensitiveMatch]
```

Scan page text in reading order. Each result has a `kind`, a page number `page` from 1, the original
`text` and `boxes` in points from the top left of the unrotated crop box. Keep `text` out of logs.
Also available on a document (omit path and password) or a page (also omit pages). Pass
`hidden=False` to follow the default layer visibility.

A list replaces the four defaults. Each detector runs independently, so different kinds can overlap.

| Pattern | Candidate |
| --- | --- |
| `email` | Common ASCII email addresses with a dotted domain |
| `phone` | 10–12 digits or 8–15 with a leading plus, allowing spaces, hyphens and parentheses |
| `credit_card` | 13–19 digits with optional spaces or hyphens, passing the Luhn check, excluding repeated identical digits |
| `ip` | IPv4 or IPv6 literals. In `192.0.2.1:443` and `[2001:db8::1]:443`, only the address matches. |
| `name=mask` | A user-defined format. `#` matches one ASCII digit, `?` one ASCII letter. Other characters are literal and case-sensitive. |

Use 1–32 distinct names. Custom names accept up to 32 ASCII letters, digits or underscores and must
differ from the built-ins. Masks accept up to 128 UTF-8 bytes without control characters. Matches stay
within a line. Invalid patterns, incomplete page extraction (even outside the requested pages) or
more than 100,000 matches raise `ValueError`. An invalid page raises `IndexError`.

## `search`

```python
ozaru.search(path: PdfSource, text: str, *, case_sensitive: bool = False, pages: Sequence[int] | None = None, password: str | None = None, hidden: bool = False) -> list[ozaru.Match]
```

Finds `text` and returns where it is, in reading order. Letters of any case match unless
`case_sensitive`, runs of whitespace (in the page and in `text`) count as one space, and a match
can go over several lines of a block. The search is for text, not for words: `"the"` is in
`"other"`. `pages` are the pages to search, counted from 1 (all by default). Text of the
[layers](../tutorial/layers.md) the PDF hides is found only with `hidden=True`.

A `Match` has `page`, `text` (as the page has it), `boxes` (one for each line the match is on) and
`bbox` (around all of them), measured from the top left of the visible area, as the boxes of words
are.

## `layers`

```python
ozaru.layers(path: PdfSource, *, password: str | None = None) -> list[ozaru.Layer]
```

Returns the layers of the PDF (optional content), in the order it lists them, or an empty list.
A `Layer` has `name`, `visible` (whether the PDF opens with it shown), `locked` and `intents`.
What a hidden layer has isn't extracted, searched, listed or drawn. Also `Document.layers`. See
[Layers](../tutorial/layers.md).

## `set_layers`

```python
ozaru.set_layers(path: PdfSource, output, *, show=None, hide=None, password: str | None = None,
                 incremental: bool = False) -> None
```

Saves the PDF so that it opens with the layers named in `show` shown and those in `hide` hidden;
each is a name or several, and every layer with the name changes. Also
`Document.set_layers(output, ...)`.

**Raises** `ValueError` if the PDF has no layer of a name given, or a name is both shown and
hidden; and what saving raises.

## `tags`

```python
ozaru.tags(path: PdfSource, *, password: str | None = None) -> list[ozaru.Tag]
```

Returns the PDF's tags (its structure tree): the top elements, each with the ones inside it in
`children`, in reading order; an empty list if it isn't tagged. A `Tag` has `kind` (the standard
kind after the role map), `tag` (the PDF's own name), `title`, `alt`, `language`, `actual_text`,
`expansion`, `pages` (counted from 1), `text` (read in the tags' order) and `children`. Also
`Document.tags`. See [Tags](../tutorial/tags.md).

## `set_tags`

```python
ozaru.set_tags(path: PdfSource, output, changes=None, *, language: str | None = None,
               password: str | None = None, incremental: bool = False) -> None
```

Changes tags read with `tags` from the same PDF and saves the result to `output`. `changes` is a
dict from each `Tag` to what changes, or a list of `(tag, what)` pairs; what changes is a dict of
`alt`, `title`, `language`, `actual_text` and `expansion`, each a text or `None` to remove it. `language` sets the language of the whole
document. With `incremental=True`, the change is added at the end of the file, which keeps its
signatures. Also `Document.set_tags(output, ...)`.

**Raises** `ValueError` for a key that isn't one of those, a tag read from another PDF, or a tag
written inside its parent rather than as an object of its own; `TypeError` if a key isn't a `Tag`.

## `extract_spans`

```python
ozaru.extract_spans(path: PdfSource, *, password: str | None = None) -> list[ozaru.Span]
```

Returns the pieces of text of each line that have one font, one size and one color, page by page.
A gap of more than an em (between the cells of a table row, for example) starts a new span.

A `Span` has `page`, `block` and `line` (all from 1), `text`, `font` (as the PDF names it, such as
`ABCDEF+Arial-BoldMT`), `size` in points, `color` as `(red, green, blue)`, `bold` and `italic` (as
the name of the font says), and a box (`x0`, `y0`, `x1`, `y1` and `bbox`) as the boxes of words.

## `images_to_pdf`

```python
ozaru.images_to_pdf(images: Sequence[PdfSource], output, *, page_size=None, margin=0.0, dpi=72.0, orientation="auto") -> None
```

Makes a PDF with a page for each picture, JPEG, PNG, BMP, GIF, TIFF or JPEG 2000, given as paths or bytes, in order;
a TIFF of several pages (a scan or a fax) gives a page for each, and of an animated GIF the first picture is used.

| Argument | Meaning |
|---|---|
| `page_size` | `"image"` or `None` (default): each page is as big as its picture at `dpi`, plus the margin. The name of a paper (`"a0"` to `"a6"`, `"letter"`, `"legal"`, `"tabloid"`) or `(width, height)` in points: every page is that size and the picture is scaled to fit inside the margin and centered. |
| `margin` | Points around the picture. |
| `dpi` | Pixels per inch when the page is as big as the picture; 72 draws a point for each pixel. |
| `orientation` | For a paper: `"auto"` turns the page to the shape of the picture, or `"portrait"` / `"landscape"`. |

A JPEG is written as it is, without decoding it; a PNG keeps its colors and transparency. A JPEG whose Exif tag
says it is turned (1 to 8) is drawn upright, with the page the shape it looks. A picture that isn't one of those,
or is damaged, raises `ValueError` that says which one (`Picture 2`, or its path), and nothing is written.

## `extract_lines`, `extract_headings` and `extract_regions`

```python
ozaru.extract_lines(path: PdfSource, *, password: str | None = None) -> list[ozaru.TextLine]
ozaru.extract_headings(path: PdfSource, *, password: str | None = None) -> list[ozaru.Heading]
ozaru.extract_regions(path: PdfSource, *, password: str | None = None) -> list[ozaru.Region]
```

The structure of the pages, page by page and from the top, with boxes measured as those of words.

- **`TextLine`**: `page`, `block` (from 1), `text`, `size` (its largest character, in points), `font` (the
  first piece of text, as the PDF names it), `bold` and `italic` (all its text is), and a box.
- **`Heading`**: `page`, `level` (from 1, the largest), `text`, `size` and a box. A heading is a short block, not a
  list, in a size more than 12 % over the body text of the document (up to six sizes make levels 1 to 6), or a
  short title in bold at the body size, one level under those (not when most of the text is in bold). A title
  with its number, such as `1. Introduction`, is a heading in the larger size and a list item at the body size.
- **`Region`**: `page`, `kind` (`"heading"`, `"paragraph"`, `"list"`, `"table"` or `"image"`), `level` (of a
  heading, else `None`), `text` (a list has an item on each line without its marker; a table is Markdown; an
  image has none) and a box. Text inside a table is not repeated.

`Document` has `lines`, `headings` and `regions`, and each `Page` has those of its page.
The command line has `lines`, `headings` and `regions`.

## `extract_tables`

```python
ozaru.extract_tables(path: PdfSource, *, strategy: str = "both", password: str | None = None) -> list[ozaru.Table]
```

Returns the tables, page by page. `strategy` says how they are found:

- `"lines"`: grids made of the lines the page draws: strokes, rectangles and filled rectangles so
  thin that they are rules. Where lines cross, cells are made; cells that share a corner are one
  table, and a single box is not a table.
- `"text"`: text that lines up in columns and rows: three rows or more, two columns or more, short
  cells. A column of bullets or numbers is a list, and columns of prose aren't tables.
- `"both"` (the default): lines first, and text where there are no lines.

A `Table` has `page`, `rows` (the text of each cell, row by row from the top; `None` where the row
has no cell, as after a cell that spans columns), `ruled` (made of lines), `markdown` and a box.

## `to_markdown`

```python
ozaru.to_markdown(path: PdfSource, *, page_markers: bool = False, strategy: str = "both", password: str | None = None) -> str
```

Returns the PDF as Markdown, to read or to give to a language model:

- **Headings** by the size of their text compared with that of the whole document: the largest
  sizes of short blocks, up to six, are `#` to `######`.
- **Bold and italic** from the names of the fonts.
- **Lists**: lines that start with a bullet or `1.` stay list items, and a line that goes on
  belongs to its item. A numbered title in the size of a heading, such as `1. Introduction`, is a heading.
- **Tables** as Markdown tables, in their place and without their text repeated.
- **Paragraphs** joined, with words cut by a hyphen at the end of a line put back together, and
  `*`, `_` and the like escaped.

With `page_markers`, each page starts with a comment, `<!-- page 2 -->`, so the page of each part
is known. `strategy` is as in `extract_tables`.

`Document` has `spans`, `tables`, `markdown`, `to_markdown(...)`, `search(...)` and
`find_tables(strategy=...)`, and each `Page` has `spans`, `tables`, `markdown` and `search(...)`;
what they read is kept.

## Drawing on pages

```python
ozaru.draw(path: PdfSource, output, items: Sequence[Text | TextArea | RichText | Shape | Picture | Line | Rect | Ellipse | Polygon], *, password=None, incremental=False)
ozaru.add_watermark(path: PdfSource, output, text: str, *, pages=None, font="Helvetica-Bold", size=None, color=None, opacity=0.3, rotation=45.0, password=None, incremental=False)
ozaru.text_width(text: str, *, font="Helvetica", size=12.0, kerning=False, ligatures=False) -> float
ozaru.measure_text(text: str, *, width: float, font="Helvetica", size=12.0, line_height=1.2, kerning=False, ligatures=False) -> ozaru.TextMeasure
```

`draw` adds what `items` say to the pages, in order, over what each page has, and saves the result
to `output`; the pages' own content is not touched. **Positions are in points, measured from the top
left corner of the visible area of the page**, as the boxes of words are: `y` grows downwards.

| Item | Draws | Arguments after `page` |
|---|---|---|
| `Text` | text in a standard font or a TrueType file | `x, y, text, *, font="Helvetica", size=12, color, opacity=1, rotation=0, align="left", valign="baseline", kerning=False, ligatures=False` |
| `RichText` | text in a rectangle whose pieces change style (see below) | `x0, y0, x1, y1, runs, *, font="Helvetica", size=12, color, opacity=1, align="left", valign="top", line_height=1.2, overflow="error", fit=False, min_size=4, kerning=False, ligatures=False` |
| `TextArea` | text that fills a rectangle, in lines that break to fit it | `x0, y0, x1, y1, text, *, font="Helvetica", size=12, color, opacity=1, align="left", valign="top", line_height=1.2, overflow="error", fit=False, min_size=4, kerning=False, ligatures=False` |
| `Shape` | a path built from lines, curves, arcs and figures | `fill=None, stroke=black, width=1, dash=(), opacity=1, even_odd=False, cap="butt", join="miter", miter_limit=10`, then the methods below |
| `Picture` | a JPEG, PNG, BMP, GIF, TIFF or JPEG 2000 file (its first page) | `x, y, source, *, width=None, height=None, opacity=1, rotation=0` |
| `Line` | a straight line | `x0, y0, x1, y1, *, color, width=1, dash=(), opacity=1, round_ends=False` |
| `Rect` | a rectangle | `x0, y0, x1, y1, *, fill=None, stroke=black, width=1, dash=(), opacity=1` |
| `Ellipse` | an ellipse inside that box | the same as `Rect` |
| `Polygon` | a path through points, closed by default | `points, *, fill=None, stroke=black, width=1, dash=(), opacity=1, closed=True` |

- **Colors** are `(red, green, blue)` with each from 0 to 255, `"#rrggbb"`, `"#rgb"` or a name
  (`"red"`, `"gray"`, `"orange"`...). **Opacity** goes from 0 (invisible) to 1.
- **Fonts** are the standard 14, which every reader has and take no space in the file: `Helvetica`,
  `Times-Roman` and `Courier`, each with `-Bold`, `-Italic` (or `-Oblique`) and `-BoldItalic`, and
  `Symbol` and `ZapfDingbats`. `"times"`, `"courier"`, `"serif"` and similar are accepted. They have
  the letters of Western Europe, such as `ñ ü é € « »`; a character they don't have is a
  `ValueError` that names it. **A font of your own** is the path of a TrueType file (`.ttf`, as a
  string or a `Path`) given as `font`: it is embedded with only the glyphs the drawing uses (a
  subset, so the file stays small) and the text can still be selected and extracted. The font needs
  the characters; its license must allow embedding and subsetting (`fsType` of the font), or it is a
  `ValueError`; OpenType fonts with PostScript outlines (`.otf`) aren't supported yet. There is no
  shaping of complex scripts (Arabic, Indic).
- **Asian fonts**: `font="china-s"` (simplified Chinese), `"china-t"`, `"japan"` or `"korea"` use the font every reader
  has for the script, which isn't in the file; the characters must be of the Basic Multilingual Plane. See
  [Asian text, kerning and ligatures](../tutorial/asian-text-kerning.md).
- **`kerning` and `ligatures`** (off by default) apply the pair adjustments (`GPOS` `kern`, or the old `kern`
  table) and the `liga` ligatures of a TrueType font file, and change the width of the text; ligatures extract as
  their letters. They do nothing for the standard fonts, the Asian fonts or a font without those tables.
- **`TextArea`**: the text fills the rectangle with corners `(x0, y0)` and `(x1, y1)`. Lines break at
  spaces so none is wider than the box; a new line in `text` starts a paragraph (an empty one stays
  empty); a run of spaces counts as one; a word wider than the box breaks between its letters.
  `align` is `"left"`, `"center"`, `"right"` or `"justify"` (the gaps between words widen so both
  sides are reached; the last line of each paragraph stays at the left). `valign` (`"top"`,
  `"middle"`, `"bottom"`) says where the lines sit in the box. `line_height` is the distance between
  baselines as a multiple of `size`. If the text needs more lines than the box has room for,
  `overflow="error"` raises `ValueError` saying how many lines it takes and how many fit, and
  nothing is drawn; `overflow="clip"` draws the lines that fit. `font`, `size`, `color` and
  `opacity` are as for `Text`, TrueType files included. With `fit=True`, `size` is the biggest to use
  and the text is drawn at the biggest size, down to `min_size`, at which it fits; a text that
  already fits keeps its size. See [Text in a box](../tutorial/text-area.md).
- **`RichText`** is a `TextArea` whose `runs` (a list of `Run` and strings, or one string with `**bold**` and
  `*italic*` marks) can differ. `Run(text, *, bold=None, italic=None, color=None, size=None, font=None)`: what is
  `None` comes from the `RichText`; `bold` and `italic` pick the `Helvetica`, `Times` or `Courier` font of the
  same family (anything else is a `ValueError`: give the run its own `font`). Lines break over all the runs, a
  word may change style inside, and a line is as tall as its biggest piece (`line_height` times that size).
  `fit=True` shrinks every size by one factor, down to `min_size` for the base `size`. `ozaru.markup(text)`
  returns the runs of a marked string. See [Text with several styles](../tutorial/rich-text.md).
- **`Shape`** is built, not given its geometry: `Shape(page, ...)` then `move_to(x, y)`, `line_to(x, y)`,
  `curve_to(x1, y1, x2, y2, x, y)`, `quad_to(x1, y1, x, y)`, `arc(cx, cy, radius, start, sweep, *, ry=None)`,
  `close()`, `polygon(points, *, closed=True)`, `rect(x0, y0, x1, y1)`, `rounded_rect(x0, y0, x1, y1, radius)`,
  `circle(cx, cy, radius)` and `ellipse(x0, y0, x1, y1)`; each returns the shape. All its figures are
  painted together with the style given to `Shape`. Angles are in degrees, counterclockwise as seen on
  the page, 0 pointing right. `line_to`, `curve_to`, `quad_to` and `close` need a current point
  (`move_to` first), or they raise `ValueError`; `arc` on an empty path begins a figure. A shape with no
  parts, or with neither fill nor stroke, is a `ValueError` when drawn. With `even_odd=True` a figure
  inside another is a hole. See [Shapes](../tutorial/shapes.md).
- **`measure_text`** breaks `text` as `TextArea` does in a box `width` points wide, without drawing,
  and returns `TextMeasure(lines, width, height)`: the lines, the width of the widest and the height
  they take, in points. A character the font doesn't have is a `ValueError`.
- **`Picture`**: `(x, y)` is the top left corner of the picture; `source` is the path of the file or its
  bytes. With one of `width` and `height` (points) the other keeps the shape of the picture, with
  both it is stretched, and with none each pixel is a point. JPEG files are embedded as they are
  (gray, RGB and CMYK, baseline or progressive); PNG files are decoded, with their transparency as a
  soft mask. Anything else is a `ValueError`.
- **`Text`**: `(x, y)` is where the baseline starts; with `align="center"` or `"right"`, where its
  middle or end is; with `valign="middle"`, `y` is the middle of the letters. `rotation` turns it
  counterclockwise around `(x, y)`.
- The page is not changed in the file where it was a rotation: positions are in the unrotated page,
  as the boxes of words are.

`add_watermark` writes `text` across the middle of each page (`pages`, from 1, by default all),
turned `rotation` degrees, in `color` (gray by default) and `opacity`. By default its size makes the
text as wide as 70 % of the diagonal of the page.

`text_width` is the width of a text in points, in a standard font or a `.ttf` file, to place it: `x = page_width - 72 -
ozaru.text_width(text, size=12)` ends it a margin from the right edge.

`Document` has `draw(output, items)` and `add_watermark(output, text, ...)`.

## Annotating

```python
ozaru.annotate(path: PdfSource, output, items: Sequence[Highlight | Underline | StrikeOut | Squiggly | Note | Link | Box | Oval | Arrow | Ink | TextBox], *, password=None, incremental=False)
ozaru.delete_annotations(path: PdfSource, output, *, pages=None, subtypes=None, name=None, author=None, contains=None, password=None, incremental=False) -> int
ozaru.update_annotations(path: PdfSource, output, changes: dict, *, pages=None, subtypes=None, name=None, author=None, contains=None, password=None, incremental=False) -> int
ozaru.highlight(path: PdfSource, output, text: str, *, kind="highlight", case_sensitive=False, pages=None, color=None, opacity=1.0, note=None, author=None, password=None, incremental=False) -> int
```

`annotate` adds the marks to their pages, keeping everything else, and saves the result to `output`.
Each item has `page` (from 1) and `boxes`, which is one `(x0, y0, x1, y1)` or a list of them (one for
each line), **in points from the top left corner of the visible area of the page**, as the boxes of
words, spans and search results are; and optionally `color` (as for `draw`; yellow for a `Highlight`,
red for the others), `opacity`, `note` (the comment), `author`, `subject` and `date` (a `datetime`;
now by default).

| Item | Draws |
|---|---|
| `Highlight` | a translucent band, multiplied with the page so the text under it stays dark |
| `Underline` | a line under the text |
| `StrikeOut` | a line through the text |
| `Squiggly` | a wavy line under the text |

Each mark is a standard annotation with its own appearance stream, so it shows in any reader, it is
listed by `annotations` (with `quad_points`, `color`, `contents`, `author`, `subject` and `modified`),
and it can be changed or deleted in a viewer. An `IndexError` names a page that doesn't exist, and a
`ValueError` a box that isn't four numbers.

More annotations, all with `page` first, the keyword arguments `color`, `opacity`, `note`, `author`,
`subject` and `date`, and positions from the top left of the page:

| Item | Is | Arguments after `page` |
|---|---|---|
| `Note` | a sticky note, whose `text` opens when clicked | `x, y, text, *, open=False` (the icon is yellow by default) |
| `Link` | an area that goes somewhere | `box, *, uri=None, to_page=None, border=0` (a `uri` or a `to_page` from 1, not both; blue frame if `border` > 0) |
| `Box`, `Oval` | a rectangle, an ellipse | `box, *, fill=None, width=1.5` (outlined in `color`, red by default) |
| `Arrow` | a line, with an arrowhead at its end | `start, end, *, width=1.5, arrow=True` |
| `Ink` | a freehand drawing | `strokes, *, width=1.5` (a list of strokes, each a list of `(x, y)`) |
| `TextBox` | text in Helvetica wrapped in a box | `box, text, *, size=12, fill=None, border=0` (`color` is the text's, black by default) |

Each is a standard annotation with its own appearance. A text the font can't draw, a box with no area
or an ink drawing without points is a `ValueError`.

`delete_annotations` removes the annotations on `pages` that match every filter given, and returns
how many it removed: `subtypes` (`["Highlight", "Link"]`), the `name` (`/NM`) or `author`, or text the
comment `contains`; with none, all go, except form fields, which are never removed. `update_annotations`
sets `contents`, `author` and `subject` (text, or `None` to remove) and `hidden` on those that match
and returns how many it changed; their drawing isn't redone. `Document` has `annotate`,
`delete_annotations` and `update_annotations`.

`highlight` searches the PDF as `search` does and marks each match (one box for each line it is on)
with the `kind` given; it returns how many places it marked. `Document` has `annotate(output, items)`.

## Form fields and flattening

```python
ozaru.add_fields(path: PdfSource, output, items: Sequence[TextField | CheckBox | RadioGroup | Dropdown | ListBox | Button | SignatureField], *, password=None, incremental=False)
ozaru.flatten_form(path: PdfSource, output, *, fields=None, pages=None, password=None, incremental=False) -> int
ozaru.flatten_annotations(path: PdfSource, output, *, pages=None, subtypes=None, name=None, author=None, contains=None, password=None, incremental=False) -> int
```

`add_fields` adds the fields to their pages and to the form (made if the document has none), each
with its own appearance. Every item has `page` and `name` first (the name must be new in the form and
have no dots), then its box (a `RadioGroup` has `buttons` instead), and keyword arguments for the look:
`font_size` (0 fits the box), `color` (of the text), `border` (a color or `None`), `background`,
`border_width`, `align` (`"left"`, `"center"`, `"right"`), `read_only`, `required` and `tooltip`.

| Item | Is | Other arguments |
|---|---|---|
| `TextField` | a box to type in | `box, *, value="", multiline=False, password=False, max_length=None` |
| `CheckBox` | on or off | `box, *, checked=False` |
| `RadioGroup` | round buttons, one field | `buttons, *, selected=None` (`buttons` are `(box, value)`) |
| `Dropdown` | a drop-down list | `box, options, *, value=None, editable=False` |
| `ListBox` | a list to choose from | `box, options, *, selected=(), multiple=False` |
| `Button` | a push button | `box, caption, *, uri=None` |
| `SignatureField` | a place to sign | `box` |

`options` are texts, or `(value, text)` pairs. A name that is taken or has dots, a value that is not
one of the options, a radio `selected` that is not one of the buttons, a box without area or a
character Helvetica can't draw is a `ValueError`.

`flatten_form` puts the drawing of each widget on its page and removes the widgets and their
fields: `fields` are the full names of the fields to flatten (all by default), `pages` the pages to do.
A field without a drawing gets one from its value; hidden ones are removed without being drawn; with no
fields left, the form is removed. It returns how many widgets it flattened. `flatten_annotations` does
the same for annotations that are not form fields, chosen by `subtypes`, `name`, `author` and
`contains` as for `delete_annotations`; links stay unless `subtypes` names `Link`. `Document` has
`add_fields`, `flatten_form` and `flatten_annotations`.

## Comparing

```python
ozaru.compare(path_a: PdfSource, path_b: PdfSource, *, visual=False, scale=1.0, threshold=32, password_a=None, password_b=None) -> Comparison
ozaru.diff_page(path_a: PdfSource, page_a: int, path_b: PdfSource, page_b: int, *, scale=1.0, threshold=32, password_a=None, password_b=None) -> bytes
```

`compare` pairs the pages of the two PDFs by what they say (so a page added or removed doesn't change the pages
after it, and pages of more than 2,000 page files are paired by number), compares the words of each pair one by
one, and compares the information, bookmarks, attachments and form field values. With `visual=True` it also draws
the paired pages at `scale` and compares them as pictures: a pixel differs if a color changes by more than `threshold`
(0 to 255), and pages whose contents are the same aren't drawn.

A `Comparison` has:

| Attribute | Is |
|---|---|
| `identical` | whether nothing that was compared differs |
| `pages` | a `PageComparison` for each page of the pairing, in order |
| `changed_pages` | the pages whose `status` isn't `"same"` |
| `info` | `InfoChange(key, old, new)` for each entry of the information that differs |
| `bookmarks_removed`, `bookmarks_added`, `attachments_removed`, `attachments_added` | titles and names |
| `fields` | `FieldChange(name, old, new)`; `None` where the field isn't in a PDF |
| `summary()`, `str(result)` | the differences as text |
| `highlight(output_a, output_b)` | saves both PDFs with the differences marked |
| `report(output, *, number_index=True)` | saves a single unencrypted PDF with counts, bookmarks and marked previews of changed page pairs. Use a different path from both inputs. |

A `PageComparison` has `page_a` and `page_b` (from 1; `None` for a page that was added or removed), `status`
(`"same"`, `"changed"`, `"added"` or `"removed"`), `changes` (a list of `TextChange` with `removed`, `added`,
`removed_boxes` and `added_boxes`, boxes from the top left of each page), `size_changed`, and, with `visual=True`,
`difference` (the share of the page that looks different, from 0 to 1) and `regions` (boxes).

`TextChange.has_digits` is true if either side contains a Unicode decimal digit. By default, the report
links excerpts of those changes to the corresponding preview sheets. Entirely added or removed pages
have no paired text changes. Set `number_index=False` to omit this index.

`diff_page` is a PNG of how a page differs from another of the same size: red where only the first has ink, green
where only the second has, the rest faded. A `PasswordError` or `IndexError` is as for the other functions.

## Sanitizing

```python
ozaru.sanitize(path: PdfSource, output, *, metadata=True, keep_info=(), scripts=True, attachments=True, bookmarks=False, comments=False, form_values=False, structure=False, everything=False, password=None) -> SanitizeReport
```

Takes out of the PDF what it carries besides what its pages show, and saves the result to `output`; the pages
look the same.

| Option | Takes out | On by default |
|---|---|---|
| `metadata` | the document information except the names in `keep_info`, XMP metadata, `PieceInfo`, thumbnails, and the metadata of pages, images and drawings | yes |
| `scripts` | JavaScript and the actions that launch files, send forms or play media (a chain of actions with one of them goes whole), additional actions of the document, pages, annotations and fields, XFA, media annotations; links to addresses and pages stay | yes |
| `attachments` | attached files, file attachment annotations and associated files | yes |
| `bookmarks` | the outline | no |
| `comments` | annotations that aren't links or form fields | no |
| `form_values` | the values of form fields, which are emptied (and drawn empty) | no |
| `structure` | the tags of tagged files | no |

`everything=True` turns on the last four. It returns a `SanitizeReport` with `info_entries`,
`metadata_streams`, `private_data`, `scripts`, `attachments`, `bookmarks`, `comments`, `form_values` and
`structure` (the numbers taken out) and `empty`. It doesn't reach text in the content of pages (use `redact`), font
names or the file identifier, and it is never saved incrementally.

## Compressing

```python
ozaru.compress(path: PdfSource, output, *, object_streams=True, deflate=True, merge_duplicates=True, clean=True, subset_fonts=True, linearize=False, max_dpi=None, jpeg_quality=None, password=None) -> CompressReport
```

Saves the PDF smaller to `output`, without loss: the pages show the same.

| Option | Does | On by default |
|---|---|---|
| `object_streams` | packs the objects that aren't streams into compressed object streams, with a cross-reference stream (PDF 1.5); `False` writes a classic table, `None` as the original | yes |
| `deflate` | compresses with Flate the streams that have no filter, compresses again those with the filters for text (Flate, LZW, run length, ASCII hex and base-85) when smaller, and takes those filters off JPEG, JPEG 2000, JBIG2 and fax images; XMP metadata stays as it is | yes |
| `merge_duplicates` | writes once objects and streams that are the same byte for byte; never pages, annotations, form fields, structure elements or layers | yes |
| `clean` | writes the content of pages and of the forms they draw again, shortest, without operations that change nothing, a page's streams joined; leaves out the resources the content doesn't name (not when a form or Type 3 font without resources of its own, or an operator outside the standard, could use them); content with errors stays | yes |
| `subset_fonts` | keeps in each embedded font (TrueType, OpenType, CFF, Type 1) only the glyphs the pages, what they draw and the appearances of annotations show, with the subset prefix in its name; the fonts of a form (`/DR`), font collections, and fonts used by content with errors stay whole | yes |
| `linearize` | writes the file for fast web view (linearized, ISO 32000-2 Annex F): the first page first, with hint tables of where every page and the bookmarks are; a classic cross-reference table, without object streams | no |
| `max_dpi` | gives pictures shown at more dots per inch than this (with 10 % margin) fewer pixels, averaged; their soft masks too; a JPEG is written as JPEG again, other pictures without loss | no |
| `jpeg_quality` | 1 to 100: writes photographs as JPEG at this quality when smaller; never soft masks | no |

Unused objects are always left out. A stream whose data is damaged is written as it was. It returns a
`CompressReport` with `size_before`, `size_after`, `streams_compressed`, `streams_recompressed`, `objects_merged`,
`content_streams_cleaned`, `operations_removed`, `resources_removed`, `images_optimized`, `images_downsampled`,
`images_to_jpeg`, `image_bytes_saved`, `fonts_subset`, `font_bytes_saved`, `linearized`, `saved` (bytes) and `ratio` (after over before). With `deflate`, pictures that
aren't JPEG are written again without loss when smaller (gray, fewer bits, PNG predictor); without `max_dpi` and
`jpeg_quality` they keep their resolution and quality. Left as they are: pictures with `/Decode` or a color key
mask, CMYK, spot colors, Lab, 16 bits, JPEG 2000, JBIG2, fax and inline pictures. `ValueError` if `max_dpi` isn't a
positive number or `jpeg_quality` is outside 1 to 100.

## Validating

```python
ozaru.validate(path: PdfSource, *, password=None) -> ValidationReport
```

Reads all of the PDF as a reader would and reports what is wrong with it, changing nothing: the cross-reference
data and every object, the data of every stream, references to objects that aren't in the file, the content of
every page, every image (JPEG, JBIG2 and fax decoded to the end) and every font with its embedded program, and the
linearization dictionary if there is one.

`ValidationReport` has `version`, `pages`, `objects`, `encrypted`, `linearized` (and its dictionary matches the
file), `issues` (errors first), `errors`, `warnings`, `ok` (no errors) and `summary()`. Each `ValidationIssue` has
`severity` (`"error"`: something a reader loses or may fail on; `"warning"`: outside the standard, worked around
without loss), `code`, `message`, `page` (from 1), `object` and `offset`, the last three `None` when not known.

Codes: those of the engine's diagnostics (such as `XrefRebuilt`, `WrongStreamLength`, `DamagedFlateData`,
`MissingFont`, `DamagedContent`), and `UnreadableObject`, `MissingObject`, `DamagedStream`, `DamagedImage`,
`UnsupportedImage`, `UnreadableFont`, `DamagedFontProgram`, `DamagedPage`, `LinearizationOutdated`,
`BrokenLinearization`, `TooManyProblems` and `CannotOpen` (the file can't be opened as a PDF: the report has only
this error). `PasswordError` if it is protected and `password` isn't right.

## Checking PDF/A

```python
ozaru.check_pdfa(path: PdfSource, level: str | None = None, *, password=None) -> ConformanceReport
```

Checks the PDF against a level of PDF/A, changing nothing: `"1a"`, `"1b"`, `"2a"`, `"2b"`, `"2u"`, `"3a"`, `"3b"`
or `"3u"` (also written `"PDF/A-2b"`); without one, the level the PDF's XMP metadata claims, or else PDF/A-2b. See
[Check PDF/A](../tutorial/pdfa.md) for the rules.

`ConformanceReport` has `standard` (such as `"PDF/A-2b"`), `claimed` (the level the PDF says it meets, or `None`),
`failures`, `truncated` (more than 1,000 different failures), `compliant` and `summary()`. Each
`ConformanceFailure` has `rule`, `message`, `count`, `page` (the first, from 1), `object` (the first object
number), the last two `None` when not known, and `clause` (the clause of ISO 19005 for the part checked, such as
`"6.2.11.4.1"`). `ValueError` for a level that isn't one of those or a file that can't
be opened; `PasswordError` if it is protected and `password` isn't right.

## Converting to PDF/A

```python
ozaru.convert_to_pdfa(path: PdfSource, output, level: str = "2b", *, password=None) -> PdfaConversion
```

Converts the PDF to a level of PDF/A (the levels of `check_pdfa`, `"2b"` by default) and saves it to `output`; the
original isn't changed and the pages look the same. See [Convert to PDF/A](../tutorial/pdfa.md#convert-to-pdfa) for
what it does.

`PdfaConversion` has `standard` (such as `"PDF/A-2b"`), `changes` (a `dict` of what was changed, by kind, and how
many times: `metadata`, `output-intent`, `fonts-embedded`, `fonts`, `scripts`, `actions`, `additional-actions`,
`annotations-removed`, `annotations`, `attachments`, `attachments-described`, `lzw`, `graphics-states`, `images`,
`forms`, `layers`, `interactive-form`, `signatures`, `catalog`, `resources`, `information`, `marked`), `report`
(the `ConformanceReport` of the file written: what the conversion couldn't fix), `compliant` and `summary()`.
`ValueError` for a level that isn't one of those or a file that can't be opened; `PasswordError` if it is protected
and `password` isn't right.

## Checking PDF/UA

```python
ozaru.check_pdfua(path: PdfSource, *, password=None) -> ConformanceReport
```

Checks the PDF against PDF/UA-1 (ISO 14289-1), the standard for accessible PDFs, changing nothing. The report is
the `ConformanceReport` of `check_pdfa`, its `standard` `"PDF/UA-1"`, `claimed` the part the XMP's `pdfuaid`
says, and each failure's `clause` one of ISO 14289-1 (such as `"7.18.3"`). See [Check PDF/UA](../tutorial/pdfua.md)
for the rules. `ValueError` for a file that can't be opened; `PasswordError` if it is protected and `password`
isn't right.

## Redacting

```python
ozaru.redact(path: PdfSource, output, items: Sequence[Redaction], *, images="pixels", graphics="covered", annotations=True, password=None) -> RedactionReport
ozaru.redact_sensitive(path: PdfSource, output, *, patterns=None, pages=None, fill="black", images="pixels", graphics="covered", annotations=True, password=None) -> SensitiveRedactionReport
ozaru.redact_text(path: PdfSource, output, text: str, *, case_sensitive=False, pages=None, fill="black", images="pixels", graphics="covered", annotations=True, password=None) -> int
ozaru.replace_text(path: PdfSource, output, old: str, new: str, *, case_sensitive=False, pages=None, font=None, size=None, color=None, shrink=True, images="pixels", graphics="covered", annotations=True, password=None) -> int
```

`Redaction(page, box, *, fill="black", text=None, font="Helvetica-Bold", size=None, color=None)`: `box` is
`(x0, y0, x1, y1)` in points from the top left of the visible area of the page, as the boxes of words and
search results are. `fill` is the color of the box drawn over the area (`None` for none). `text` is a label
written in the middle of the box once its content is gone; it shrinks to fit, and `color` is white over a dark
fill and black otherwise unless given.

`redact` takes **out of the file** what is under each area and saves the result to `output`:

- text: the letters are removed from the content of the page and the rest of the line keeps its
  place; a letter goes if the center of its box is in the area or a quarter of its box is;
- `images`: `"pixels"` blanks the pixels under the area and keeps the rest of the picture (an image
  whose pixels can't be read is removed), `"remove"` takes out the whole image, `"keep"` leaves it;
- `graphics`: `"covered"` removes the lines and shapes that are all inside the area, `"touched"` those
  that touch it, `"keep"` none;
- `annotations`: remove those that touch the area; form fields are never removed, and a `UserWarning`
  says how many are under an area.

It follows the forms (reusable drawings) the page paints, copying them for that page. It doesn't
reach bookmarks, form fields, the structure of tagged files, the metadata, attachments, the glyphs of
Type 3 fonts or patterns. It never saves incrementally. A page too complex to be checked to the end
is a `ValueError` and nothing is saved.

It returns a `RedactionReport` with `glyphs`, `images_removed`, `images_blanked`, `paths`, `forms`,
`annotations` and `widgets_left`, and `empty` (nothing was under the areas). `redact_text` finds the
text as `search` does and redacts one box for each line of each match; it returns how many places it
redacted.

`redact_sensitive` reads the input once and applies [find_sensitive](#find_sensitive) rules to
the selected pages, including hidden layers. Choose a separate output path. Even when nothing matches,
the engine writes a full copy. `SensitiveRedactionReport.by_kind` counts candidates per rule and
`matches` sums them. `areas` counts rectangles after merging overlapping horizontal spans with identical
vertical bounds on the same page. `removed` is the underlying `RedactionReport`. Counts omit matched values.

`replace_text` redacts every place `old` is found with no box, and writes `new` at the start of each visible
one, along its baseline and at its angle, with the size and color of its first letter and a standard font
that looks like its font (Helvetica, Times or Courier, bold and italic kept); `font`, `size` and `color`
choose others. With `shrink` the text is made smaller when it is wider than the old line. A match over
several lines is replaced on its first line. It returns how many places were replaced.
See [Replace text in place](../tutorial/replace-text.md).

## `redaction_report`

```python
ozaru.redaction_report(path, *, pdf=None, json_output=None, patterns=None, password=None) -> dict
```

Read the input once. Run [verify_redaction](#verify_redaction) and [audit_redactions](#audit_redactions)
on those bytes. Use distinct output paths for the optional PDF and UTF-8 JSON files.
The PDF summarizes affected pages and document-level findings. JSON includes coordinates
where available. Request JSON alone for more than 11,000 affected rows.

The returned dictionary matches the JSON file. Schema version 1 includes `schema_version`,
`created_utc`, `sha256` of the original bytes, `patterns`, `status` and `recommendation`.
Inspect both `verification` (status, findings, gaps) and `audit` (status, availability flag
`available`, overlays, incomplete_pages, image_pages). The first applicable status wins:

1. `failed` for residual matches.
2. `suspicious` for a possible cover-up.
3. `inconclusive` for incomplete checks.
4. `verified` for no findings within the selected scope.

Custom rules appear as `custom_1`, `custom_2` and so on in custom rule order.
Keep the mapping privately if you need to repeat a check.

## `audit_redactions`

```python
ozaru.audit_redactions(path, *, pages=None, password=None) -> RedactionAudit
```

Check selected pages (from 1, all by default) including hidden layers. Also available as
`Document.audit_redactions(pages=...)` and `Page.audit_redactions()`.
A candidate is a single axis-aligned rectangle with solid fill and fill alpha at least 0.99
that covers at least half of an earlier non-space glyph's box. All fill colors qualify.

Each `RedactionOverlay` in `overlays` has `page`, `bbox` in points from the unrotated crop box's
top left, RGB `color` (0–255), `glyphs` with a text mapping and `unmapped` without one.
Counts are per rectangle and can overlap. The report omits character values.

- `suspicious` means at least one mapped glyph was covered geometrically.
- `inconclusive` means there are no such findings but there are gaps. See `image_pages` for
  pages containing images and `incomplete_pages` for damaged content, unknown mappings,
  clips, soft masks or a scan limit. A page gets up to five million box comparisons.
- `no_overlays_found` means neither condition was detected in the selected pages.

An empty selection or over 100,000 reported overlays across the document raises `ValueError`.

## `verify_redaction`

```python
ozaru.verify_redaction(path, *, patterns=None, password=None) -> RedactionVerification
```

Read a snapshot of the saved PDF with the same [rules](#find_sensitive) as detection.
The checker examines extractable page text including hidden layers, standard descriptive metadata and
raw XMP text, bookmark titles and URIs, form names, values, defaults and options, annotation contents,
names, authors, subjects and URIs, tag titles, alternate and actual text, expansions and extracted text,
attachment names and descriptions, named destination names and layer names.

`status` is `failed` if any rule matched, otherwise `inconclusive` for a nonempty `gaps` tuple,
otherwise `verified`. Only the last sets `ok=True`. Each item of `findings` has `kind`, `source`,
optional `page` and `boxes` for page text. Properties report one finding per matching kind per
string. Values and custom masks are omitted. Use non-sensitive rule names.

Gaps include detected images without OCR, attachment payloads, previous revisions indicated by
a trailer with `/Prev`, unreadable data, validation errors and scan limits. Property checks are
bounded to 100,000 objects, 16,777,216 characters in total and 4 MiB per string.
A missing or incorrect password raises `PasswordError`. Invalid rules raise `ValueError`.

## `PasswordError`

```python
class ozaru.PasswordError(ValueError)
```

Raised when a PDF is protected and no password was given, or the password given
is incorrect. See [Protected PDFs](../tutorial/protected-pdfs.md).

It is a subclass of `ValueError`, so code that catches `ValueError` catches it
too.

## `PageWarning`

```python
class ozaru.PageWarning(UserWarning)
```

Emitted by `extract_text`, `annotations`, `page_info`, `render_page`, `rotate`, `extract_pages`, `split` and `merge` for each page that could not be read.
The other pages are still returned or saved. See [Handle errors](../tutorial/handle-errors.md#pages-that-cant-be-read).

**Attributes**

| Name     | Type  | Description                                   |
|----------|-------|-----------------------------------------------|
| `page`   | `int` | Number of the page that failed, starting at 1 |
| `reason` | `str` | Why the page could not be read                |
