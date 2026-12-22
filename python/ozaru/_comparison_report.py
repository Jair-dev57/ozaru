"""A standalone comparison PDF built with ozaru's own renderer and drawing API."""

from __future__ import annotations

from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from . import Document, annotate, draw, images_to_pdf, merge, set_bookmarks
from ._annotate import Link
from ._compare import Box, Comparison, PageComparison, TextChange
from ._draw import Picture, Rect, Text

# One white GIF pixel for the paper. Start clean so the report never inherits
# actions, attachments, hidden text or form data from either source document.
_WHITE = bytes.fromhex(
    "47494638396101000100800000ffffff0000002c00000000010001000002024401003b"
)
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
        items.extend(
            [
                Rect(1, x, 102, x + 220, 202, fill="#edf3f7", stroke=None),
                _label(x + 18, 144, str(count), 28),
                _label(x + 18, 180, status.upper(), 12, _MUTED),
            ]
        )
    items.append(_label(30, 258, "Document changes", 19))
    rows = [
        ("Information entries", len(result.info)),
        ("Form fields", len(result.fields)),
        (
            "Bookmarks removed / added",
            f"{len(result.bookmarks_removed)} / {len(result.bookmarks_added)}",
        ),
        (
            "Attachments removed / added",
            f"{len(result.attachments_removed)} / {len(result.attachments_added)}",
        ),
    ]
    for i, (name, value) in enumerate(rows):
        y = 302 + 38 * i
        items.extend([_label(30, y, name, 14, _MUTED), _label(360, y, str(value), 14)])
    items.append(_label(30, 505, "Review key", 19))
    for x, label, color in [
        (30, "Before / removed", _RED),
        (260, "After / added", _GREEN),
        (490, "Visual difference", "#ac5800"),
    ]:
        items.append(_label(x, 545, label, 14, color))
    note = (
        "No differences detected."
        if result.identical
        else "Page changes follow when present."
    )
    items.append(_label(30, 628, note, 15))
    checked = sum(page.difference is not None for page in result.pages)
    items.append(
        _label(
            30,
            660,
            f"Pairs with visual results: {checked}. Document changes are counts only.",
            12,
            _MUTED,
        )
    )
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


_ROWS = 16


def _excerpt(text: str) -> str:
    # Use a digit-centred excerpt. Escape unsupported characters instead of
    # silently dropping them in the standard font.
    if not text:
        return "-"
    digit = next((i for i, c in enumerate(text) if c.isdecimal()), 0)
    start = max(0, digit - 10)
    sample = " ".join(text[start : start + 32].split())
    sample = sample.encode("cp1252", "backslashreplace").decode("cp1252")
    return (
        ("..." if start else "")
        + sample[:32]
        + ("..." if len(sample) > 32 or start + 32 < len(text) else "")
    )


def _index_sheet(
    number: int,
    rows: list[tuple[int, PageComparison, TextChange]],
    first_pair: int,
    links: list[Link],
) -> list[Any]:
    items = _header("Changes containing digits", number)
    for x, title, color in [
        (30, "PAGES", _INK),
        (156, "BEFORE", _RED),
        (525, "AFTER", _GREEN),
        (890, "SHEET", _INK),
    ]:
        items.append(_label(x, 99, title, 12, color))
    for i, (offset, page, change) in enumerate(rows):
        y = 116 + i * 34
        target = first_pair + offset
        if i % 2 == 0:
            items.append(Rect(1, 24, y, 976, y + 33, fill="#edf3f7", stroke=None))
        items.extend(
            [
                _label(30, y + 21, f"{page.page_a} -> {page.page_b}", 11),
                _label(156, y + 21, _excerpt(change.removed), 10, _RED),
                _label(525, y + 21, _excerpt(change.added), 10, _GREEN),
                _label(890, y + 21, f"{target}  >", 12, "#13669a"),
            ]
        )
        links.append(Link(number, (24, y, 976, y + 33), to_page=target))
    items.append(
        _label(
            30,
            692,
            "Select a row to review the page. Excerpts may be shortened. A dash marks empty text.",
            11,
            _MUTED,
        )
    )
    return items


def write_report(result: Comparison, output: Any, number_index: bool) -> None:
    a, b, pw_a, pw_b = result._sources
    if a is None:
        raise ValueError("This comparison doesn't know the PDFs it compares")
    for source in (a, b):
        if not hasattr(source, "__fspath__") and not isinstance(source, str):
            continue
        destination = Path(output)
        if Path(source).resolve() == destination.resolve() or (
            destination.exists() and destination.samefile(source)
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

        pages = result.changed_pages
        rows = (
            [
                (i, page, change)
                for i, page in enumerate(pages)
                for change in page.changes
                if change.has_digits
            ]
            if number_index
            else []
        )
        links: list[Link] = []
        overview = _overview(result)
        if rows:
            overview.append(
                _label(
                    30,
                    461,
                    f"Changes containing digits: {len(rows)}    /    Open index  >",
                    14,
                    "#13669a",
                )
            )
            links.append(Link(1, (28, 441, 405, 471), to_page=2))
        save("Overview", overview)
        first_pair = 2 + (len(rows) + _ROWS - 1) // _ROWS
        for start in range(0, len(rows), _ROWS):
            sheet = len(sheets) + 1
            save(
                f"Digit changes {start + 1}-{min(start + _ROWS, len(rows))}",
                _index_sheet(sheet, rows[start : start + _ROWS], first_pair, links),
            )
        if pages:
            old, new = Document(a, password=pw_a), Document(b, password=pw_b)
            old_info, new_info = old.page_info, new.page_info
            for page in pages:
                title = f"{page.status.title()}    /    {page.page_a or '-'}  ->  {page.page_b or '-'}"
                if page.size_changed:
                    title += "    /    Size changed"
                if page.difference is not None:
                    share = (
                        "<0.1%"
                        if 0 < page.difference < 0.001
                        else f"{page.difference:.1%}"
                    )
                    title += f"    /    {share} visual difference"
                items = _header(title, len(sheets) + 1)
                items.extend(
                    _panel(
                        old,
                        old_info[page.page_a - 1] if page.page_a else None,
                        page,
                        True,
                    )
                )
                items.extend(
                    _panel(
                        new,
                        new_info[page.page_b - 1] if page.page_b else None,
                        page,
                        False,
                    )
                )
                save(title, items)
        combined = sheets[0]
        if len(sheets) > 1:
            combined = root / "combined.pdf"
            merge(sheets, combined)
        if links:
            linked = root / "linked.pdf"
            annotate(combined, linked, links)
            combined = linked
        set_bookmarks(combined, output, bookmarks)
