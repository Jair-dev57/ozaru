"""Validating: reading all of a PDF and reporting what is wrong with it."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any, Literal


@dataclass(frozen=True)
class ValidationIssue:
    """A problem `validate` found."""

    severity: Literal["error", "warning"]
    """`"error"`: something a reader loses or may fail on. `"warning"`: outside the
    standard, but readers work around it without loss."""
    code: str
    """What kind of problem, such as `XrefRebuilt`, `DamagedStream` or `MissingObject`."""
    message: str
    """What is wrong, in words."""
    page: int | None = None
    """The page it is on, from 1, if it belongs to one."""
    object: int | None = None
    """The number of the object it is in, if known."""
    offset: int | None = None
    """Where it is, in bytes from the start of the file, if known."""

    def __str__(self) -> str:
        where = []
        if self.page is not None:
            where.append(f"page {self.page}")
        if self.object is not None and f"object {self.object}" not in self.message:
            where.append(f"object {self.object}")
        if self.offset is not None:
            where.append(f"byte {self.offset}")
        place = f" ({', '.join(where)})" if where else ""
        return f"{self.severity}: {self.message}{place} [{self.code}]"


@dataclass(frozen=True)
class ValidationReport:
    """What `validate` found."""

    version: str
    """The PDF version the file declares, such as `"1.7"`."""
    pages: int
    objects: int
    """Objects in its cross-reference data."""
    encrypted: bool
    linearized: bool
    """Linearized for fast web view, and its linearization dictionary matches the file."""
    issues: tuple[ValidationIssue, ...] = ()
    """The problems found: errors first."""

    @property
    def ok(self) -> bool:
        """No errors (warnings may remain)."""
        return not self.errors

    @property
    def errors(self) -> tuple[ValidationIssue, ...]:
        return tuple(issue for issue in self.issues if issue.severity == "error")

    @property
    def warnings(self) -> tuple[ValidationIssue, ...]:
        return tuple(issue for issue in self.issues if issue.severity == "warning")

    def summary(self) -> str:
        """A few lines for a person: the verdict, then each problem."""
        verdict = "valid" if self.ok else "not valid"
        counts = f"{len(self.errors)} errors, {len(self.warnings)} warnings"
        lines = [f"PDF {self.version}, {self.pages} pages: {verdict} ({counts})"]
        lines.extend(str(issue) for issue in self.issues)
        return "\n".join(lines)


def validate(path: Any, *, password: str | None = None) -> ValidationReport:
    """Read all of the PDF as a reader would and report what is wrong with it: its
    cross-reference data and every object, the data of every stream, references to
    objects that aren't there, the content of every page, every image and every
    font with its embedded program, and the linearization if it is linearized.

    Nothing is changed. A file that can't be opened as a PDF gives a report with
    one error, `CannotOpen`; one that needs a password raises `PasswordError`
    without the right `password`.
    """
    from . import ozaru as native

    try:
        version, pages, objects, encrypted, linearized, issues = native._validate(path, password)
    except native.PasswordError:
        raise
    except ValueError as error:
        issue = ValidationIssue("error", "CannotOpen", str(error))
        return ValidationReport("", 0, 0, False, False, (issue,))
    return ValidationReport(
        version,
        pages,
        objects,
        encrypted,
        linearized,
        tuple(ValidationIssue(*issue) for issue in issues),
    )
