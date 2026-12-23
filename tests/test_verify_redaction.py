"""Independent inspection of the saved file."""

import io
import json
import subprocess
import sys
from pathlib import Path

import ozaru
import pytest

ENGINE = Path(__file__).parents[1] / "crates/engine/tests"
PDF = ENGINE / "corpus/one-page.pdf"
EMAIL = "private@example.org"


def check(source, **kwargs):
    return ozaru.verify_redaction(source, patterns=["email"], **kwargs)


def test_saved_result_and_overlay(tmp_path):
    marked, covered, clean = [tmp_path / name for name in ("source.pdf", "covered.pdf", "clean.pdf")]
    ozaru.draw(PDF, marked, [ozaru.Text(1, 40, 180, EMAIL)])
    ozaru.draw(marked, covered, [ozaru.Rect(1, 30, 150, 300, 190, fill="black")])
    result = check(io.BytesIO(covered.read_bytes()))
    assert result.status == "failed" and not result.ok
    item, = result.findings
    assert (item.source, item.page, item.kind) == ("page_text", 1, "email")
    assert item.boxes == tuple(ozaru.search(covered, EMAIL)[0].boxes)
    assert EMAIL not in repr(result)
    ozaru.redact_sensitive(covered, clean, patterns=["email"])
    assert check(clean).status == "verified" and check(clean).ok
    # Replace the output after the edit. A stale redaction count cannot pass.
    clean.write_bytes(marked.read_bytes())
    assert check(clean).status == "failed"


def test_non_page_sources(tmp_path):
    path = PDF
    edits = [
        (ozaru.set_metadata, {"title": EMAIL}),
        (ozaru.set_bookmarks, [(1, EMAIL, 1)]),
        (ozaru.add_fields, [ozaru.TextField(1, "email", (50, 200, 290, 225), value=EMAIL)]),
        (ozaru.annotate, [ozaru.Note(1, 20, 20, EMAIL)]),
    ]
    for i, (edit, value) in enumerate(edits):
        out = tmp_path / f"{i}.pdf"
        edit(path, out, value)
        path = out
    result = check(path)
    assert {"metadata.title", "bookmarks.title", "form_fields.value", "annotations.contents"} <= {
        m.source for m in result.findings
    }
    assert result.status == "failed" and EMAIL not in repr(result)


def test_uninspected_contents_and_precedence(tmp_path):
    out = tmp_path / "doc.pdf"
    ozaru.add_attachment(PDF, out, "notes.txt", EMAIL.encode())
    result = check(out)
    assert result.status == "inconclusive" and "attachment_contents" in result.gaps
    ozaru.add_attachment(PDF, out, EMAIL, b"example")
    result = check(out)
    assert result.status == "failed" and "attachment_contents" in result.gaps
    ozaru.rotate(PDF, out, 90, incremental=True)
    assert "previous_revisions" in check(out).gaps
    ozaru.draw(PDF, out, [ozaru.Picture(1, 50, 50, ENGINE / "files/png/rgb8.png")])
    assert "image_pixels" in check(out).gaps
    assert check(b"not a PDF").status == "inconclusive"


def test_hidden_layers_and_encryption(tmp_path):
    layers = ENGINE / "files/layers/layers.pdf"
    result = ozaru.verify_redaction(layers, patterns=["marker=HIDDEN"])
    assert result.status == "failed"
    assert len([m for m in result.findings if m.source == "page_text"]) == 6
    locked = tmp_path / "locked.pdf"
    ozaru.encrypt(PDF, locked, user_password="test")
    with pytest.raises(ozaru.PasswordError):
        check(locked)
    assert check(locked, password="test").ok
    with pytest.raises(ValueError):
        ozaru.verify_redaction(b"invalid", patterns=["unknown"])


def test_cli_states_and_privacy(tmp_path):
    out = tmp_path / "review.pdf"

    def run(path, status, code):
        result = subprocess.run(
            [sys.executable, "-m", "ozaru", "verify-redaction", str(path), "--pattern", "email", "--json"],
            capture_output=True, check=False,
        )
        assert result.returncode == code
        assert json.loads(result.stdout)["status"] == status
        assert EMAIL.encode() not in result.stdout + result.stderr

    run(PDF, "verified", 0)
    ozaru.set_metadata(PDF, out, {"title": EMAIL})
    run(out, "failed", 1)
    ozaru.add_attachment(PDF, out, "notes.txt", EMAIL.encode())
    run(out, "inconclusive", 3)


def test_damaged_page_preserves_other_findings():
    damaged = Path(__file__).parent / "page_error.pdf"
    result = ozaru.verify_redaction(damaged, patterns=["marker=Factura"])
    assert result.status == "failed" and "page_text" in result.gaps
    assert any(f.page == 1 and f.source == "page_text" for f in result.findings)
    assert check(damaged).status == "inconclusive"
    with pytest.raises(ValueError, match="Incomplete"):
        ozaru.find_sensitive(damaged, patterns=["marker=Factura"])
