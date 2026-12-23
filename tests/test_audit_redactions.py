"""Geometry and paint order, without exposing covered values."""

import json
import subprocess
import sys
from pathlib import Path

import ozaru
import pytest

FILES = Path(__file__).parent
PDF = FILES / "factura.pdf"
SECRET = "Example 4289"


def covered(out, *, color="black", opacity=1.0, behind=False):
    text = ozaru.Text(2, 70, 460, SECRET)
    rect = ozaru.Rect(2, 60, 435, 200, 470, fill=color, stroke=None, opacity=opacity)
    ozaru.draw(PDF, out, [rect, text] if behind else [text, rect])


@pytest.mark.parametrize("color,rgb", [("black", (0, 0, 0)), ("white", (255, 255, 255))])
def test_overlay_geometry_and_scope(tmp_path, color, rgb):
    path = tmp_path / "covered.pdf"
    covered(path, color=color)
    audit = ozaru.audit_redactions(path.read_bytes())
    assert audit.status == "suspicious"
    overlay, = audit.overlays
    assert overlay.bbox == pytest.approx((60, 435, 200, 470), abs=0.01)
    assert overlay.color == rgb and overlay.page == 2
    assert overlay.glyphs == 11 and overlay.unmapped == 0
    assert not hasattr(overlay, "text")
    doc = ozaru.open(path)
    assert doc[1].audit_redactions().status == "suspicious"
    assert doc.audit_redactions(pages=[1]).status == "no_overlays_found"
    assert len(doc.audit_redactions(pages=[2, 2]).overlays) == 1
    with pytest.raises(IndexError):
        doc.audit_redactions(pages=[0])
    with pytest.raises(ValueError):
        doc.audit_redactions(pages=[])


def test_background_transparency_and_real_redaction(tmp_path):
    path = tmp_path / "sample.pdf"
    covered(path, behind=True)
    assert not ozaru.audit_redactions(path).overlays
    covered(path, opacity=0.4)
    assert not ozaru.audit_redactions(path).overlays
    ozaru.draw(PDF, path, [ozaru.Text(2, 70, 460, SECRET)])
    removed = tmp_path / "removed.pdf"
    ozaru.redact_text(path, removed, SECRET)
    assert not ozaru.search(removed, SECRET)
    assert ozaru.audit_redactions(removed).status == "no_overlays_found"


def test_gaps_and_password(tmp_path):
    damaged = ozaru.audit_redactions(FILES / "page_error.pdf")
    assert damaged.status == "inconclusive" and 3 in damaged.incomplete_pages
    out = tmp_path / "picture.pdf"
    png = FILES.parent / "crates/engine/tests/files/png/rgb8.png"
    ozaru.draw(PDF, out, [ozaru.Picture(1, 50, 50, png)])
    result = ozaru.audit_redactions(out)
    assert result.status == "inconclusive" and result.image_pages == [1]
    locked = tmp_path / "locked.pdf"
    covered(out)
    ozaru.encrypt(out, locked, user_password="password")
    with pytest.raises(ozaru.PasswordError):
        ozaru.audit_redactions(locked)
    assert ozaru.audit_redactions(locked, password="password").status == "suspicious"


def test_cli_privacy_and_status(tmp_path):
    path = tmp_path / "covered.pdf"
    covered(path)
    for source, code in [(PDF, 0), (path, 1), (FILES / "page_error.pdf", 3)]:
        run = subprocess.run(
            [sys.executable, "-m", "ozaru", "audit-redactions", str(source), "--json"],
            capture_output=True, check=False,
        )
        assert run.returncode == code
        assert SECRET.encode() not in run.stdout + run.stderr
        assert json.loads(run.stdout)["status"] == ozaru.audit_redactions(source).status
