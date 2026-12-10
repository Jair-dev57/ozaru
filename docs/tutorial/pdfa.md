# Check PDF/A

**PDF/A** is the PDF for keeping: archives, courts and public offices ask for
it because a PDF/A file looks the same in any reader, decades later. It allows
only what doesn't depend on anything outside the file: fonts embedded, colours
tied to a profile, no scripts, no links to other files, metadata in XMP.

```python
import ozaru

report = ozaru.check_pdfa("contract.pdf")
print(report.summary())
```

```text
PDF/A-2b, says PDF/A-2b: doesn't comply (2 rules broken)
The font Helvetica isn't embedded (page 1, object 5) [font-not-embedded, 6.2.11.4.1]
DeviceRGB is used without an output intent of its kind or a default colour space (page 1) [device-colour, 6.2.4.3]
```

Nothing is changed in the file.

## Which PDF/A

PDF/A has parts and levels. The parts are 1 (on PDF 1.4), 2 (on PDF 1.7, with
transparency, layers, JPEG 2000 and PDF/A files attached) and 3 (as 2, with
files of any kind attached). The levels are **b** (the look is kept), **u**
(and all text maps to Unicode, so it can be searched and copied) and **a** (and
the file is tagged, for accessibility). Part 1 has no level u.

A PDF/A file says which one it meets in its XMP metadata (`pdfaid`), and
`check_pdfa` checks that one. To check another, give it:

```python
ozaru.check_pdfa("contract.pdf", "2u")       # also "PDF/A-2u"
```

A file that says nothing is checked as PDF/A-2b, the most common one, and
fails the rule `pdfa-identification`.

## The report

| Attribute | What it is |
|---|---|
| `standard` | The standard checked, such as `"PDF/A-2b"`. |
| `claimed` | The one the file says it meets, or `None`. |
| `compliant` | Whether it breaks none of the rules. |
| `failures` | Each rule broken, once, in the order found. |

Each failure has `rule` (a name such as `font-not-embedded`), `message`, `count`
(how many times), `page` (the first, from 1) and `object` (the first object
number), the last two `None` when it isn't on a page or object, and `clause`:
the clause of ISO 19005 the rule comes from, such as `6.2.11.4.1`. A rule has
one number in part 1 and another in parts 2 and 3 (`font-not-embedded` is 6.3.4
in part 1), and the clause is that of the part checked, as veraPDF gives it.

## The rules

| Rule | What it asks |
|---|---|
| `header`, `trailer-id`, `after-end`, `encrypted` | A `%PDF-1.n` header and a binary comment, a file identifier, nothing after the end, no encryption. |
| `object-header` | Each object as `N G obj` and `endobj`, each on a line of its own. |
| `external-stream`, `lzw`, `crypt-filter`, `stream-length`, `jpeg2000` | Data in the file, with the filters every reader has, of the length it says, between `stream` and `endstream` on lines of their own; no JPEG 2000 in part 1. |
| `limits` | Numbers, strings, names, arrays, nesting and objects within the sizes the part sets. |
| `device-colour`, `output-intent`, `icc-profile` | Colours tied to a profile: a PDF/A output intent of the right kind (RGB or CMYK) when device colours are used, readable profiles. Drawing without setting a colour draws in DeviceGray, so it counts too. |
| `transparency`, `blend-mode`, `transfer-function`, `halftone`, `rendering-intent` | No transparency in part 1, and from part 2 a colour space to blend in (`/Group /CS`) on pages with transparency when there is no output intent; standard blend modes, no transfer functions, standard rendering intents. |
| `undefined-operator`, `resources` | Only the operators PDF defines, even between `BX` and `EX`; from part 2, pages and forms that use resources have their own `/Resources`. |
| `image`, `opi`, `postscript`, `reference-xobject` | No interpolated images or alternates, no OPI, no PostScript, no pages of other files. |
| `font-not-embedded`, `font`, `font-unicode` | Every font that draws text is embedded (invisible text, as in scans with OCR, doesn't count), with encodings PDF/A allows; for levels u and a, every character shown maps to Unicode. |
| `annotation-type`, `annotation-print`, `annotation-appearance` | Annotations of the kinds allowed, set to print, with their appearance. |
| `action`, `additional-actions` | No JavaScript, launching, sound, movie or form-reset actions, no additional actions. |
| `need-appearances`, `xfa` | Form fields drawn in the file, no XFA. |
| `metadata`, `pdfa-identification`, `info-xmp` | XMP metadata that says the part and level, and in part 1 agrees with the document information. |
| `embedded-file` | No attachments in part 1, PDF/A attachments with `/F` and `/UF` in part 2, attachments that say what they are in part 3. |
| `optional-content`, `alternate-presentation`, `needs-rendering`, `permissions` | Layers only from part 2, with named configurations; no slide shows or other presentations. |
| `not-tagged`, `language`, `structure-type` | Level a: tagged, with the document's language, tags of standard types. |

## From the command line

```console
$ ozaru pdfa contract.pdf
PDF/A-2b, says PDF/A-2b: complies
$ ozaru pdfa scan.pdf --level 1b --json
```

The exit status is 1 if the file doesn't comply, so a script can check a
folder of files before archiving them.
