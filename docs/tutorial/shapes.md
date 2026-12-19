# Shapes: paths of lines and curves

`ozaru.Rect`, `Ellipse`, `Line` and `Polygon` draw one figure each. `ozaru.Shape` builds any path: lines,
curves, arcs, circles, rounded rectangles and several figures at once, painted as one piece. It is an
item for [`ozaru.draw`](draw-on-pages.md), so positions are in points **from the top left corner of the page**.

```python
--8<-- "docs_src/shape.py"
```

```text
--8<-- "docs_src/shape.out"
```

The first shape is a card (a rectangle with round corners) with a round hole: both figures are in one
path, and `even_odd=True` fills the parts that are inside an odd number of outlines, so the circle
inside the card is left empty. The boxes printed are those that `extract_drawings` finds in the saved file.

## The parts

Every method returns the shape, so they chain.

| Method | Adds |
|---|---|
| `move_to(x, y)` | Starts a new figure at that point. |
| `line_to(x, y)` | A straight line from the current point. |
| `curve_to(x1, y1, x2, y2, x, y)` | A cubic Bézier curve with two control points. |
| `quad_to(x1, y1, x, y)` | A quadratic Bézier curve with one control point. |
| `arc(cx, cy, radius, start, sweep, ry=None)` | An arc of a circle (or an ellipse, with `ry`). |
| `close()` | A line back to where the figure began. |
| `polygon(points, closed=True)` | A figure through the points. |
| `rect(x0, y0, x1, y1)` | A rectangle. |
| `rounded_rect(x0, y0, x1, y1, radius)` | A rectangle with round corners. |
| `circle(cx, cy, radius)`, `ellipse(x0, y0, x1, y1)` | A circle or an ellipse. |

Angles are in degrees, **counterclockwise as seen on the page**, with 0 pointing right. A positive
`sweep` goes counterclockwise and a negative one clockwise: `arc(300, 300, 50, 0, 90)` goes from the
right of the circle to its top. An arc that starts away from the current point is joined to it with a
line, and one on an empty path begins a figure. Circles and arcs are drawn with Bézier curves, one for
each quarter turn.

## Painting

`fill` and `stroke` take a color (`None` for none, but not both), as for `Rect`. `width`, `dash` and
`opacity` work as they do there, and `cap` (`"butt"`, `"round"`, `"square"`), `join` (`"miter"`,
`"round"`, `"bevel"`) and `miter_limit` shape the ends and corners of the stroke. The shape keeps what
it is given, so you can change `shape.fill` or `shape.even_odd` before drawing it.

## Compared with PyMuPDF

PyMuPDF's `Shape` draws a figure with each `draw_*` call and paints it with `finish()`. Here the
painting is set on the shape, which is one path of any number of figures; the result is read back by
`extract_drawings` with the same box and the same kinds of items (`l`, `c`) as `get_drawings` gives.
