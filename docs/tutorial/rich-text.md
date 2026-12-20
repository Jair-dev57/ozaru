# Text with several styles

`ozaru.RichText` is a [text in a box](text-area.md) whose pieces can differ: some words in **bold**, a
red one, a bigger one, another font. The lines break over all of them, as one text.

```python
--8<-- "docs_src/rich_text.py"
```

```text
--8<-- "docs_src/rich_text.out"
```

## The runs

`runs` is a list of `ozaru.Run` and plain strings (a string is a run with no change). A `Run` has its `text`
and, to change just that piece: `bold`, `italic`, `color`, `size` and `font`. What a run leaves as `None`
comes from the `RichText`: its `font`, `size` and `color`.

- `bold` and `italic` pick the standard font of the same family: `Helvetica`, `Times` or `Courier`
  (`Times-Roman` with `bold=True` is `Times-Bold`). A run can say `bold=False` to undo the bold of a
  `RichText` set in a bold font. For a TrueType file there is no such change: give the run its own `font`,
  the file of the bold one.
- `size` and `color` are the size and color of that piece. A line is as tall as its biggest piece, and
  `line_height` multiplies that size; the line under a big piece never touches it.
- A word can change style inside (`un`**`believ`**`able`) and stays whole when the line breaks.

## Marks

For text you write by hand, give one string: `**bold**` and `*italic*` (`***both***`) set the runs for you.
Write `\*` for an asterisk; a mark that is never closed is kept as written. `ozaru.markup(text)` returns the
runs, so you can add colors or sizes to some of them and pass the list on.

## What it shares with `TextArea`

`align` (with `"justify"`), `valign`, `line_height`, `opacity`, `overflow` (`"error"` or `"clip"`), `kerning`
and `ligatures` work as they do there, and a word wider than the box breaks between its letters.

`fit=True` shrinks **every** size by the same factor, just enough to fit, down to `min_size` for the base
`size` (so a piece twice as big stays twice as big). A text that already fits keeps its sizes.

## Things to know

- Each word is drawn on its own, so kerning and ligatures don't act across a change of style.
- The runs of a line each get their own color, so a text with many runs makes a bigger file than the same
  text in one style. It still extracts as the letters written.
- It has no lists, tables, links or images inside the text, and no first-line indent or tab stops.
