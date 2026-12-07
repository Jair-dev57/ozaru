# Lines, headings and regions

`extract_text` gives you the words; these three give you the **shape** of a page: what is a title, what is a
paragraph, where a table or a picture sits, and in which font and size each line is written.

```python
import ozaru

for heading in ozaru.extract_headings("report.pdf"):
    print("  " * (heading.level - 1) + heading.text, f"(page {heading.page})")
```

The result is an outline of the document, from its text alone:

```text
Quarterly report (page 1)
  Sales (page 1)
  Costs (page 2)
```

## Headings

A heading is a short piece of text that looks like one:

- **Larger than the body text** of the whole document: the sizes of short blocks more than 12 % over the body
  size, up to six, are levels 1 to 6 (the largest is level 1). This is the same rule `to_markdown` uses for `#`.
- **In bold at the size of the text**, such as a title before a paragraph in the same font size. It is one level
  under the headings of larger text. A document that is mostly in bold has none of these.

Lists and sentences that end with a period are not headings. A title with its number, such as `1. Introduction`,
is a heading when it is larger than the body text; at the size of the text it is an item of a list. Each `Heading`
has `page`, `level`, `text`, `size` and a box.

## Lines

```python
for line in ozaru.extract_lines("report.pdf"):
    if line.bold:
        print(line.page, line.font, line.size, line.text)
```

A `TextLine` has the `text` of the line, its `size` (its largest character), the `font` of its first piece of text
as the PDF names it (`ABCDEF+Arial-BoldMT`), `bold` and `italic` (true when all its text is), the number of its
`block` on the page, and a box.

## Regions

```python
for region in ozaru.extract_regions("report.pdf"):
    print(region.page, region.kind, region.bbox)
```

A `Region` is a part of the page that stands on its own, from the top down: `kind` is `"heading"` (with its
`level`), `"paragraph"`, `"list"`, `"table"` or `"image"`. A paragraph has its lines joined (a word cut by a
hyphen at the end of a line is put back together), a list has an item on each line without its marker, and a
table has its text as Markdown. The text inside a table is not repeated as paragraphs.

The boxes are in points from the top left of the page, so with `ozaru.render_page("report.pdf", region.page - 1,
scale=2)` a region is at `region.x0 * 2`, `region.y0 * 2` in the picture.

## On a document or a page

`ozaru.open(path)` has `lines`, `headings` and `regions`, and each `Page` has the ones of its page; what is read is
kept. From the terminal: `uvx ozaru headings report.pdf`, `lines` and `regions` (`--json` for JSON).

## What it does not do

It reads structure from how the page looks, not from the tags of a tagged PDF; a title the author made the same
size and font as the text is a paragraph. Text in images (a scanned page) is not read: that is OCR.

Next: [read page by page](read-page-by-page.md).
