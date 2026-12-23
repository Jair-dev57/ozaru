"""A privacy-conscious report of the checks on one PDF snapshot."""

from __future__ import annotations

import json
import os
from collections import Counter
from collections.abc import Sequence
from datetime import datetime, timezone
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import Any

from . import draw, images_to_pdf, set_bookmarks
from . import ozaru as native
from ._comparison_report import _WHITE
from ._draw import Rect, Text, TextArea
from ._redact import _snapshot
from ._verify_redaction import verify_redaction

_DEFAULTS = ("email", "phone", "credit_card", "ip")
_ACTIONS = {
    "failed": "Review the reported matches, remove any remaining sensitive content and check the saved copy again.",
    "suspicious": "Inspect the marked locations privately. A later rectangle can cover text without removing it.",
    "inconclusive": "Inspect the gaps before sharing. The available checks could not cover the entire requested scope.",
    "verified": "No matches or suspect rectangles found within scope. Review content outside the selected rules separately.",
}
_COLORS = {
    "failed": "#ac263c",
    "suspicious": "#a24a00",
    "inconclusive": "#805516",
    "verified": "#00765d",
}
_INK = "#142b40"
_GRAY = "#465f72"


def _check_paths(source: Any, pdf: Any, json_output: Any) -> None:
    name = (
        source
        if isinstance(source, (str, os.PathLike))
        else getattr(source, "name", None)
    )
    paths = [Path(name)] if isinstance(name, (str, os.PathLike)) else []
    for dest in (pdf, json_output):
        if dest is None:
            continue
        out = Path(dest)
        for other in paths:
            if out.resolve() == other.resolve() or (
                out.exists() and other.exists() and out.samefile(other)
            ):
                raise ValueError(
                    "Use different paths for the source, PDF report and JSON report"
                )
        paths.append(out)


def redaction_report(
    path: Any,
    *,
    pdf: Any = None,
    json_output: Any = None,
    patterns: Sequence[str] | None = None,
    password: str | None = None,
) -> dict[str, Any]:
    """Check one snapshot and return a JSON-compatible report. Optionally write both formats."""
    _check_paths(path, pdf, json_output)
    if isinstance(patterns, str):
        raise TypeError("Pass a sequence of pattern names")
    rules = list(_DEFAULTS if patterns is None else patterns)
    data = _snapshot(path)
    verification = verify_redaction(data, patterns=rules, password=password)
    aliases = {}
    custom = 0
    for rule in rules:
        name, sep, _ = rule.partition("=")
        if sep:
            custom += 1
        aliases[name] = f"custom_{custom}" if sep else name

    findings = [
        {
            "kind": aliases[f.kind],
            "source": f.source,
            "page": f.page,
            "boxes": [list(b) for b in f.boxes],
        }
        for f in verification.findings
    ]
    gaps = list(verification.gaps)
    try:
        audit = native.audit_redactions(data, password=password)
    except native.PasswordError:
        raise
    except ValueError:
        gaps.append("overlay_audit")
        overlays, incomplete, images = [], [], []
        audit_status = "inconclusive"
    else:
        overlays = [
            {
                "page": o.page,
                "bbox": list(o.bbox),
                "glyphs": o.glyphs,
                "unmapped": o.unmapped,
                "color": list(o.color),
            }
            for o in audit.overlays
        ]
        incomplete, images = audit.incomplete_pages, audit.image_pages
        audit_status = audit.status
    if findings:
        status = "failed"
    elif audit_status == "suspicious":
        status = "suspicious"
    elif gaps or audit_status == "inconclusive":
        status = "inconclusive"
    else:
        status = "verified"
    report = {
        "schema_version": 1,
        "created_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "sha256": bytes(native._report_digest(data)).hex(),
        "status": status,
        "recommendation": _ACTIONS[status],
        "patterns": list(aliases.values()),
        "verification": {
            "status": verification.status,
            "findings": findings,
            "gaps": list(verification.gaps),
        },
        "audit": {
            "status": audit_status,
            "overlays": overlays,
            "incomplete_pages": incomplete,
            "image_pages": images,
            "available": "overlay_audit" not in gaps,
        },
    }
    if pdf is not None:
        _write_pdf(report, pdf)
    if json_output is not None:
        Path(json_output).write_text(
            json.dumps(report, indent=2, allow_nan=False) + "\n", encoding="utf-8"
        )
    return report


def _label(x: int, y: int, value: str, size: int = 11, color: str = _INK) -> Text:
    return Text(1, x, y, value, font="Helvetica-Bold", size=size, color=color)


def _write_pdf(report: dict[str, Any], output: Any) -> None:
    check, audit = report["verification"], report["audit"]
    status = report["status"]
    color = _COLORS[status]
    matches = Counter(f["page"] or 0 for f in check["findings"])
    overlays = Counter(o["page"] for o in audit["overlays"])
    images, incomplete = set(audit["image_pages"]), set(audit["incomplete_pages"])
    pages = sorted(set(matches) | set(overlays) | images | incomplete)
    gaps = list(check["gaps"])
    if not audit["available"]:
        gaps.append("overlay_audit")
    if incomplete:
        gaps.append("incomplete overlay audit (see locations)")
    rows = 22
    total = 1 + (len(pages) + rows - 1) // rows
    if total > 501:
        raise ValueError("Too many affected pages for a PDF report. Request JSON only.")
    # Keep all source content out of the output, including annotations and metadata.
    with TemporaryDirectory() as directory:
        paper, rendered = Path(directory) / "paper.pdf", Path(directory) / "report.pdf"
        images_to_pdf(
            [_WHITE] * total, paper, page_size=(612, 792), orientation="portrait"
        )
        items: list[Any] = []
        bookmarks = []
        for sheet in range(1, total + 1):
            title = "Redaction review" if sheet == 1 else f"Locations  /  {sheet - 1}"
            bookmarks.append((1, title, sheet))
            items.extend(
                [
                    Rect(sheet, 0, 0, 612, 85, fill=_INK, stroke=None),
                    Text(
                        sheet,
                        32,
                        34,
                        "OZARU    /    DOCUMENT REVIEW",
                        size=10,
                        font="Helvetica-Bold",
                        color="#93e4cf",
                    ),
                    Text(
                        sheet,
                        32,
                        65,
                        title,
                        size=22,
                        font="Helvetica-Bold",
                        color="white",
                    ),
                    Text(
                        sheet,
                        580,
                        62,
                        f"{sheet} / {total}",
                        size=11,
                        align="right",
                        color="white",
                    ),
                    Rect(sheet, 32, 734, 580, 735, fill="#c9d5de", stroke=None),
                    Text(
                        sheet,
                        32,
                        754,
                        "SHA-256  " + report["sha256"],
                        size=9,
                        font="Courier",
                        color=_GRAY,
                    ),
                    Text(
                        sheet,
                        32,
                        773,
                        "UTC   " + report["created_utc"],
                        size=9,
                        color=_GRAY,
                    ),
                ]
            )
            if sheet == 1:
                items.extend(
                    [
                        _label(32, 133, status.upper(), 24, color),
                        TextArea(
                            1,
                            32,
                            154,
                            575,
                            201,
                            report["recommendation"],
                            size=13,
                            color=_INK,
                        ),
                    ]
                )
                for x, count, caption in [
                    (32, len(check["findings"]), "Rule matches"),
                    (220, len(audit["overlays"]), "Overlays"),
                    (408, len(images | incomplete), "Pages with gaps"),
                ]:
                    items.extend(
                        [
                            Rect(1, x, 213, x + 172, 291, fill="#edf3f7", stroke=None),
                            _label(x + 14, 249, str(count), 23),
                            _label(x + 14, 274, caption, 11, _GRAY),
                        ]
                    )
                items.extend(
                    [
                        _label(32, 335, "Text verification", 13),
                        _label(220, 335, check["status"], 13),
                        _label(32, 363, "Overlay audit", 13),
                        _label(220, 363, audit["status"], 13),
                        _label(32, 409, "Rules checked", 13),
                        TextArea(
                            1,
                            32,
                            422,
                            580,
                            503,
                            ", ".join(report["patterns"]),
                            size=11,
                            color=_GRAY,
                            fit=True,
                        ),
                        _label(32, 531, "Gaps in verification or audit", 13),
                        TextArea(
                            1,
                            32,
                            548,
                            580,
                            627,
                            ", ".join(gaps) or "None reported.",
                            size=11,
                            color=_GRAY,
                            fit=True,
                        ),
                        _label(32, 662, "Scope", 13),
                        TextArea(
                            1,
                            32,
                            676,
                            580,
                            727,
                            "Checks cover supported text sources and rectangular overlays. No OCR or inspection of "
                            "attachment contents or prior revisions. A negative scan cannot prove complete removal.",
                            size=11,
                            color=_GRAY,
                        ),
                    ]
                )
                continue
            for x, label in [
                (40, "PAGE"),
                (150, "MATCHES"),
                (260, "OVERLAYS"),
                (370, "REVIEW"),
            ]:
                items.append(
                    Text(
                        sheet,
                        x,
                        125,
                        label,
                        font="Helvetica-Bold",
                        color=_GRAY,
                        size=10,
                    )
                )
            start = (sheet - 2) * rows
            for i, page in enumerate(pages[start : start + rows]):
                y = 137 + 26 * i
                if i % 2 == 0:
                    items.append(
                        Rect(sheet, 32, y, 580, y + 26, fill="#edf3f7", stroke=None)
                    )
                flags = []
                if page in images:
                    flags.append("Images")
                if page in incomplete:
                    flags.append("Incomplete audit")
                for x, value in [
                    (40, str(page) if page else "Document"),
                    (150, str(matches[page])),
                    (260, str(overlays[page])),
                    (370, ", ".join(flags) or "Check findings"),
                ]:
                    items.append(Text(sheet, x, y + 17, value, size=11, color=_INK))
        draw(paper, rendered, items)
        set_bookmarks(rendered, output, bookmarks)
