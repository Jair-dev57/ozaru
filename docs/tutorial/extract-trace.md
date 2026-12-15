# Text trace and selections

Three ways to look at the text of a page as something drawn, or as something a
person selects.

The example uses the [sample brochure](../assets/brochure.pdf){ download }.

```python
--8<-- "docs_src/extract_trace.py"
```

Output:

```text
--8<-- "docs_src/extract_trace.out"
```

## The trace of the text

`ozaru.extract_trace(path)` gives, for each page, `spans`: every string the page
shows, **in the order it was painted** and with how:

| Key | What it is |
|-----|------------|
| `seqno` | Its place among everything the page painted (paths, text and images), from 0. The same count as `Drawing.sequence`, so you can tell if text is over or under a drawing |
| `type` | `"fill"`, `"stroke"`, `"fill_stroke"`, `"invisible"` (the text of a scanned page under its image), or `"fill_clip"`, `"stroke_clip"`, `"fill_stroke_clip"` and `"clip"` |
| `font`, `size`, `flags` | As in `extract_dict` |
| `color` | `(red, green, blue)` from 0 to 1: the fill color, or the stroke color of text that is only stroked |
| `opacity` | From 0 to 1 |
| `linewidth` | The width of the outline of stroked text, in points. 0 if it isn't stroked |
| `dir`, `wmode` | The direction it runs in and 1 if it is vertical |
| `ascender`, `descender`, `bbox` | As in `extract_dict` |
| `chars` | One tuple `(text, code, origin, bbox)` for each glyph: its text, its character code in the string, where it sits and its box |

Glyphs that follow each other in the same text object (`BT` to `ET`) with the
same font, size, mode, colors and direction are one span, however the PDF cuts
the string. Text of hidden layers is left out.

Use it to find text that is not visible (`"invisible"`), to know what is over what, or
to read the codes a font uses.

## The text inside a rectangle

`ozaru.extract_text_in(path, page, rect)` gives the text whose characters have their
center inside `rect = (x0, y0, x1, y1)`, in points from the top left corner of the
page, as the box of a word is. The corners can come in any order. A line of the page
is a line of the result.

## The text between two points

`ozaru.extract_text_between(path, page, start, end)` gives what selecting with a
mouse from `start` to `end` would give: from the character nearest the first point to
the one nearest the second, both included, in reading order, across lines and
columns. The points can come in either order.

In a `Document`, `page.text_in(rect)` and `page.text_between(start, end)` do the same,
reading the document once.

Next: [count pages](count-pages.md).
