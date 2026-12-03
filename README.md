<p align="center">
  <img src="https://raw.githubusercontent.com/Jair-dev57/ozaru/main/assets/gorilla.png" alt="" width="170">
  &nbsp;&nbsp;
  <img src="https://raw.githubusercontent.com/Jair-dev57/ozaru/main/assets/ozaru-wordmark.svg" alt="Ozaru" height="78">
</p>

<p align="center"><strong>Read, analyze, draw, convert, edit and protect PDF files from Python.<br>
Small API, Rust core, no dependencies.</strong></p>

<p align="center">
  <a href="https://pypi.org/project/ozaru/"><img alt="PyPI" src="https://img.shields.io/pypi/v/ozaru?color=F47B20"></a>
  <a href="https://pypi.org/project/ozaru/"><img alt="Python" src="https://img.shields.io/pypi/pyversions/ozaru"></a>
  <a href="https://github.com/Jair-dev57/ozaru/actions/workflows/CI.yml"><img alt="CI" src="https://github.com/Jair-dev57/ozaru/actions/workflows/CI.yml/badge.svg"></a>
  <a href="https://github.com/Jair-dev57/ozaru/blob/main/LICENSE"><img alt="License: MIT" src="https://img.shields.io/pypi/l/ozaru"></a>
</p>

<p align="center">
  <a href="https://jair-dev57.github.io/ozaru/">Documentation</a> ·
  <a href="https://pypi.org/project/ozaru/">PyPI</a> ·
  <a href="https://jair-dev57.github.io/ozaru/changelog/">Changelog</a>
</p>

---

```python
import ozaru

text = ozaru.extract_text("invoice.pdf")                      # the text, in reading order
tables = ozaru.extract_tables("report.pdf")                    # tables, as rows or Markdown
ozaru.render_pages("catalog.pdf", "pages", format="jpeg")     # every page as a picture, on every core
ozaru.images_to_pdf(["scan.tif", "photo.jpg"], "out.pdf")     # pictures to PDF
ozaru.redact_text("contract.pdf", "safe.pdf", "ID 1234567")   # gone from the file, not just covered
print(ozaru.compare("v1.pdf", "v2.pdf").summary())             # what changed between two versions
```

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/Jair-dev57/ozaru/main/assets/speed-dark.svg">
    <img alt="Time to extract text and draw pages: ozaru against PyMuPDF and pypdf, shorter is better" src="https://raw.githubusercontent.com/Jair-dev57/ozaru/main/assets/speed-light.svg" width="760">
  </picture>
</p>

<p align="center"><sub>Median time of one call, on an Intel Core i5-11400H.
<a href="https://jair-dev57.github.io/ozaru/reference/speed/">All the numbers</a>.</sub></p>

## What it does

| | |
|---|---|
| **Read** | Text in reading order (columns, right to left, vertical), words, lines and blocks with their boxes, fonts, sizes and colors; search with positions. |
| **Analyze** | Tables, headings with their level, regions (paragraphs, lists, tables, images), the document as Markdown for language models, bookmarks, labels, attachments, metadata. |
| **Convert** | Pages to PNG, JPEG, BMP, PNM or TIFF (gray, transparent, a part of a page, many pages at once); pictures to PDF from JPEG, PNG, BMP, GIF, TIFF and JPEG 2000. |
| **Draw** | Its own renderer: TrueType, CFF, Type 1 and Type 3 fonts, transparency, every gradient (meshes too), JPEG, JPEG 2000, JBIG2 and fax images. |
| **Organize** | Merge, split, extract, insert, replace, move, rotate, crop and delete pages; metadata, bookmarks, labels and attachments. |
| **Edit** | Text, shapes and pictures on pages with your own fonts, watermarks, highlights, notes, links and drawings. |
| **Forms** | Read, fill, create and flatten form fields. |
| **Protect** | Real redaction, sanitizing (metadata, scripts, attachments), passwords (RC4, AES-128, AES-256), encryption with permissions. |
| **Compare** | The words, pages, information, bookmarks and fields that changed between two PDFs, and the pictures that differ. |

Every function has a command too: `uvx ozaru markdown report.pdf`, `uvx ozaru render-pages catalog.pdf -o pages`,
`uvx ozaru compare v1.pdf v2.pdf` and 46 more.

| | **ozaru** | PyMuPDF | pypdf |
|---|---|---|---|
| **License** | MIT | AGPL or paid | BSD |
| **Python dependencies** | none | none | none |
| **Engine** | Rust, `forbid(unsafe_code)`, 46 fuzz targets in CI | C (MuPDF) | pure Python |
| **Install** | one wheel, no compiler | one wheel | pure Python |
| **Image formats** | read and written by its own code: no Pillow, libjpeg or OpenJPEG under it | MuPDF's | needs Pillow |
| **Compare two PDFs** | built in | not built in | no |
| **Draws pages** | yes | yes | no |
| **Not yet** | signatures, PDF/A, optimizing, OCR: [on the way](https://github.com/Jair-dev57/ozaru/blob/main/design/engine.md) | | |

### Speed

| | **ozaru** | PyMuPDF | Pillow |
|---|---|---|---|
| A JPEG 2000 page scanned at 300 dpi | **81 ms** | 140 ms | 144 ms |
| 34 pages to JPEG at 100 dpi | **0.11 s** (`render_pages`) | 0.69 s | |

Text and words are faster than with PyMuPDF and about 8 times faster than with pypdf (the chart above).
Young and moving fast: the [road to 1.0.0](https://github.com/Jair-dev57/ozaru/blob/main/design/engine.md)
is to do everything PyMuPDF and pypdf do, and more.

## Installation

With [uv](https://docs.astral.sh/uv/), in your project:

```bash
uv add ozaru
```

From the terminal, with nothing installed:

```bash
uvx ozaru text invoice.pdf
```

Or into the active environment: `uv pip install ozaru`. It also installs with `pip`.
Python 3.10 or newer; wheels for Linux, macOS and Windows, so no Rust needed.

## Contributing

You need [Rust](https://rustup.rs/) and [uv](https://docs.astral.sh/uv/). Then run:

```bash
git clone https://github.com/Jair-dev57/ozaru.git
cd ozaru
uv run pytest
```

See the [contributing guide](https://jair-dev57.github.io/ozaru/contributing/).
Bug reports and ideas are welcome in the
[issue tracker](https://github.com/Jair-dev57/ozaru/issues); for security problems,
read [SECURITY.md](https://github.com/Jair-dev57/ozaru/blob/main/SECURITY.md).

## License

ozaru is released under the
[MIT License](https://github.com/Jair-dev57/ozaru/blob/main/LICENSE).
