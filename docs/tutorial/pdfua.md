# Check PDF/UA

**PDF/UA** (ISO 14289-1) is the PDF that everyone can read, with a screen
reader too. Accessibility laws, such as the European Accessibility Act and
Section 508 in the United States, point to it. A PDF/UA file is tagged: its
headings, paragraphs, tables, lists and figures are marked as such, in reading
order, and everything else on the page (page numbers, decoration) is marked as
an artifact, to be skipped.

```python
import ozaru

report = ozaru.check_pdfua("report.pdf")
print(report.summary())
```

```text
PDF/UA-1, says PDF/UA-1: doesn't comply (2 rules broken)
A figure has no alternate description (/Alt) or actual text (object 24) [figure-alt, 7.3]
A page with annotations doesn't move between them in the order of the tags (/Tabs /S) (page 1) [tab-order, 7.18.3]
```

Nothing is changed in the file. The report is the same `ConformanceReport` as
[`check_pdfa`](pdfa.md)'s, and each failure gives its clause of ISO 14289-1.
To see the tags themselves, use [`ozaru.tags`](tags.md); to add a missing
description or language, [`ozaru.set_tags`](tags.md).

## The rules

| Rule | What it asks |
|---|---|
| `pdfua-identification`, `metadata`, `title`, `display-title` | XMP metadata that says PDF/UA-1 (`pdfuaid:part`) and has a title, and viewers asked to show the title (`/DisplayDocTitle`). |
| `not-tagged`, `structure-tree`, `suspects`, `structure-parent` | A structure tree, `/MarkInfo /Marked true`, no `/Suspects`, each element naming its parent. |
| `untagged-content`, `artifact-in-tags`, `tags-in-artifact` | All that is drawn is either in the tags or an artifact, never both. |
| `structure-type`, `role-map` | Tags of the standard types of PDF 1.7, or mapped to them; no standard type mapped again, no circles. |
| `language` | The language of every text known (`/Lang` of the catalog, an element or the marked content), and written as a language tag such as `es-CO`. |
| `headings` | Either `H` or `H1` to `H6`; `H1` first, no level skipped; one `H` per element. |
| `table-structure`, `table-regular`, `table-headers` | Tables made of rows and cells, every row as wide, and every data cell with a header (a `TH` with `/Scope`, or `/Headers`). |
| `list-structure`, `toc-structure` | Lists made of items with a label and a body; tables of contents made of items. |
| `figure-alt`, `formula-alt` | Figures and formulas described (`/Alt`) or replaced (`/ActualText`). |
| `note-id` | Notes with an `/ID` of their own. |
| `annotation-tag`, `annotation-alt`, `link`, `form-field`, `tab-order`, `annotation-type`, `printer-mark`, `media` | Annotations in an `Annot`, `Link` or `Form` tag and described, form fields named (`/TU`), the tab order of the tags, no TrapNet, printer marks left out, media clips with a type and a description. |
| `font-not-embedded`, `font`, `font-unicode` | As in PDF/A-2u: fonts embedded, with the encodings and maps PDF allows, every character shown mapped to Unicode. |
| `optional-content`, `embedded-file`, `xfa`, `permissions`, `reference-xobject`, `header` | Named layer configurations, attachments with `/F` and `/UF`, no dynamic XFA, protection that lets assistive technology read, no pages of other files. |

Some of PDF/UA can't be checked by a program: that a figure's description is
right, that the reading order makes sense, that a heading is really a heading.
`check_pdfua` checks what the file says (the part known as the Matterhorn
Protocol's machine checks); a person checks the rest.

## From the command line

```console
$ ozaru pdfua report.pdf
PDF/UA-1, says PDF/UA-1: complies
$ ozaru pdfua report.pdf --json
```

The exit status is 1 if the file doesn't comply.
