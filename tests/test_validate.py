"""Validating: reading all of a PDF and reporting what is wrong with it."""

import json
import subprocess
import sys
from pathlib import Path

import pytest

import ozaru

FILES = Path(__file__).parent
SOUND = FILES / "factura.pdf"
DAMAGED = FILES / "page_error.pdf"  # page 3 can't be read


def test_a_sound_file_is_valid():
    report = ozaru.validate(SOUND)
    assert isinstance(report, ozaru.ValidationReport)
    assert report.ok
    assert report.issues == ()
    assert (report.version, report.pages) == ("1.4", 3)
    assert report.objects > 0
    assert not report.encrypted and not report.linearized
    assert "valid (0 errors, 0 warnings)" in report.summary()


def test_a_damaged_page_is_an_error_with_its_number():
    report = ozaru.validate(DAMAGED)
    assert not report.ok
    page = next(issue for issue in report.errors if issue.code == "DamagedPage")
    assert page.page == 3
    assert page.severity == "error"
    assert "page 3" in str(page)
    assert report.issues[: len(report.errors)] == report.errors


def test_linearized_files_are_recognized(tmp_path):
    out = tmp_path / "web.pdf"
    ozaru.compress(SOUND, out, linearize=True)
    assert ozaru.validate(out).linearized
    out.write_bytes(out.read_bytes() + b"% changed\n")
    report = ozaru.validate(out)
    assert not report.linearized
    assert report.ok
    assert [issue.code for issue in report.warnings] == ["LinearizationOutdated"]


def test_what_isnt_a_pdf_is_reported_not_raised():
    report = ozaru.validate(b"not a PDF")
    assert not report.ok
    assert report.errors[0].code == "CannotOpen"


def test_a_protected_pdf_needs_its_password(tmp_path):
    protected = tmp_path / "protected.pdf"
    ozaru.encrypt(SOUND, protected, user_password="secret")
    with pytest.raises(ozaru.PasswordError):
        ozaru.validate(protected)
    report = ozaru.validate(protected, password="secret")
    assert report.ok and report.encrypted


def test_the_command_exits_with_1_on_errors():
    ok = subprocess.run(
        [sys.executable, "-m", "ozaru", "validate", str(SOUND)], capture_output=True, text=True
    )
    assert ok.returncode == 0
    assert "valid" in ok.stdout
    bad = subprocess.run(
        [sys.executable, "-m", "ozaru", "validate", str(DAMAGED), "--json"], capture_output=True, text=True
    )
    assert bad.returncode == 1
    report = json.loads(bad.stdout)
    assert report["ok"] is False
    assert any(issue["code"] == "DamagedPage" for issue in report["issues"])
