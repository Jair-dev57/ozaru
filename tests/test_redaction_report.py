import hashlib
import io
import json
import subprocess
import sys
from pathlib import Path

import ozaru
import pytest
from ozaru._comparison_report import _WHITE

PDF = Path(__file__).parents[1] / "crates/engine/tests/corpus/one-page.pdf"


def cli(path, *args):
    return subprocess.run(
        [sys.executable, "-m", "ozaru", "redaction-report", str(path), *args],
        capture_output=True,
        check=False,
        text=True,
    )


def test_reports_share_snapshot_and_hide_values(tmp_path):
    path = tmp_path / "private-file.pdf"
    pdf, output = tmp_path / "review.pdf", tmp_path / "review.json"
    ozaru.draw(
        PDF,
        path,
        [
            ozaru.Text(1, 50, 180, "private@example.org"),
            ozaru.Rect(1, 45, 150, 240, 190, fill="black", stroke=None),
        ],
    )
    data = path.read_bytes()
    report = ozaru.redaction_report(
        io.BytesIO(data),
        patterns=["email", "secretname=private"],
        pdf=pdf,
        json_output=output,
    )
    assert json.loads(output.read_text()) == report
    assert report["status"] == "failed"
    assert report["audit"]["status"] == "suspicious"
    assert report["audit"]["overlays"][0]["page"] == 1
    assert {item["kind"] for item in report["verification"]["findings"]} == {
        "email",
        "custom_1",
    }
    text = ozaru.extract_text(pdf)
    assert report["sha256"] == hashlib.sha256(data).hexdigest()
    assert report["sha256"] in text and report["created_utc"] in text
    assert ozaru.page_count(pdf) == 2
    for token in ("private", "example.org", "secretname"):
        assert token not in text + output.read_text()
        assert token.encode() not in pdf.read_bytes()
    result = cli(path, "--pdf", pdf, "--json", output, "--pattern", "ip")
    assert result.returncode == 1 and result.stdout == "suspicious\n"
    assert json.loads(output.read_text())["status"] == "suspicious"
    assert "SUSPICIOUS" in ozaru.extract_text(pdf)


def test_status_and_gaps(tmp_path):
    result = cli(PDF, "--pattern", "email")
    assert result.returncode == 0 and json.loads(result.stdout)["status"] == "verified"
    path = tmp_path / "file.pdf"
    ozaru.add_attachment(PDF, path, "notes.txt", b"secret")
    result = cli(path, "--pattern", "email")
    assert result.returncode == 3
    assert "attachment_contents" in json.loads(result.stdout)["verification"]["gaps"]
    ozaru.set_metadata(PDF, path, {"title": "private@example.org"})
    result = cli(path, "--pattern", "email")
    assert result.returncode == 1 and "private" not in result.stdout
    assert (
        json.loads(result.stdout)["verification"]["findings"][0]["source"]
        == "metadata.title"
    )
    report = ozaru.redaction_report(b"invalid")
    assert report["status"] == "inconclusive" and not report["audit"]["available"]


def test_password_and_aliases(tmp_path):
    path = tmp_path / "locked.pdf"
    ozaru.encrypt(PDF, path, user_password="secret")
    data = path.read_bytes()
    with pytest.raises(ozaru.PasswordError):
        ozaru.redaction_report(path)
    assert (
        ozaru.redaction_report(data, password="secret", patterns=["email"])["status"]
        == "verified"
    )
    alias = tmp_path / "alias"
    alias.hardlink_to(path)
    with path.open("rb") as stream, pytest.raises(ValueError, match="different paths"):
        ozaru.redaction_report(stream, json_output=alias)
    with pytest.raises(ValueError, match="different paths"):
        ozaru.redaction_report(path, pdf=path)
    with pytest.raises(ValueError, match="different paths"):
        ozaru.redaction_report(PDF, pdf=alias, json_output=path)
    assert data == path.read_bytes()


def test_location_pagination(tmp_path):
    path, pdf = tmp_path / "images.pdf", tmp_path / "review.pdf"
    ozaru.images_to_pdf([_WHITE] * 23, path)
    report = ozaru.redaction_report(path, pdf=pdf)
    assert report["status"] == "inconclusive"
    assert len(report["audit"]["image_pages"]) == 23
    assert ozaru.page_count(pdf) == 3
    assert "Locations  /  2" in ozaru.extract_text(pdf)
