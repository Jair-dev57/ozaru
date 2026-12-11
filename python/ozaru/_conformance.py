"""Checking a PDF against a standard that restricts it for a purpose: PDF/A, for
files kept for the long term, and PDF/UA, for files everyone can read. And
converting a PDF to PDF/A."""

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


@dataclass(frozen=True)
class PdfaConversion:
    """What converting a PDF to PDF/A did, and the check of the file written."""

    standard: str
    """The level converted to, such as `"PDF/A-2b"`."""
    changes: dict[str, int]
    """What was changed, by kind, in the order first done: `fonts-embedded`,
    `actions`, `output-intent`... and how many times."""
    report: ConformanceReport
    """The check of the file written: what the conversion couldn't fix."""

    @property
    def compliant(self) -> bool:
        """Whether the file written breaks none of the rules checked."""
        return self.report.compliant

    def summary(self) -> str:
        """A few lines for a person: what was changed, then the check."""
        if self.changes:
            changed = ", ".join(
                name if count == 1 else f"{name} ({count})" for name, count in self.changes.items()
            )
        else:
            changed = "nothing"
        return f"Changed: {changed}\n{self.report.summary()}"


def convert_to_pdfa(
    path: Any, output: Any, level: str = "2b", *, password: str | None = None
) -> PdfaConversion:
    """Convert the PDF to a level of PDF/A (`"1b"`, `"2b"`, `"3b"`, `"2u"`...,
    `"2b"` by default) and save it to `output`; the original isn't changed.

    The pages look as they did. The conversion writes the XMP metadata that says
    the level, adds an sRGB output intent, embeds Helvetica, Times and Courier
    (and Arial, Times New Roman, Courier New) when they aren't, takes out what
    PDF/A forbids (JavaScript and other actions, additional actions, attachments
    it doesn't allow, transfer functions, hidden annotations, signatures that
    would no longer be valid...), compresses LZW streams with Flate, and sets the
    flags annotations need. What it can't fix (transparency in PDF/A-1, fonts
    it doesn't have, missing tags at level a) is left as it is: `report`, the
    check of the file written, says what remains.

    Raises `ValueError` for a level that isn't one of those, or a file that
    can't be opened, and `PasswordError` for a locked one.
    """
    from . import ozaru as native

    changes, (standard, claimed, truncated, failures) = native._convert_to_pdfa(
        path, output, level, password
    )
    report = ConformanceReport(
        standard,
        claimed,
        tuple(ConformanceFailure(*failure) for failure in failures),
        truncated,
    )
    return PdfaConversion(standard, dict(changes), report)
