"""Checking a PDF against a standard that restricts it for a purpose: PDF/A, for
files kept for the long term, and PDF/UA, for files everyone can read."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any


@dataclass(frozen=True)
class ConformanceFailure:
    """A rule of the standard that the PDF breaks."""

    rule: str
    """The rule's name, such as `font-not-embedded` or `device-colour`."""
    message: str
    """What is wrong, in words."""
    count: int = 1
    """How many times the PDF breaks it so."""
    page: int | None = None
    """The first page where it does, from 1, if it is on a page."""
    object: int | None = None
    """The number of the first object where it does, if known."""
    clause: str = ""
    """The clause of the standard the rule comes from, such as `6.2.11.4.1`."""

    def __str__(self) -> str:
        where = []
        if self.page is not None:
            where.append(f"page {self.page}")
        if self.object is not None:
            where.append(f"object {self.object}")
        if self.count > 1:
            where.append(f"{self.count} times")
        place = f" ({', '.join(where)})" if where else ""
        rule = f"{self.rule}, {self.clause}" if self.clause else self.rule
        return f"{self.message}{place} [{rule}]"


@dataclass(frozen=True)
class ConformanceReport:
    """What checking a PDF against a standard found."""

    standard: str
    """The standard checked, such as `"PDF/A-2b"`."""
    claimed: str | None
    """The standard the PDF says it meets, in its metadata, if it says."""
    failures: tuple[ConformanceFailure, ...] = ()
    """Each rule broken, once, in the order found."""
    truncated: bool = False
    """Whether there were more different failures than a report keeps (1,000)."""

    @property
    def compliant(self) -> bool:
        """Whether the PDF breaks none of the rules checked."""
        return not self.failures

    def summary(self) -> str:
        """A few lines for a person: the verdict, then each failure."""
        claim = f", says {self.claimed}" if self.claimed else ", says no level"
        count = len(self.failures)
        rules = "rule" if count == 1 else "rules"
        verdict = "complies" if self.compliant else f"doesn't comply ({count} {rules} broken)"
        lines = [f"{self.standard}{claim}: {verdict}"]
        lines.extend(str(failure) for failure in self.failures)
        return "\n".join(lines)


def check_pdfa(path: Any, level: str | None = None, *, password: str | None = None) -> ConformanceReport:
    """Check the PDF against a level of PDF/A: `"1a"`, `"1b"`, `"2a"`, `"2b"`,
    `"2u"`, `"3a"`, `"3b"` or `"3u"` (also written `"PDF/A-2b"`). Without one,
    the level the PDF's metadata claims, or else PDF/A-2b.

    Nothing is changed. Raises `ValueError` for a level that isn't one of those,
    or a file that can't be opened, and `PasswordError` for a locked one.
    """
    from . import ozaru as native

    standard, claimed, truncated, failures = native._check_pdfa(path, level, password)
    return ConformanceReport(
        standard,
        claimed,
        tuple(ConformanceFailure(*failure) for failure in failures),
        truncated,
    )


def check_pdfua(path: Any, *, password: str | None = None) -> ConformanceReport:
    """Check the PDF against PDF/UA-1 (ISO 14289-1), the standard for PDFs that
    everyone can read, with a screen reader too: tagged, every piece of content
    in the tags or marked as an artifact, figures and links described, the
    language known, fonts embedded and mapped to Unicode.

    Nothing is changed. Raises `ValueError` for a file that can't be opened,
    and `PasswordError` for a locked one.
    """
    from . import ozaru as native

    standard, claimed, truncated, failures = native._check_pdfua(path, password)
    return ConformanceReport(
        standard,
        claimed,
        tuple(ConformanceFailure(*failure) for failure in failures),
        truncated,
    )
