# Check that a PDF is sound

`ozaru.validate` reads all of a PDF, as a reader would, and reports what is wrong with it. Nothing is changed.

```python
import ozaru

report = ozaru.validate("invoice.pdf")
print(report.ok)          # False: there are errors
print(report.summary())
```

```
PDF 1.4, 3 pages: not valid (2 errors, 0 warnings)
error: object 6 can't be read: invalid number at byte 782 [UnreadableObject]
error: page 3 can't be read (page 3, object 6) [DamagedPage]
```

It reads:

- the cross-reference data and every object in it, and the data of every stream, with every filter;
- references to objects that aren't in the file (read as null);
- the content of every page, with its fonts, images and forms;
- every image, JPEG included, decoded to the end; JBIG2 and fax pictures too;
- every font, and the program embedded in it (TrueType, OpenType, CFF, Type 1);
- the linearization dictionary, if the file says it is linearized for fast web view.

Each problem is an **error**, something a reader loses or may fail on (a table rebuilt by scanning the file, data
that can't be decoded, a page, image or font that can't be read), or a **warning**, something outside the standard
that readers work around without loss (a wrong stream length, a missing `endobj`, a reference to an object that
isn't there). `report.ok` is true when there are no errors.

```python
for issue in report.errors:
    print(issue.code, issue.page, issue.object, issue.offset)
    # DamagedPage 3 6 None
```

Every issue has a `severity`, a `code` (such as `XrefRebuilt` or `DamagedImage`), a `message`, and where it is:
the `page` (from 1), the `object` and the `offset` in bytes, when known. The report also tells the `version`, the
number of `pages` and `objects`, and whether the file is `encrypted` and `linearized`.

A file that can't be opened as a PDF at all gives a report with one error, `CannotOpen`, instead of an exception; a
protected one needs its `password=`.

From the terminal, with an exit status of 1 when there are errors, for scripts and CI:

```
uvx ozaru validate invoice.pdf
uvx ozaru validate invoice.pdf --json
```

## Against qpdf

qpdf's `--check` reads the structure and the streams with their filters, not images, fonts or page content: on
the 83 files of the tests and of the engine's corpus they agree on 75. Of the other 8, one has a JBIG2 picture
that can't be decoded, which only `validate` reads, and 7 are linearized with hint tables qpdf finds wrong, which
`validate` doesn't read (only the linearization dictionary). qpdf is faster: 0.1 s against 1 to 3 s on catalogs of
17 to 30 MB of photographs, which `validate` decodes one by one.

Next: [compare two PDFs](compare-pdfs.md).
