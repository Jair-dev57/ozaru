"""Review a saved PDF independently of the edit operation."""

from __future__ import annotations

import warnings
from collections.abc import Iterator, Sequence
from dataclasses import dataclass
from typing import Any, Literal

from . import ozaru as native
from ._redact import _snapshot
from ._validate import validate


@dataclass(frozen=True)
class RedactionFinding:
    """A pattern and its location, without the matched value."""

    kind: str
    source: str
    page: int | None = None
    boxes: tuple[tuple[float, float, float, float], ...] = ()


@dataclass(frozen=True)
class RedactionVerification:
    """Results for the requested patterns and the supported text sources."""

    findings: tuple[RedactionFinding, ...]
    gaps: tuple[str, ...]

    @property
    def status(self) -> Literal["verified", "failed", "inconclusive"]:
        if self.findings:
            return "failed"
        return "inconclusive" if self.gaps else "verified"

    @property
    def ok(self) -> bool:
        return self.status == "verified"


def _strings(value: Any) -> Iterator[str]:
    if isinstance(value, str):
        if value:
            yield value
    elif isinstance(value, (tuple, list)):
        for item in value:
            yield from _strings(item)


def _objects(doc: Any, source: str) -> Iterator[Any]:
    if source == "metadata":
        yield doc.metadata
    elif source == "tags":
        stack = list(doc.tags)
        while stack:
            item = stack.pop()
            stack.extend(item.children)
            yield item
    else:
        yield from getattr(doc, source)


_PROPERTIES = {
    "metadata": ("title", "author", "subject", "keywords", "creator", "producer", "xmp"),
    "bookmarks": ("title", "uri"),
    "form_fields": ("name", "value", "default_value", "options"),
    "annotations": ("contents", "name", "author", "subject", "uri"),
    "tags": ("title", "alt", "actual_text", "expansion", "text"),
    "attachments": ("name", "filename", "description"),
    "named_destinations": ("name",),
    "layers": ("name",),
}


def verify_redaction(
    path: Any, *, patterns: Sequence[str] | None = None, password: str | None = None
) -> RedactionVerification:
    """Reopen the saved PDF and look for residual matches, including hidden layers.

    A verified result is limited to these rules and the readable text sources.
    Attachment payloads, image pixels and prior revisions require separate review.
    """
    if isinstance(patterns, str):
        raise TypeError("Pass a sequence of pattern names")
    rules = None if patterns is None else list(patterns)
    native._sensitive_properties([], rules)  # Reject invalid rules even for an unreadable file.
    data = _snapshot(path)
    validation = validate(data, password=password)
    if not validation.pages:
        return RedactionVerification((), ("unreadable_document",))
    gaps = set()
    if validation.errors:
        gaps.add("document_errors")
    findings = []
    try:
        doc = native.open(data, password=password)
    except native.PasswordError:
        raise
    except ValueError:
        return RedactionVerification((), ("unreadable_document",))
    try:
        gaps.update(native._redaction_gaps(data, password))
    except ValueError:
        gaps.add("structure")
    try:
        matches, incomplete = native._verify_page_text(data, rules, password)
        if incomplete:
            gaps.add("page_text")
        for match in matches:
            findings.append(RedactionFinding(match.kind, "page_text", match.page, tuple(match.boxes)))
    except ValueError:
        gaps.add("page_text")

    # Bound secondary data independently of the page scanner. Do not turn a
    # failed or truncated inspection into an empty successful result.
    budget = 16 * 1024 * 1024
    remaining = 100_000
    with warnings.catch_warnings():
        warnings.simplefilter("error", native.PageWarning)
        for source, fields in _PROPERTIES.items():
            try:
                for obj in _objects(doc, source):
                    if source == "attachments":
                        gaps.add("attachment_contents")
                    remaining -= 1
                    if remaining < 0:
                        gaps.add("property_limit")
                        return RedactionVerification(tuple(findings), tuple(sorted(gaps)))
                    for field in fields:
                        for value in _strings(getattr(obj, field)):
                            budget -= len(value)
                            if budget < 0 or len(findings) >= 100_000:
                                gaps.add("property_limit")
                                return RedactionVerification(tuple(findings), tuple(sorted(gaps)))
                            kinds, = native._sensitive_properties([value], rules)
                            for kind in kinds:
                                findings.append(RedactionFinding(kind, f"{source}.{field}", getattr(obj, "page", None)))
            except (ValueError, native.PageWarning):
                gaps.add(source)
    return RedactionVerification(tuple(findings), tuple(sorted(gaps)))
