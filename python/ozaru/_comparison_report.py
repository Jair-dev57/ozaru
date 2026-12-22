"""A standalone comparison PDF built with ozaru's own renderer and drawing API."""

from __future__ import annotations

from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from . import Document, draw, images_to_pdf, merge, set_bookmarks
from ._compare import Box, Comparison, PageComparison
from ._draw import Picture, Rect, Text

# One white GIF pixel for the paper. Start clean so the report never inherits
# actions, attachments, hidden text or form data from either source document.
_WHITE = bytes.fromhex("47494638396101000100800000ffffff0000002c00000000010001000002024401003b")
_INK = "#152940"
_MUTED = "#425a71"
_RED = "#cb344c"
_GREEN = "#008361"


def _label(x: float, y: float, text: str, size: float = 12, color: str = _INK) -> Text:
    return Text(1, x, y, text, font="Helvetica-Bold", size=size, color=color)


def _header(title: str, number: int) -> list[Any]:
    return [
        Rect(1, 0, 0, 1000, 62, fill=_INK, stroke=None),
        _label(28, 38, "OZARU   /   PDF REVIEW", 14, "#94e4ce"),
        _label(280, 39, title, 19, "white"),
        _label(922, 38, str(number), 13, "white"),
    ]


def _overview(result: Comparison) -> list[Any]:
    items = _header("Comparison overview", 1)
    for i, status in enumerate(("changed", "added", "removed", "same")):
        x = 30 + i * 238
        count = sum(p.status == status for p in result.pages)
        items.extend([
            Rect(1, x, 102, x + 220, 202, fill="#edf3f7", stroke=None),
            _label(x + 18, 144, str(count), 28),
            _label(x + 18, 180, status.upper(), 12, _MUTED),
        ])
    items.append(_label(30, 258, "Document changes", 19))
    rows = [
        ("Information entries", len(result.info)),
        ("Form fields", len(result.fields)),
        ("Bookmarks removed / added", f"{len(result.bookmarks_removed)} / {len(result.bookmarks_added)}"),
        ("Attachments removed / added", f"{len(result.attachments_removed)} / {len(result.attachments_added)}"),
    ]
    for i, (name, value) in enumerate(rows):
        y = 302 + 38 * i
        items.extend([_label(30, y, name, 14, _MUTED), _label(360, y, str(value), 14)])
    items.append(_label(30, 505, "Review key", 19))
    for x, label, color in [(30, "Before / removed", _RED), (260, "After / added", _GREEN),
                            (490, "Visual difference", "#ac5800")]:
        items.append(_label(x, 545, label, 14, color))
    note = "No differences detected." if result.identical else "Page changes follow when present."
    items.append(_label(30, 628, note, 15))
    items.append(_label(30, 660, "Visual marks require visual comparison. Document changes are counts only.", 12, _MUTED))
    return items


def _rotated(box: Box, info: Any) -> Box:
    """Map a crop-relative box to the orientation used by Document.render."""
    x0, y0, x1, y1 = box
    w, h = info.width, info.height
    if info.rotation == 90:
        return w - y1, x0, w - y0, x1
    if info.rotation == 180:
        return w - x1, h - y1, w - x0, h - y0
    if info.rotation == 270:
        return y0, h - x1, y1, h - x0
    return box


def _panel(doc: Document, info: Any, page: PageComparison, before: bool) -> list[Any]:
    n = page.page_a if before else page.page_b
    x, color, side = (25, _RED, "BEFORE") if before else (515, _GREEN, "AFTER")
    items: list[Any] = [Rect(1, x, 108, x + 460, 682, fill="#edf3f7", stroke=None)]
    if n is None:
        return items + [_label(x + 165, 398, "No page here", 17, _MUTED)]
    items.append(_label(x, 92, f"{side}    /    PAGE {n}", 13, color))
    scale = min(440 / info.width, 554 / info.height)
    w, h = info.width * scale, info.height * scale
    left, top = x + (460 - w) / 2, 108 + (574 - h) / 2
    image = doc.render(n, scale=scale * 2)
    items.append(Picture(1, left, top, image, width=w, height=h))

    def mark(box: Box, visual: bool) -> None:
        a, b, c, d = _rotated(box, info)
        a, b, c, d = max(0, a), max(0, b), min(info.width, c), min(info.height, d)
        if a >= c or b >= d:
            return
        coords = left + a * scale, top + b * scale, left + c * scale, top + d * scale
        if visual:
            items.append(Rect(1, *coords, stroke="#e4841c", width=1))
        else:
            items.append(Rect(1, *coords, stroke=None, fill=color, opacity=0.32))

    for region in page.regions:
        mark(region, True)
    for change in page.changes:
        for box in change.removed_boxes if before else change.added_boxes:
            mark(box, False)
    return items


def write_report(result: Comparison, output: Any) -> None:
    a, b, pw_a, pw_b = result._sources
    if a is None:
        raise ValueError("This comparison doesn't know the PDFs it compares")
    for source in (a, b):
        if isinstance(source, (str, Path)) or hasattr(source, "__fspath__"):
            if Path(source).resolve() == Path(output).resolve() or (
                Path(output).exists() and Path(output).samefile(source)
            ):
                raise ValueError("Choose a report path different from both input PDFs")

    with TemporaryDirectory() as folder:
        root = Path(folder)
        blank = root / "paper.pdf"
        images_to_pdf([_WHITE], blank, page_size=(1000, 720), orientation="landscape")
        sheets: list[Path] = []
        bookmarks = []

        def save(title: str, items: list[Any]) -> None:
            number = len(sheets) + 1
            sheets.append(root / f"{number}.pdf")
            draw(blank, sheets[-1], items)
            bookmarks.append((1, title, number))

        save("Overview", _overview(result))
        pages = result.changed_pages
        if pages:
            old, new = Document(a, password=pw_a), Document(b, password=pw_b)
            old_info, new_info = old.page_info, new.page_info
            for page in pages:
                title = f"{page.status.title()}    /    {page.page_a or '-'}  ->  {page.page_b or '-'}"
                if page.size_changed:
                    title += "    /    Size changed"
                if page.difference is not None:
                    share = "<0.1%" if 0 < page.difference < 0.001 else f"{page.difference:.1%}"
                    title += f"    /    {share} visual difference"
                items = _header(title, len(sheets) + 1)
                items.extend(_panel(old, old_info[page.page_a - 1] if page.page_a else None, page, True))
                items.extend(_panel(new, new_info[page.page_b - 1] if page.page_b else None, page, False))
                save(title, items)
        combined = sheets[0]
        if len(sheets) > 1:
            combined = root / "combined.pdf"
            merge(sheets, combined)
        set_bookmarks(combined, output, bookmarks)
