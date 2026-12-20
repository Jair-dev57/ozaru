# Replace text in place

`ozaru.replace_text` changes a text of a PDF for another one. The old letters are **taken out of the file**
(as [redaction](redact.md) does, so nobody can find them again), and the new text is written where the old
one began.

```python
--8<-- "docs_src/replace_text.py"
```

```text
--8<-- "docs_src/replace_text.out"
```

## What the new text looks like

By default it takes everything from the first letter of the old text:

- the **size** and the **color**;
- the **baseline and angle**: text that is turned is replaced turned;
- a **font that looks like the old one**: Helvetica, Times or Courier, with bold and italic as the old text
  had them. The font of the old text isn't reused (the PDF often has only the letters it used), so a text
  in Garamond comes back in Times.

Give `font`, `size` or `color` to choose them. `font` is anything `Text` accepts: a standard font, `"japan"`
and the other Asian names, or the path of a TrueType file. That is how to write letters Helvetica doesn't
have; with a standard font, a letter it lacks is a `ValueError` and nothing is saved.

If the new text is wider than the line the old text had, it is made smaller so it ends where the old one
ended. Use `shrink=False` to keep its size.

## Things to know

- A match over several lines is replaced on the first one; the other lines are emptied.
- The new text is a new piece of the page, painted last. A reader that extracts text by painting order
  shows it **after the rest of its line**, not in the middle of it.
- Text of hidden layers is taken out too, but only visible text is written again.
- It leaves the rest of the PDF alone (it is a redaction without a box): the same limits as `redact`
  apply for what it doesn't reach: bookmarks, form fields, metadata.

## A label over a redaction

`Redaction` takes a `text`, which is written in the middle of the box once the content under it is gone:

```python
ozaru.redact("in.pdf", "out.pdf", [ozaru.Redaction(1, box, "black", text="HIDDEN")])
```

The label is white over a dark fill and black over a light one, uses `Helvetica-Bold` and the biggest size
up to 12 points that fits the box (change them with `color`, `font` and `size`). It shrinks to fit.

## How a search says how the text is written

A `Match` of `ozaru.search` also has `origin` and `line_end` (where the first line starts and ends along its
baseline), `size`, `font`, `bold`, `italic`, `serif`, `monospaced` and `color` of its first letter. That is
what `replace_text` uses, and what you need to write on top of a found text yourself.
