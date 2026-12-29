"""Redaction: taking text, images and shapes out of a PDF for good.

Boxes are `(x0, y0, x1, y1)` in points from the top left corner of the visible
area of the page, as the boxes of words and of search results are.
"""

from __future__ import annotations

import math
import os
import tempfile
import warnings
from dataclasses import dataclass
from typing import Any, Literal, Sequence

from ._draw import Color, Text, TextArea, _color, _page
from ._annotate import _box


@dataclass(frozen=True)
class Redaction:
    """An area of a page to redact. Everything under `box` is taken out of the PDF,
    and a box of `fill` (black by default; `None` for none) is drawn there.

    With `text`, that label is written in the middle of the box after the content is
    gone (`"REDACTED"`, a reference number...). It is written in `font` (a standard
    font, the name of a CJK font or the path of a TrueType file) at `size` points, or
    at 70 % of the box's height up to 12 points if `size` is `None`, and shrinks to
    fit the box. `color` is white over a dark fill and black otherwise, unless given.
    """

    page: int
    box: tuple[float, float, float, float]
    fill: Color | None = "black"
    text: str | None = None
    font: str | os.PathLike[str] = "Helvetica-Bold"
    size: float | None = None
    color: Color | None = None

    def _item(self) -> tuple[int, tuple[float, float, float, float], tuple[int, int, int] | None]:
        return (_page(self.page), _box(self.box), _color(self.fill, "fill"))


@dataclass(frozen=True)
class RedactionReport:
    """What `redact` took out."""

    glyphs: int
    """Letters taken out of the text."""
    images_removed: int
    """Images removed whole."""
    images_blanked: int
    """Images that had the pixels under an area blanked."""
    paths: int
    """Lines and shapes removed."""
    forms: int
    """Reusable drawings (form XObjects) copied to take something out of them."""
    annotations: int
    """Annotations removed."""
    widgets_left: int
    """Form fields under an area, which are left as they are."""

    @property
    def empty(self) -> bool:
        """Whether nothing was under the areas."""
        return not (
            self.glyphs
            + self.images_removed
            + self.images_blanked
            + self.paths
            + self.forms
            + self.annotations
        )


def _label(item: Redaction) -> TextArea:
    x0, y0, x1, y1 = _box(item.box)
    fill = _color(item.fill, "fill")
    if item.color is not None:
        color = _color(item.color, "color")
    else:
        dark = fill is not None and 0.299 * fill[0] + 0.587 * fill[1] + 0.114 * fill[2] < 140
        color = (255, 255, 255) if dark else (0, 0, 0)
    size = item.size if item.size is not None else min(12.0, 0.7 * abs(y1 - y0))
    return TextArea(
        _page(item.page),
        x0,
        y0,
        x1,
        y1,
        item.text or "",
        font=item.font,
        size=max(size, 1.0),
        color=color,
        align="center",
        valign="middle",
        fit=True,
        min_size=1.0,
        overflow="clip",
    )


def _redact_then_draw(
    native: Any,
    path: Any,
    output: Any,
    areas: list[Any],
    images: str,
    graphics: str,
    annotations: bool,
    password: str | None,
    labels: Sequence[Text | TextArea],
) -> Any:
    """Redact, and then draw `labels` on the result: both in one file."""
    if not labels:
        return native._redact(path, output, areas, images, graphics, bool(annotations), password)
    folder = os.path.dirname(os.path.abspath(os.fspath(output)))
    handle, middle = tempfile.mkstemp(suffix=".pdf", dir=folder)
    os.close(handle)
    try:
        counts = native._redact(path, middle, areas, images, graphics, bool(annotations), None if password is None else password)
        # The redacted file keeps the encryption of the original; draw reads it the same way.
        document = native.open(middle, password=password)
        document.draw(output, list(labels))
        return counts
    finally:
        os.unlink(middle)


def redact(
    path: Any,
    output: Any,
    items: Sequence[Redaction],
    *,
    images: Literal["pixels", "remove", "keep"] = "pixels",
    graphics: Literal["covered", "touched", "keep"] = "covered",
    annotations: bool = True,
    password: str | None = None,
) -> RedactionReport:
    """Take what is under the areas out of the PDF, and save the result to `output`.

    Unlike drawing a black box, the content is **removed**: the letters leave the text
    (the rest of the line keeps its place), so it can't be selected, searched or
    extracted, and the old content isn't in the saved file.

    - `images`: `"pixels"` (the default) blanks the pixels under the area and keeps
      the rest of the picture; `"remove"` takes out the whole image; `"keep"` leaves
      it (only the box hides it).
    - `graphics`: lines and shapes that are all inside an area (`"covered"`, the
      default) or that touch it (`"touched"`) are removed, or none (`"keep"`).
    - `annotations`: remove those under an area (form fields are never removed: a
      warning says how many are left).

    It does not reach what is outside the pages' content: bookmarks, form fields, the
    structure of tagged files, the metadata and attachments. The result is never saved
    incrementally, since that would keep the old content.
    """
    from . import ozaru as native

    if not isinstance(items, (list, tuple)):
        items = list(items)
    for item in items:
        if not isinstance(item, Redaction):
            raise TypeError(f"Redact with Redaction objects, not {item!r}")
    labels = [_label(item) for item in items if item.text]
    counts = _redact_then_draw(
        native,
        path,
        output,
        [item._item() for item in items],
        images,
        graphics,
        annotations,
        password,
        labels,
    )
    report = RedactionReport(*counts)
    if report.widgets_left:
        warnings.warn(
            f"{report.widgets_left} form field(s) are under a redaction and were left as they "
            "are: their values aren't removed",
            stacklevel=2,
        )
    return report


@dataclass(frozen=True)
class SensitiveRedactionReport:
    """Candidate counts by rule, distinct areas and the engine's removal counts."""

    by_kind: dict[str, int]
    areas: int
    removed: RedactionReport

    @property
    def matches(self) -> int:
        return sum(self.by_kind.values())


def _sensitive_areas(found: Sequence[Any], fill: Color | None) -> list[Redaction]:
    # Only combine boxes with the same vertical extent. A bounding rectangle
    # spanning different lines could erase unrelated text between them.
    rows: dict[tuple[int, float, float], list[tuple[float, float]]] = {}
    for match in found:
        if not match.boxes:
            raise ValueError("Cannot redact a match without coordinates")
        for left, top, right, bottom in match.boxes:
            rows.setdefault((match.page, top, bottom), []).append((left, right))
    items = []
    for (page, top, bottom), spans in rows.items():
        spans.sort()
        left, right = spans[0]
        for x0, x1 in spans[1:]:
            if x0 > right:
                items.append(Redaction(page, (left, top, right, bottom), fill))
                left = x0
            right = max(right, x1)
        items.append(Redaction(page, (left, top, right, bottom), fill))
    return items


def _snapshot(path: Any) -> bytes:
    if isinstance(path, (str, os.PathLike)):
        with open(path, "rb") as source:
            data = source.read()
    elif isinstance(path, (bytes, bytearray, memoryview)):
        data = bytes(path)
    elif hasattr(path, "read"):
        data = path.read()
        if not isinstance(data, bytes):
            raise ValueError("Open the PDF in binary mode")
    else:
        raise TypeError("Expected a PDF path, bytes or binary stream")

    return data


def redact_sensitive(
    path: Any,
    output: Any,
    *,
    patterns: Sequence[str] | None = None,
    pages: Sequence[int] | None = None,
    fill: Color | None = "black",
    images: Literal["pixels", "remove", "keep"] = "pixels",
    graphics: Literal["covered", "touched", "keep"] = "covered",
    annotations: bool = True,
    password: str | None = None,
) -> SensitiveRedactionReport:
    """Remove page text matching find_sensitive rules, including hidden layers.

    Scan and rewrite the same snapshot. Counts describe the operation only.
    Review the candidates before use. Images are not scanned for text.
    """
    from . import ozaru as native

    is_path = isinstance(path, (str, os.PathLike))
    name = path if is_path else getattr(path, "name", None)
    if isinstance(name, (str, os.PathLike)) and os.path.exists(name) and os.path.exists(output) and os.path.samefile(name, output):
        raise ValueError("Choose an output different from the input PDF")
    data = _snapshot(path)
    found = native.find_sensitive(data, patterns=patterns, pages=pages, password=password, hidden=True)
    counts: dict[str, int] = {}
    for match in found:
        counts[match.kind] = counts.get(match.kind, 0) + 1
    areas = _sensitive_areas(found, fill)
    removed = redact(
        data, output, areas, images=images, graphics=graphics, annotations=annotations, password=password
    )
    return SensitiveRedactionReport(counts, len(areas), removed)


def _reusable_source(path: Any) -> Any:
    # Match the native reader's precedence for objects that also implement __fspath__.
    if not isinstance(path, (str, os.PathLike)) and hasattr(path, "read"):
        return _snapshot(path)
    return path


def redact_text(
    path: Any,
    output: Any,
    text: str,
    *,
    case_sensitive: bool = False,
    pages: Sequence[int] | None = None,
    fill: Color | None = "black",
    images: Literal["pixels", "remove", "keep"] = "pixels",
    graphics: Literal["covered", "touched", "keep"] = "covered",
    annotations: bool = True,
    password: str | None = None,
) -> int:
    """Redact every place `text` is found, and save the result to `output`.

    Returns how many places were redacted. If there are none, the output is written
    unchanged. The arguments are those of `search` and `redact`.
    """
    from . import ozaru as native

    path = _reusable_source(path)
    document = native.open(path, password=password)
    # Also in hidden layers: what a viewer can show must go too.
    found = document.search(text, case_sensitive=case_sensitive, pages=pages, hidden=True)
    # One box for each line of each match, a point larger so the letters' edges go.
    items = [Redaction(m.page, (b[0] - 0.5, b[1], b[2] + 0.5, b[3]), fill) for m in found for b in m.boxes]
    redact(path, output, items, images=images, graphics=graphics, annotations=annotations, password=password)
    return len(found)


_STANDARD = ("helvetica", "arial", "times", "courier", "symbol", "zapfdingbats")


def _like(match: Any) -> str:
    """A standard font that looks like the font of the first letter of `match`."""
    if match.monospaced:
        family, styles = "Courier", ("", "-Bold", "-Oblique", "-BoldOblique")
    elif match.serif:
        family, styles = "Times", ("-Roman", "-Bold", "-Italic", "-BoldItalic")
    else:
        family, styles = "Helvetica", ("", "-Bold", "-Oblique", "-BoldOblique")
    return family + styles[int(match.bold) + 2 * int(match.italic)]


def replace_text(
    path: Any,
    output: Any,
    old: str,
    new: str,
    *,
    case_sensitive: bool = False,
    pages: Sequence[int] | None = None,
    font: str | os.PathLike[str] | None = None,
    size: float | None = None,
    color: Color | None = None,
    shrink: bool = True,
    images: Literal["pixels", "remove", "keep"] = "pixels",
    graphics: Literal["covered", "touched", "keep"] = "covered",
    annotations: bool = True,
    password: str | None = None,
) -> int:
    """Replace every place `old` is found by `new`, and save the result to `output`.

    The old letters are taken out of the PDF for good, as `redact` does (with no box
    drawn), and `new` is written where the old text began, along the same baseline and
    at the same angle. It takes the size and color of the first letter of the old text
    and a standard font that looks like its font (Helvetica, Times or Courier, with
    bold and italic as the old text had them). Give `font`, `size` or `color` to use
    others; `font` can be any font `Text` accepts, which is how to write letters a
    standard font does not have.

    With `shrink` (the default), `new` is made smaller if it is wider than the line
    the old text had, so it stays in its place; without it, it keeps its size. A match
    that goes over several lines is replaced on its first line. Text of hidden layers
    is taken out too, but only the visible text is written again.

    Returns how many places were replaced. If there are none, the output is written
    unchanged. The other arguments are those of `search` and `redact`.
    """
    from . import ozaru as native

    if not isinstance(new, str):
        raise TypeError(f"new must be a string, not {new!r}")
    path = _reusable_source(path)
    visible = native.search(path, old, case_sensitive=case_sensitive, pages=pages, password=password)
    every = native.search(
        path, old, case_sensitive=case_sensitive, pages=pages, password=password, hidden=True
    )
    items = [
        Redaction(m.page, (b[0] - 0.5, b[1], b[2] + 0.5, b[3]), None) for m in every for b in m.boxes
    ]
    labels: list[Text] = []
    for m in visible:
        if m.origin is None or m.line_end is None or not new.strip():
            continue
        face = os.fspath(font) if font is not None else _like(m)
        points = float(size) if size is not None else (m.size or 12.0)
        dx, dy = m.line_end[0] - m.origin[0], m.line_end[1] - m.origin[1]
        run = math.hypot(dx, dy)
        if shrink and run > 0:
            wide = native.text_width(new, font=face, size=points)
            if wide > run:
                points *= run / wide
        labels.append(
            Text(
                m.page,
                m.origin[0],
                m.origin[1],
                new,
                font=face,
                size=points,
                color=color if color is not None else (m.color or (0, 0, 0)),
                rotation=math.degrees(math.atan2(-dy, dx)),
            )
        )
    _redact_then_draw(native, path, output, [i._item() for i in items], images, graphics, annotations, password, labels)
    return len(visible)
