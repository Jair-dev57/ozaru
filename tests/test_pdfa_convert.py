"""Converting the files of crates/engine/tests/corpus/pdfa.py to PDF/A."""

import json
import subprocess
import sys
from pathlib import Path

import pytest

import ozaru

FILES = Path(__file__).parent.parent / "crates" / "engine" / "tests" / "files"
PDFA = FILES / "pdfa"


def test_a_file_is_made_pdfa(tmp_path):
    output = tmp_path / "out.pdf"
    conversion = ozaru.convert_to_pdfa(PDFA / "font-not-embedded.pdf", output)
    assert conversion.standard == "PDF/A-2b"
    assert conversion.compliant and conversion.report.compliant
    assert conversion.changes == {"metadata": 1, "fonts-embedded": 1}
    assert conversion.summary() == "Changed: metadata, fonts-embedded\nPDF/A-2b, says PDF/A-2b: complies"
    # The file written says so, and reads the same.
    assert ozaru.check_pdfa(output).compliant
    before = ozaru.Document(PDFA / "font-not-embedded.pdf")[0].text
    assert ozaru.Document(output)[0].text == before


def test_each_level_is_written(tmp_path):
    for level, standard in [("1b", "PDF/A-1b"), ("2u", "PDF/A-2u"), ("PDF/A-3b", "PDF/A-3b")]:
        output = tmp_path / f"{level.replace('/', '')}.pdf"
        conversion = ozaru.convert_to_pdfa(PDFA / "pdfa-2b.pdf", output, level)
        assert conversion.standard == standard and conversion.compliant, conversion.summary()
        assert ozaru.check_pdfa(output).claimed == standard
    assert (tmp_path / "1b.pdf").read_bytes().startswith(b"%PDF-1.4\n")


def test_what_cant_be_fixed_is_reported(tmp_path):
    conversion = ozaru.convert_to_pdfa(PDFA / "transparency.pdf", tmp_path / "out.pdf", "1b")
    assert not conversion.compliant
    assert [f.rule for f in conversion.report.failures] == ["transparency"]
    assert "doesn't comply (1 rule broken)" in conversion.summary()


def test_scripts_signatures_and_lzw_are_taken_out(tmp_path):
    for name, change in [("action", "actions"), ("signature", "signatures"), ("lzw-data", "lzw")]:
        conversion = ozaru.convert_to_pdfa(PDFA / f"{name}.pdf", tmp_path / f"{name}.pdf")
        assert conversion.changes[change] == 1 and conversion.compliant, name


def test_the_original_is_not_changed(tmp_path):
    source = tmp_path / "in.pdf"
    source.write_bytes((PDFA / "action.pdf").read_bytes())
    before = source.read_bytes()
    ozaru.convert_to_pdfa(source, tmp_path / "out.pdf")
    assert source.read_bytes() == before


def test_bytes_can_be_converted(tmp_path):
    data = (PDFA / "device-colour.pdf").read_bytes()
    conversion = ozaru.convert_to_pdfa(data, tmp_path / "out.pdf")
    assert conversion.changes["output-intent"] == 1 and conversion.compliant


def test_a_bad_level_is_refused(tmp_path):
    with pytest.raises(ValueError, match="1a, 1b, 2a"):
        ozaru.convert_to_pdfa(PDFA / "pdfa-2b.pdf", tmp_path / "out.pdf", "4")
    assert not (tmp_path / "out.pdf").exists()


def test_the_command_line_converts(tmp_path):
    output = tmp_path / "out.pdf"
    run = subprocess.run(
        [sys.executable, "-m", "ozaru", "to-pdfa", str(PDFA / "font-not-embedded.pdf"), "-o", str(output)],
        capture_output=True,
        text=True,
    )
    assert run.returncode == 0, run.stderr
    assert run.stdout.splitlines() == [
        str(output),
        "Changed: metadata, fonts-embedded",
        "PDF/A-2b, says PDF/A-2b: complies",
    ]
    run = subprocess.run(
        [sys.executable, "-m", "ozaru", "to-pdfa", str(PDFA / "transparency.pdf"), "-o", str(output),
         "--level", "1b", "--json"],
        capture_output=True,
        text=True,
    )
    # 1 when what was written still doesn't comply.
    assert run.returncode == 1
    data = json.loads(run.stdout)
    assert data["standard"] == "PDF/A-1b" and not data["compliant"]
    assert data["report"]["failures"][0]["rule"] == "transparency"
