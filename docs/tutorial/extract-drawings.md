# Extract drawings

`ozaru.extract_drawings` returns the vector graphics of a PDF: every path a page
fills or strokes, such as the rules of a table, the bars of a chart, a colored
background or a logo drawn with curves. Each one is a `Drawing` with its pieces,
its colors and its line.

The example first draws a red rectangle and a dashed blue line on the
[sample brochure](../assets/brochure.pdf){ download }, then reads them back.

## Read the drawings of a page

```python
--8<-- "docs_src/extract_drawings.py"
```

Output:

```text
--8<-- "docs_src/extract_drawings.out"
```

## What a drawing has

`kind` says how it was painted: `"f"` filled, `"s"` stroked and `"fs"` both. A
fill and then a stroke of the same path, with nothing painted between, come as
one drawing, as `B` makes them in the page.

`items` are its pieces, in order, each a tuple that starts with what it is:

| Item | What it is |
|------|------------|
| `("l", from, to)` | A straight line between two points |
| `("c", from, control1, control2, to)` | A cubic Bézier curve |
| `("re", (x0, y0, x1, y1))` | A rectangle with its sides along the page |

A path that is closed with `h` has its last line back to the start. A rectangle
turned by the page's matrix is four lines.

Points and boxes are measured as the box of a word is: in points from the top
left corner of the page, before the page is rotated. `bbox` is the box around
all the pieces.

The colors `fill` and `stroke` are `(red, green, blue)` from 0 to 1, and
`None` for what was not painted, or was painted with a pattern (a tiling or a
gradient): `fill_pattern` and `stroke_pattern` say so. `fill_opacity` and
`stroke_opacity` are the opacities of the graphics state. The line is
`width`, `line_cap`, `line_join`, `miter_limit`, `dashes` and `dash_phase`, in
points, scaled by the page's own scale, so they are the width and dashes you see.

`sequence` is the place of the drawing among everything the page painted, text
and images too, from 0, to tell what is over what.

## What is not a drawing

- Paths that only clip, or end with `n`.
- The shapes of text, including the glyphs of Type 3 fonts, which are text.
- Paths in hidden layers.
- Gradients painted with `sh`, and what tiling patterns and soft masks paint
  inside: a path that a pattern fills is a drawing with `fill_pattern`.
- Annotations, which are not part of the page's content.

## In a `Document`

`Document.drawings` and `Page.drawings` give the same lists, read once.

Next: [text as a tree](extract-dict.md).
