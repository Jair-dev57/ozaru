# Text as a tree, JSON, HTML and XML

`ozaru.extract_dict` gives the text of a PDF as a tree: each page has blocks, each
block has lines, each line has spans (a piece with one font, size and color), and
each span can have its characters. Every level has its box and its **quad**, the
four corners of the box turned as the text is, so rotated text keeps its angle.

The examples use the [sample brochure](../assets/brochure.pdf){ download }.

## The tree

```python
--8<-- "docs_src/extract_dict.py"
```

Output:

```text
--8<-- "docs_src/extract_dict.out"
```

| Level | Keys |
|-------|------|
| page | `page` (from 1), `width`, `height`, `blocks` |
| block | `number`, `type` (0: text), `bbox`, `lines` |
| line | `wmode` (1 if vertical), `dir`, `bbox`, `quad`, `spans` |
| span | `text`, `font`, `size`, `flags`, `color`, `ascender`, `descender`, `origin`, `bbox`, `quad` and, with `chars=True`, `chars` |
| character | `c`, `origin`, `bbox`, `quad` |

- Points and boxes are measured as the box of a word is: in points from the top
  left corner of the page, before the page is rotated. `origin` is where the
  text sits on its baseline. A `quad` is `(upper left, upper right, lower left,
  lower right)`.
- `dir` is the direction the line runs in, as a unit vector with `y` growing
  downwards: `(1, 0)` for ordinary text, `(0, 1)` for text that runs down.
- `color` is an integer `0xRRGGBB`.
- `flags` has the bits PyMuPDF uses: 2 italic, 4 serif, 8 monospaced and 16
  bold. They come from the name of the font, as `bold` and `italic` do in a
  `Span`; superscript (1) is never set.
- A space the text needs where the page has none, between two words painted
  apart, is a character of no width, so the characters of a span always
  make up its `text`.
- `pages=[1, 3]` reads only those pages, counted from 1.

## JSON

`ozaru.extract_json` is the same tree as JSON: `extract_json(path, chars=True,
indent=2)`.

## HTML

`ozaru.extract_html` gives a `div` for each page, as large as the page, with a
`p` for each line placed where it is and a `span` for each piece, with its font
family, size, color, bold and italic. Turned lines are turned with CSS. It is for
looking at the page in a browser, not for reflowing text: the lines are where the
PDF has them, and the browser's fonts won't have the same widths.

## XML

`ozaru.extract_xml` gives `<page>`, `<block>`, `<line>`, `<font>` (a span) and a
`<char>` for each character, with its quad:

```xml
<char quad="219.6 83.1 230.6 83.1 219.6 99.7 230.6 99.7" x="219.6" y="96" c="F"/>
```

## How it compares with PyMuPDF

The same characters, at the same origins, and for fonts that are embedded the
same boxes. For the 14 standard fonts the boxes have the same width and the
height of the font's ascent and descent in ozaru's own metrics, which differs a
little from MuPDF's. Lines and spans are grouped by ozaru's own rules, so the
counts can differ: ozaru often keeps in one line what MuPDF cuts in several.

Next: [text trace and selections](extract-trace.md).
