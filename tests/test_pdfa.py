"""PDF/A checks on the files of crates/engine/tests/corpus/pdfa.py."""

import json
import subprocess
import sys
from pathlib import Path

import pytest

import ozaru

FILES = Path(__file__).parent.parent / "crates" / "engine" / "tests" / "files"
PDFA = FILES / "pdfa"


def test_a_pdfa_file_complies():
    report = ozaru.check_pdfa(PDFA / "pdfa-2b.pdf")
    assert report.standard == "PDF/A-2b" and report.claimed == "PDF/A-2b"
    assert report.compliant and report.failures == () and not report.truncated
    assert report.summary() == "PDF/A-2b, says PDF/A-2b: complies"
    assert ozaru.check_pdfa(PDFA / "pdfa-1b.pdf").compliant


def test_each_failure_says_what_and_where():
    report = ozaru.check_pdfa(PDFA / "font-not-embedded.pdf")
    assert not report.compliant
    (failure,) = report.failures
    assert failure == ozaru.ConformanceFailure(
        "font-not-embedded", "The font Helvetica isn't embedded", 1, 1, 5, "6.2.11.4.1"
    )
    assert str(failure) == "The font Helvetica isn't embedded (page 1, object 5) [font-not-embedded, 6.2.11.4.1]"
    assert "doesn't comply (1 rules broken)" in report.summary()


def test_failures_say_their_clause_in_each_part():
    # The same rule has another number in part 1 than in parts 2 and 3.
    clauses = {f.rule: f.clause for f in ozaru.check_pdfa(PDFA / "font-not-embedded.pdf", "1b").failures}
    assert clauses["font-not-embedded"] == "6.3.4"
    (failure,) = ozaru.check_pdfa(PDFA / "implicit-gray.pdf").failures
    assert (failure.rule, failure.clause) == ("device-colour", "6.2.4.3")
    assert "DeviceGray" in failure.message


def test_a_level_can_be_asked_for():
    assert [f.rule for f in ozaru.check_pdfa(PDFA / "transparency.pdf", "PDF/A-1b").failures] == ["transparency"]
    report = ozaru.check_pdfa(PDFA / "pdfa-2b.pdf", "2a")
    assert report.standard == "PDF/A-2a"
    assert [f.rule for f in report.failures] == ["pdfa-identification", "not-tagged"]
    with pytest.raises(ValueError, match="isn't a level of PDF/A"):
        ozaru.check_pdfa(PDFA / "pdfa-2b.pdf", "1u")


def test_a_file_that_claims_nothing():
    report = ozaru.check_pdfa(FILES / "report-flate.pdf")
    assert report.standard == "PDF/A-2b" and report.claimed is None
    assert "pdfa-identification" in [f.rule for f in report.failures]


def test_the_command():
    run = [sys.executable, "-m", "ozaru", "pdfa"]
    ok = subprocess.run([*run, str(PDFA / "pdfa-2b.pdf")], capture_output=True, text=True)
    assert ok.returncode == 0 and ok.stdout == "PDF/A-2b, says PDF/A-2b: complies\n"
    bad = subprocess.run([*run, "--json", str(PDFA / "lzw.pdf")], capture_output=True, text=True)
    assert bad.returncode == 1
    found = json.loads(bad.stdout)
    assert found["compliant"] is False and found["failures"][0]["rule"] == "lzw"
    level = subprocess.run([*run, "--level", "1b", str(PDFA / "pdfa-2b.pdf")], capture_output=True, text=True)
    assert level.returncode == 1 and "[pdfa-identification, 6.7.11]" in level.stdout
