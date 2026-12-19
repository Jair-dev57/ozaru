# Text in a box

`ozaru.TextArea` writes a text inside a rectangle: it breaks the lines to fit the width, aligns them,
and tells you if the text doesn't fit. It is an item for [`ozaru.draw`](draw-on-pages.md), so the
positions are in points **from the top left corner of the page**.

```python
--8<-- "docs_src/text_area.py"
```

The first paragraph breaks after "fits" and "be", and its lines reach both sides (from 72 to 272)
because of `align="justify"`; the last line of each paragraph stays at the left:

```text
--8<-- "docs_src/text_area.out"
```

## Alignment and place

| Argument | Values | What it does |
|---|---|---|
| `align` | `"left"`, `"center"`, `"right"`, `"justify"` | Where each line sits between the sides. `"justify"` widens the gaps between words; the last line of each paragraph stays at the left. |
| `valign` | `"top"`, `"middle"`, `"bottom"` | Where the block of lines sits in the box. |
| `line_height` | a number, `1.2` | The distance between baselines, as a multiple of `size`. |

A new line in the text starts a paragraph, an empty line stays empty, a run of spaces counts as one,
and a word wider than the box breaks between its letters.

## When it doesn't fit

By default a text that needs more lines than the box has room for is an error, and nothing is drawn:

```python
ozaru.draw("in.pdf", "out.pdf", [ozaru.TextArea(1, 72, 72, 160, 90, long_text)])
# ValueError: The text doesn't fit the box: it takes 7 lines and the box has room for 1 ...
```

Make the box bigger, the size smaller, or give `overflow="clip"` to draw the lines that fit and
leave the rest out.

## Fit the text to the box

`measure_text` says how a text breaks, without drawing it: the lines, the width of the widest and the
height they take. With `fit=True`, `TextArea` takes `size` as the biggest to use and shrinks it, down to
`min_size` (4 by default), until the text fits:

```python
--8<-- "docs_src/text_fit.py"
```

```text
--8<-- "docs_src/text_fit.out"
```

If the text doesn't fit even at `min_size`, `overflow` says what happens, as before. A text that
already fits keeps its `size`: `fit` never makes it bigger.

## Fonts

The fonts are those of `ozaru.Text`: the standard 14 or the path of a TrueType file, which is
embedded with only the glyphs used. `ozaru.text_width` measures a text in them, and
`ozaru.measure_text` a text in a box.

## Compared with PyMuPDF

On the same text and box, the lines break at the same words as `insert_textbox`, and each line starts
and ends at the same place, to a tenth of a point, for the four alignments. PyMuPDF puts the lines
about 1.47 times the size apart and `TextArea` 1.2 by default; give `line_height=1.47` for the same.
Unlike `insert_textbox`, which returns a negative number when the text doesn't fit, `TextArea` raises an
error you can read.

`TextArea` writes into the page itself. To add a comment box that stays an annotation and can be
edited in a viewer, use `ozaru.TextBox` of [Mark text and add notes](mark-text.md).
