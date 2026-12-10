"""PDF/UA checks on the files of crates/engine/tests/corpus/pdfua.py."""

import json
import subprocess
import sys
from pathlib import Path

import pytest

import ozaru

FILES = Path(__file__).parent.parent / "crates" / "engine" / "tests" / "files"
PDFUA = FILES / "pdfua"


def test_an_accessible_file_passes():
    report = ozaru.check_pdfua(PDFUA / "pdfua.pdf")
    assert report.standard == "PDF/UA-1" and report.claimed == "PDF/UA-1"
    assert report.compliant
    assert report.summary() == "PDF/UA-1, says PDF/UA-1: complies"


@pytest.mark.parametrize(
    ("name", "clause"),
    [
        ("figure-alt", "7.3"),
        ("untagged-content", "7.1"),
        ("language", "7.2"),
        ("headings", "7.4"),
        ("tab-order", "7.18.3"),
        ("table-headers", "7.5"),
    ],
)
def test_each_rule_says_its_clause(name, clause):
    report = ozaru.check_pdfua(PDFUA / f"{name}.pdf")
    assert not report.compliant
    assert {(f.rule, f.clause) for f in report.failures} == {(name, clause)}


def test_a_failure_says_where():
    (failure,) = ozaru.check_pdfua(PDFUA / "figure-alt.pdf").failures
    assert failure == ozaru.ConformanceFailure(
        "figure-alt", "A figure has no alternate description (/Alt) or actual text", 1, None, 24, "7.3"
    )
    assert str(failure) == "A figure has no alternate description (/Alt) or actual text (object 24) [figure-alt, 7.3]"


def test_an_untagged_file_fails():
    report = ozaru.check_pdfua(FILES / "pdfa" / "pdfa-2b.pdf")
    rules = {f.rule for f in report.failures}
    assert {"not-tagged", "structure-tree", "untagged-content", "pdfua-identification"} <= rules
    assert report.claimed is None


def test_the_command():
    run = [sys.executable, "-m", "ozaru", "pdfua"]
    ok = subprocess.run([*run, str(PDFUA / "pdfua.pdf")], capture_output=True, text=True)
    assert ok.returncode == 0 and ok.stdout == "PDF/UA-1, says PDF/UA-1: complies\n"
    bad = subprocess.run([*run, "--json", str(PDFUA / "tab-order.pdf")], capture_output=True, text=True)
    assert bad.returncode == 1
    found = json.loads(bad.stdout)
    assert found["compliant"] is False
    assert (found["failures"][0]["rule"], found["failures"][0]["clause"]) == ("tab-order", "7.18.3")
