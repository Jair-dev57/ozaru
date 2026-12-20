"""What `ozaru.draw` draws: text, lines and shapes on a page.

Positions are in points, measured from the top left corner of the visible area
of the page, as the boxes of words are. Colors are `(red, green, blue)` with
each from 0 to 255, or `"#rrggbb"`, `"#rgb"` or a name such as `"red"`.
"""

from __future__ import annotations

import math
import os
from dataclasses import dataclass
from typing import Any, NamedTuple, Sequence, Union

Color = Union[tuple[int, int, int], str]

_NAMES = {
    "black": (0, 0, 0),
    "white": (255, 255, 255),
    "red": (255, 0, 0),
    "green": (0, 128, 0),
    "blue": (0, 0, 255),
    "yellow": (255, 255, 0),
    "orange": (255, 165, 0),
    "purple": (128, 0, 128),
    "gray": (128, 128, 128),
    "grey": (128, 128, 128),
    "lightgray": (211, 211, 211),
    "lightgrey": (211, 211, 211),
    "darkgray": (64, 64, 64),
    "darkgrey": (64, 64, 64),
}


def _color(value: Any, what: str = "color") -> tuple[int, int, int] | None:
    if value is None:
        return None
    if isinstance(value, str):
        text = value.strip().lower()
        if text in _NAMES:
            return _NAMES[text]
        if text.startswith("#"):
            digits = text[1:]
            if len(digits) == 3:
                digits = "".join(c * 2 for c in digits)
            if len(digits) == 6:
                try:
                    return (int(digits[0:2], 16), int(digits[2:4], 16), int(digits[4:6], 16))
                except ValueError:
                    pass
        raise ValueError(f"{what} {value!r} is not a color: use (r, g, b), '#rrggbb' or a name")
    try:
        red, green, blue = value
    except (TypeError, ValueError):
        raise ValueError(f"{what} must be (red, green, blue) or a color name, not {value!r}") from None
    channels = (red, green, blue)
    if not all(isinstance(c, (int, float)) and not isinstance(c, bool) and 0 <= c <= 255 for c in channels):
        raise ValueError(f"The parts of {what} must be numbers from 0 to 255, not {value!r}")
    return (round(red), round(green), round(blue))


def _opacity(value: float) -> float:
    if not isinstance(value, (int, float)) or isinstance(value, bool) or not 0 <= value <= 1:
        raise ValueError(f"opacity must be a number from 0 to 1, not {value!r}")
    return float(value)


def _positive(value: float, what: str) -> float:
    if not isinstance(value, (int, float)) or isinstance(value, bool) or not value > 0:
        raise ValueError(f"{what} must be a positive number, not {value!r}")
    return float(value)


def _number(value: float, what: str) -> float:
    if not isinstance(value, (int, float)) or isinstance(value, bool):
        raise TypeError(f"{what} must be a number, not {value!r}")
    return float(value)


def _page(value: int) -> int:
    if not isinstance(value, int) or isinstance(value, bool) or value < 1:
        raise ValueError(f"page must be a whole number from 1, not {value!r}")
    return value


@dataclass(frozen=True)
class Text:
    """Text in a standard font: Helvetica, Times-Roman or Courier, each with
    `-Bold`, `-Italic` or `-BoldItalic` (`Times-Bold`, `Courier-Oblique`...),
    Symbol or ZapfDingbats. The characters are those of Western Europe.

    `font` can also be the path of a TrueType file (`.ttf`), for any alphabet
    the font has. The PDF gets only the glyphs the text uses (a subset of the
    font), so it stays small, and the text can still be selected and extracted.
    The font's license must allow embedding.

    `kerning=True` closes or opens the space between the pairs of letters a TrueType
    font says to (such as `AV` or `To`), and `ligatures=True` draws the letters it has
    a ligature for as one glyph (`fi`, `fl`, `ffi`); the text still extracts as the
    letters. They only act on fonts of a file that have them, and change the width of
    the text, which `text_width` also gives with the same options.

    `(x, y)` is where the baseline starts, or where its middle (`align="center"`)
    or end (`align="right"`) is; with `valign="middle"`, the middle of the
    letters is at `y`. `rotation` turns it counterclockwise around `(x, y)`.
    """

    page: int
    x: float
    y: float
    text: str
    font: str | os.PathLike[str] = "Helvetica"
    size: float = 12.0
    color: Color = (0, 0, 0)
    opacity: float = 1.0
    rotation: float = 0.0
    align: str = "left"
    valign: str = "baseline"
    kerning: bool = False
    ligatures: bool = False

    def _op(self) -> dict[str, Any]:
        if self.align not in ("left", "center", "right"):
            raise ValueError(f"align must be 'left', 'center' or 'right', not {self.align!r}")
        if self.valign not in ("baseline", "middle"):
            raise ValueError(f"valign must be 'baseline' or 'middle', not {self.valign!r}")
        if not isinstance(self.text, str):
            raise TypeError(f"text must be a string, not {self.text!r}")
        return {
            "kind": "text",
            "page": _page(self.page),
            "x": _number(self.x, "x"),
            "y": _number(self.y, "y"),
            "text": self.text,
            "font": os.fspath(self.font),
            "size": _positive(self.size, "size"),
            "color": _color(self.color),
            "opacity": _opacity(self.opacity),
            "rotation": _number(self.rotation, "rotation"),
            "align": self.align,
            "valign": self.valign,
            "kerning": bool(self.kerning),
            "ligatures": bool(self.ligatures),
        }


@dataclass(frozen=True)
class TextArea:
    """Text that fills a rectangle with corners `(x0, y0)` and `(x1, y1)`: the lines
    break at spaces to fit the width, a new line in `text` starts a paragraph, and
    a word wider than the box breaks between its letters. A run of spaces counts
    as one.

    `align` is `"left"`, `"center"`, `"right"` or `"justify"` (both sides; the
    last line of each paragraph stays at the left). `valign` is `"top"`,
    `"middle"` or `"bottom"`, where the lines sit in the box. `line_height` is the
    distance between baselines, as a multiple of `size`. `font`, `size`, `color`
    and `opacity` are as for `Text`.

    `kerning` and `ligatures` are as for `Text`, and count in where the lines break.

    With `fit=True`, `size` is the biggest size to use: the text is drawn at the
    biggest size from `size` down to `min_size` (4 by default) at which it fits.

    If the text needs more lines than the box has room for, `overflow="error"`
    (the default) raises `ValueError` and draws nothing, and `overflow="clip"`
    draws the lines that fit.
    """

    page: int
    x0: float
    y0: float
    x1: float
    y1: float
    text: str
    font: str | os.PathLike[str] = "Helvetica"
    size: float = 12.0
    color: Color = (0, 0, 0)
    opacity: float = 1.0
    align: str = "left"
    valign: str = "top"
    line_height: float = 1.2
    overflow: str = "error"
    fit: bool = False
    min_size: float = 4.0
    kerning: bool = False
    ligatures: bool = False

    def _op(self) -> dict[str, Any]:
        if self.align not in ("left", "center", "right", "justify"):
            raise ValueError(
                f"align must be 'left', 'center', 'right' or 'justify', not {self.align!r}"
            )
        if self.valign not in ("top", "middle", "bottom"):
            raise ValueError(f"valign must be 'top', 'middle' or 'bottom', not {self.valign!r}")
        if self.overflow not in ("error", "clip"):
            raise ValueError(f"overflow must be 'error' or 'clip', not {self.overflow!r}")
        if not isinstance(self.text, str):
            raise TypeError(f"text must be a string, not {self.text!r}")
        return {
            "kind": "textbox",
            "page": _page(self.page),
            "box": tuple(_number(v, "a corner") for v in (self.x0, self.y0, self.x1, self.y1)),
            "text": self.text,
            "font": os.fspath(self.font),
            "size": _positive(self.size, "size"),
            "color": _color(self.color),
            "opacity": _opacity(self.opacity),
            "align": self.align,
            "valign": self.valign,
            "line_height": _positive(self.line_height, "line_height"),
            "overflow": self.overflow,
            "fit_min": _positive(self.min_size, "min_size") if self.fit else None,
            "kerning": bool(self.kerning),
            "ligatures": bool(self.ligatures),
        }


@dataclass(frozen=True)
class Run:
    """A piece of a `RichText`. Whatever is `None` is taken from the `RichText`
    (`bold` and `italic` from its font), and what is given changes just this piece."""

    text: str
    bold: bool | None = None
    italic: bool | None = None
    color: Color | None = None
    size: float | None = None
    font: str | os.PathLike[str] | None = None


_FAMILIES = {
    "helvetica": ("Helvetica", ("", "-Bold", "-Oblique", "-BoldOblique")),
    "arial": ("Helvetica", ("", "-Bold", "-Oblique", "-BoldOblique")),
    "times": ("Times", ("-Roman", "-Bold", "-Italic", "-BoldItalic")),
    "courier": ("Courier", ("", "-Bold", "-Oblique", "-BoldOblique")),
}


def _styled_font(font: str, bold: bool | None, italic: bool | None) -> str:
    """The standard font like `font` with bold and italic as asked (`None`: as
    `font` has them)."""
    if bold is None and italic is None:
        return font
    lower = font.lower()
    family = next((key for key in _FAMILIES if lower.startswith(key)), None)
    if family is None:
        raise ValueError(
            f"bold and italic need a standard font (Helvetica, Times or Courier), not {font!r}: "
            "give that run its own font"
        )
    name, styles = _FAMILIES[family]
    is_bold = "bold" in lower if bold is None else bold
    is_italic = ("italic" in lower or "oblique" in lower) if italic is None else italic
    return name + styles[int(is_bold) + 2 * int(is_italic)]


def markup(text: str) -> list[Run]:
    """Runs from text with `**bold**` and `*italic*` (and `***both***`). A `\\*` is an
    asterisk. A mark that is never closed is kept as the text it is."""
    runs: list[Run] = []
    bold = italic = False
    plain = ""
    i = 0

    def flush() -> None:
        nonlocal plain
        if plain:
            runs.append(Run(plain, bold=bold or None, italic=italic or None))
            plain = ""

    while i < len(text):
        if text[i] == "\\" and text[i + 1 : i + 2] == "*":
            plain += "*"
            i += 2
        elif text.startswith("**", i):
            flush()
            bold = not bold
            i += 2
        elif text[i] == "*":
            flush()
            italic = not italic
            i += 1
        else:
            plain += text[i]
            i += 1
    flush()
    if bold or italic:
        # Something was never closed: the text with its marks as written.
        return [Run(text)]
    return runs


@dataclass(frozen=True)
class RichText:
    """Text in a box with changes of style inside: `runs` is a list of `Run`
    and plain strings (a string is a run with no changes), or one string with
    `**bold**` and `*italic*` marks.

    It breaks into lines as `TextArea` does, over all the runs, and a word can
    change style inside. `font`, `size` and `color` are those of the text that
    no `Run` changes; `fit` shrinks every size by the same factor, until the
    base `size` is `min_size`. A line is as tall as its biggest piece, and
    `line_height` multiplies that size. `kerning` and `ligatures` are as for `Text`.
    """

    page: int
    x0: float
    y0: float
    x1: float
    y1: float
    runs: Sequence[Run | str] | str
    font: str | os.PathLike[str] = "Helvetica"
    size: float = 12.0
    color: Color = (0, 0, 0)
    opacity: float = 1.0
    align: str = "left"
    valign: str = "top"
    line_height: float = 1.2
    overflow: str = "error"
    fit: bool = False
    min_size: float = 4.0
    kerning: bool = False
    ligatures: bool = False

    def _op(self) -> dict[str, Any]:
        if self.align not in ("left", "center", "right", "justify"):
            raise ValueError(
                f"align must be 'left', 'center', 'right' or 'justify', not {self.align!r}"
            )
        if self.valign not in ("top", "middle", "bottom"):
            raise ValueError(f"valign must be 'top', 'middle' or 'bottom', not {self.valign!r}")
        if self.overflow not in ("error", "clip"):
            raise ValueError(f"overflow must be 'error' or 'clip', not {self.overflow!r}")
        runs = markup(self.runs) if isinstance(self.runs, str) else list(self.runs)
        base_font = os.fspath(self.font)
        base_size = _positive(self.size, "size")
        base_color = _color(self.color)
        styles: list[tuple[str, float, tuple[int, int, int], bool, bool]] = []
        pieces: list[tuple[str, int]] = []
        for run in runs:
            if isinstance(run, str):
                run = Run(run)
            if not isinstance(run, Run):
                raise TypeError(f"runs are Run objects or strings, not {run!r}")
            if not isinstance(run.text, str):
                raise TypeError(f"the text of a run must be a string, not {run.text!r}")
            font = os.fspath(run.font) if run.font is not None else base_font
            if run.font is None or run.bold is not None or run.italic is not None:
                font = _styled_font(font, run.bold, run.italic)
            style = (
                font,
                _positive(run.size if run.size is not None else base_size, "size"),
                _color(run.color if run.color is not None else base_color) or (0, 0, 0),
                bool(self.kerning),
                bool(self.ligatures),
            )
            if style not in styles:
                styles.append(style)
            pieces.append((run.text, styles.index(style)))
        if not styles:
            styles.append((base_font, base_size, base_color or (0, 0, 0), False, False))
        return {
            "kind": "richtext",
            "page": _page(self.page),
            "box": tuple(_number(v, "a corner") for v in (self.x0, self.y0, self.x1, self.y1)),
            "runs": pieces,
            "styles": styles,
            "opacity": _opacity(self.opacity),
            "align": self.align,
            "valign": self.valign,
            "line_height": _positive(self.line_height, "line_height"),
            "overflow": self.overflow,
            "fit_min": (
                min(1.0, _positive(self.min_size, "min_size") / base_size) if self.fit else None
            ),
        }


class Shape:
    """A path built from lines, curves, arcs and closed figures, drawn as one piece.

    Add parts with the methods, which return the shape so they chain, then put it
    in `ozaru.draw`. Positions are in points from the top left of the page, as for
    everything else. The path is filled with `fill` and outlined with `stroke`;
    either can be `None`, but not both. `even_odd=True` fills a figure inside
    another as a hole; by default both are filled.

    `cap` is how the ends of a line look (`"butt"`, `"round"` or `"square"`), `join`
    how the corners do (`"miter"`, `"round"` or `"bevel"`), and `miter_limit` how
    long a pointed corner can be, as a multiple of the width, before it is cut.

    Angles are in degrees, counterclockwise as seen on the page, with 0 pointing
    right: a `sweep` that is positive goes counterclockwise and a negative one
    clockwise.

        shape = ozaru.Shape(1, fill="orange", stroke="black", width=2)
        shape.move_to(100, 100).line_to(200, 100).curve_to(250, 100, 250, 200, 200, 200).close()
        shape.circle(300, 150, 30)
        ozaru.draw("in.pdf", "out.pdf", [shape])
    """

    def __init__(
        self,
        page: int,
        *,
        fill: Color | None = None,
        stroke: Color | None = (0, 0, 0),
        width: float = 1.0,
        dash: Sequence[float] = (),
        opacity: float = 1.0,
        even_odd: bool = False,
        cap: str = "butt",
        join: str = "miter",
        miter_limit: float = 10.0,
    ) -> None:
        self.page = page
        self.fill = fill
        self.stroke = stroke
        self.width = width
        self.dash = dash
        self.opacity = opacity
        self.even_odd = even_odd
        self.cap = cap
        self.join = join
        self.miter_limit = miter_limit
        self._commands: list[tuple[str, tuple[float, ...]]] = []
        self._current: tuple[float, float] | None = None
        self._start: tuple[float, float] | None = None

    def __repr__(self) -> str:
        return f"Shape(page={self.page}, {len(self._commands)} parts)"

    def _point(self, x: float, y: float) -> tuple[float, float]:
        return (_number(x, "x"), _number(y, "y"))

    def _need_start(self) -> tuple[float, float]:
        if self._current is None:
            raise ValueError("The path has no current point: begin with move_to")
        return self._current

    def move_to(self, x: float, y: float) -> "Shape":
        """Begin a new figure at `(x, y)`."""
        point = self._point(x, y)
        self._commands.append(("M", point))
        self._current = self._start = point
        return self

    def line_to(self, x: float, y: float) -> "Shape":
        """A straight line from the current point to `(x, y)`."""
        self._need_start()
        point = self._point(x, y)
        self._commands.append(("L", point))
        self._current = point
        return self

    def curve_to(
        self, x1: float, y1: float, x2: float, y2: float, x: float, y: float
    ) -> "Shape":
        """A cubic Bézier curve to `(x, y)` with control points `(x1, y1)` and `(x2, y2)`."""
        self._need_start()
        values = (*self._point(x1, y1), *self._point(x2, y2), *self._point(x, y))
        self._commands.append(("C", values))
        self._current = (values[4], values[5])
        return self

    def quad_to(self, x1: float, y1: float, x: float, y: float) -> "Shape":
        """A quadratic Bézier curve to `(x, y)` with control point `(x1, y1)`."""
        x0, y0 = self._need_start()
        cx, cy = self._point(x1, y1)
        ex, ey = self._point(x, y)
        return self.curve_to(
            x0 + 2 / 3 * (cx - x0),
            y0 + 2 / 3 * (cy - y0),
            ex + 2 / 3 * (cx - ex),
            ey + 2 / 3 * (cy - ey),
            ex,
            ey,
        )

    def arc(
        self,
        cx: float,
        cy: float,
        radius: float,
        start: float,
        sweep: float,
        *,
        ry: float | None = None,
    ) -> "Shape":
        """An arc of the circle (or ellipse, with `ry`) centered at `(cx, cy)`, from
        the angle `start` through `sweep` degrees. If the path has a current point,
        a line goes from it to the start of the arc; if not, the arc begins a figure."""
        cx, cy = self._point(cx, cy)
        rx = _positive(radius, "radius")
        ry = rx if ry is None else _positive(ry, "ry")
        start, sweep = _number(start, "start"), _number(sweep, "sweep")
        if sweep == 0:
            raise ValueError("sweep must not be zero")
        sweep = max(-360.0, min(360.0, sweep))
        first = math.radians(start)
        x0, y0 = cx + rx * math.cos(first), cy - ry * math.sin(first)
        if self._current is None:
            self.move_to(x0, y0)
        elif not (
            math.isclose(self._current[0], x0, abs_tol=1e-9)
            and math.isclose(self._current[1], y0, abs_tol=1e-9)
        ):
            self.line_to(x0, y0)
        parts = max(1, math.ceil(abs(sweep) / 90 - 1e-9))
        step = math.radians(sweep) / parts
        k = 4 / 3 * math.tan(step / 4)
        for index in range(parts):
            a, b = first + index * step, first + (index + 1) * step
            ca, sa, cb, sb = math.cos(a), math.sin(a), math.cos(b), math.sin(b)
            self.curve_to(
                cx + rx * (ca - k * sa),
                cy - ry * (sa + k * ca),
                cx + rx * (cb + k * sb),
                cy - ry * (sb - k * cb),
                cx + rx * cb,
                cy - ry * sb,
            )
        return self

    def close(self) -> "Shape":
        """Close the figure with a line back to where it began."""
        self._need_start()
        self._commands.append(("Z", ()))
        self._current = self._start
        return self

    def polygon(self, points: Sequence[tuple[float, float]], *, closed: bool = True) -> "Shape":
        """A figure through `points`, closed by default."""
        points = list(points)
        if len(points) < 2:
            raise ValueError("A polygon needs at least two points")
        self.move_to(*points[0])
        for x, y in points[1:]:
            self.line_to(x, y)
        return self.close() if closed else self

    def rect(self, x0: float, y0: float, x1: float, y1: float) -> "Shape":
        """A rectangle with corners `(x0, y0)` and `(x1, y1)`, as a closed figure."""
        left, right = sorted((_number(x0, "x0"), _number(x1, "x1")))
        top, bottom = sorted((_number(y0, "y0"), _number(y1, "y1")))
        return self.polygon([(left, top), (right, top), (right, bottom), (left, bottom)])

    def rounded_rect(
        self, x0: float, y0: float, x1: float, y1: float, radius: float
    ) -> "Shape":
        """A rectangle with round corners of `radius` (at most half of the smaller side)."""
        left, right = sorted((_number(x0, "x0"), _number(x1, "x1")))
        top, bottom = sorted((_number(y0, "y0"), _number(y1, "y1")))
        r = min(_positive(radius, "radius"), (right - left) / 2, (bottom - top) / 2)
        if r <= 0:
            return self.rect(left, top, right, bottom)
        self.move_to(left + r, top)
        self.line_to(right - r, top).arc(right - r, top + r, r, 90, -90)
        self.line_to(right, bottom - r).arc(right - r, bottom - r, r, 0, -90)
        self.line_to(left + r, bottom).arc(left + r, bottom - r, r, -90, -90)
        self.line_to(left, top + r).arc(left + r, top + r, r, 180, -90)
        return self.close()

    def circle(self, cx: float, cy: float, radius: float) -> "Shape":
        """A circle, as a closed figure."""
        return self.ellipse(cx - radius, cy - radius, cx + radius, cy + radius)

    def ellipse(self, x0: float, y0: float, x1: float, y1: float) -> "Shape":
        """An ellipse inside the box with corners `(x0, y0)` and `(x1, y1)`, as a closed figure."""
        left, right = sorted((_number(x0, "x0"), _number(x1, "x1")))
        top, bottom = sorted((_number(y0, "y0"), _number(y1, "y1")))
        rx, ry = (right - left) / 2, (bottom - top) / 2
        if rx <= 0 or ry <= 0:
            raise ValueError("An ellipse needs a box with some width and height")
        cx, cy = (left + right) / 2, (top + bottom) / 2
        self.move_to(cx + rx, cy)
        self.arc(cx, cy, rx, 0, 360, ry=ry)
        return self.close()

    def _op(self) -> dict[str, Any]:
        if self.fill is None and self.stroke is None:
            raise ValueError("A shape needs a fill, a stroke or both")
        if not self._commands:
            raise ValueError("The shape is empty: add lines, curves or figures to it")
        if self.cap not in ("butt", "round", "square"):
            raise ValueError(f"cap must be 'butt', 'round' or 'square', not {self.cap!r}")
        if self.join not in ("miter", "round", "bevel"):
            raise ValueError(f"join must be 'miter', 'round' or 'bevel', not {self.join!r}")
        miter = _number(self.miter_limit, "miter_limit")
        if miter < 1:
            raise ValueError("miter_limit must be at least 1")
        return {
            "kind": "path",
            "page": _page(self.page),
            "commands": [(code, list(values)) for code, values in self._commands],
            "fill": _color(self.fill, "fill"),
            "stroke": _color(self.stroke, "stroke"),
            "width": _positive(self.width, "width"),
            "dash": tuple(_positive(d, "a dash length") for d in self.dash),
            "opacity": _opacity(self.opacity),
            "even_odd": bool(self.even_odd),
            "cap": self.cap,
            "join": self.join,
            "miter_limit": miter,
        }


def _stroke_fields(
    stroke: Color | None, width: float, dash: Sequence[float], round_ends: bool
) -> dict[str, Any]:
    pattern = tuple(_positive(d, "a dash length") for d in dash)
    return {
        "stroke": _color(stroke, "stroke"),
        "width": _positive(width, "width"),
        "dash": pattern,
        "round": bool(round_ends),
    }


@dataclass(frozen=True)
class Line:
    """A straight line from `(x0, y0)` to `(x1, y1)`. `dash` is the lengths of
    dashes and gaps, such as `(4, 2)`."""

    page: int
    x0: float
    y0: float
    x1: float
    y1: float
    color: Color = (0, 0, 0)
    width: float = 1.0
    dash: Sequence[float] = ()
    opacity: float = 1.0
    round_ends: bool = False

    def _op(self) -> dict[str, Any]:
        return {
            "kind": "polyline",
            "page": _page(self.page),
            "points": [
                (_number(self.x0, "x0"), _number(self.y0, "y0")),
                (_number(self.x1, "x1"), _number(self.y1, "y1")),
            ],
            "fill": None,
            "opacity": _opacity(self.opacity),
            **_stroke_fields(self.color, self.width, self.dash, self.round_ends),
        }


@dataclass(frozen=True)
class Rect:
    """A rectangle with corners `(x0, y0)` and `(x1, y1)`, filled with `fill` and
    outlined with `stroke`; either can be `None`, but not both."""

    page: int
    x0: float
    y0: float
    x1: float
    y1: float
    fill: Color | None = None
    stroke: Color | None = (0, 0, 0)
    width: float = 1.0
    dash: Sequence[float] = ()
    opacity: float = 1.0

    def _op(self) -> dict[str, Any]:
        return _shape("rect", self)


@dataclass(frozen=True)
class Ellipse:
    """An ellipse inside the rectangle with corners `(x0, y0)` and `(x1, y1)`; a
    circle if that is a square."""

    page: int
    x0: float
    y0: float
    x1: float
    y1: float
    fill: Color | None = None
    stroke: Color | None = (0, 0, 0)
    width: float = 1.0
    dash: Sequence[float] = ()
    opacity: float = 1.0

    def _op(self) -> dict[str, Any]:
        return _shape("ellipse", self)


def _shape(kind: str, shape: Rect | Ellipse) -> dict[str, Any]:
    if shape.fill is None and shape.stroke is None:
        raise ValueError("A shape needs a fill, a stroke or both")
    return {
        "kind": kind,
        "page": _page(shape.page),
        "box": tuple(_number(v, "a corner") for v in (shape.x0, shape.y0, shape.x1, shape.y1)),
        "fill": _color(shape.fill, "fill"),
        "opacity": _opacity(shape.opacity),
        **_stroke_fields(shape.stroke, shape.width, shape.dash, False),
    }


@dataclass(frozen=True)
class Polygon:
    """A path through `points`, closed by default: filled with `fill` and outlined
    with `stroke`; either can be `None`, but not both."""

    page: int
    points: Sequence[tuple[float, float]]
    fill: Color | None = None
    stroke: Color | None = (0, 0, 0)
    width: float = 1.0
    dash: Sequence[float] = ()
    opacity: float = 1.0
    closed: bool = True

    def _op(self) -> dict[str, Any]:
        if self.fill is None and self.stroke is None:
            raise ValueError("A shape needs a fill, a stroke or both")
        points = [(_number(x, "a point"), _number(y, "a point")) for x, y in self.points]
        if len(points) < 2:
            raise ValueError("A polygon needs at least two points")
        return {
            "kind": "polygon" if self.closed else "polyline",
            "page": _page(self.page),
            "points": points,
            "fill": _color(self.fill, "fill"),
            "opacity": _opacity(self.opacity),
            **_stroke_fields(self.stroke, self.width, self.dash, False),
        }


@dataclass(frozen=True)
class Picture:
    """A JPEG, PNG, BMP, GIF, TIFF or JPEG 2000 picture, with its top left corner at `(x, y)` (from the top
    left of the page, as everything else). `source` is the path of the file, or
    its bytes.

    Give `width`, `height` or both, in points: with one the other keeps the shape
    of the picture, and with both the picture is stretched to fit. With neither,
    each pixel is a point. `opacity` and `rotation` (counterclockwise around
    `(x, y)`) work as they do for `Text`.

    A JPEG goes into the PDF as it is, without being recompressed; a PNG keeps
    its transparency. The orientation tag of a JPEG isn't applied.
    """

    page: int
    x: float
    y: float
    source: str | os.PathLike[str] | bytes
    width: float | None = None
    height: float | None = None
    opacity: float = 1.0
    rotation: float = 0.0

    def _op(self) -> dict[str, Any]:
        path: str | None = None
        data: bytes | None = None
        if isinstance(self.source, (bytes, bytearray, memoryview)):
            data = bytes(self.source)
        else:
            path = os.fspath(self.source)
        return {
            "kind": "image",
            "page": _page(self.page),
            "x": _number(self.x, "x"),
            "y": _number(self.y, "y"),
            "path": path,
            "data": data,
            "width": None if self.width is None else _positive(self.width, "width"),
            "height": None if self.height is None else _positive(self.height, "height"),
            "opacity": _opacity(self.opacity),
            "rotation": _number(self.rotation, "rotation"),
        }


class TextMeasure(NamedTuple):
    """How a text breaks into lines: the `lines`, the `width` of the widest one and
    the `height` they take, in points."""

    lines: list[str]
    width: float
    height: float


def measure_text(
    text: str,
    *,
    width: float,
    font: str | os.PathLike[str] = "Helvetica",
    size: float = 12.0,
    line_height: float = 1.2,
    kerning: bool = False,
    ligatures: bool = False,
) -> TextMeasure:
    """Measure `text` as `TextArea` would break it in a box `width` points wide,
    without drawing: the lines, the width of the widest and the height they take."""
    from . import _measure_area

    lines, widest, height = _measure_area(
        text,
        _positive(width, "width"),
        None if font is None else os.fspath(font),
        _positive(size, "size"),
        _positive(line_height, "line_height"),
        bool(kerning),
        bool(ligatures),
    )
    return TextMeasure(lines, widest, height)
