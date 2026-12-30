"""Sensitive candidates, geometry and privacy of CLI output."""

import json
import subprocess
import sys
from pathlib import Path

import ozaru
import pytest

ROOT = Path(__file__).parent.parent
PDF = ROOT / "tests/factura.pdf"


def test_patterns_and_geometry(tmp_path):
    path = tmp_path / "review.pdf"
    values = [
        ("email", "user+news@example.org"),
        ("phone", "+57 300 123 4567"),
        ("credit_card", "4111 1111 1111 1111"),
        ("ip", "192.0.2.1"),
        ("ip", "2001:db8::1"),
    ]
    ozaru.draw(PDF, path, [ozaru.Text(2, 60, 420 + i * 26, value) for i, (_, value) in enumerate(values)])
    found = ozaru.find_sensitive(path.read_bytes(), pages=[2, 2])
    assert [(m.kind, m.text) for m in found] == values
    for m in found:
        assert m.page == 2 and m.text not in repr(m)
        assert m.boxes == ozaru.search(path, m.text)[0].boxes
    doc = ozaru.open(path)
    assert doc[1].find_sensitive(patterns=["email"])[0].page == 2
    assert doc.find_sensitive(patterns=["credit_card"], pages=[2])[0].text == values[2][1]
    assert not doc.find_sensitive(patterns=["email"], pages=[1])
    with pytest.raises(IndexError):
        doc.find_sensitive(pages=[0])


def test_custom_id_and_cli(tmp_path):
    path = tmp_path / "review.pdf"
    ozaru.draw(PDF, path, [ozaru.Text(1, 50, 510, "CC-0123456789 and AB-42")])
    rules = ["co_id=CC-##########", "ref=??-##"]
    assert [(m.kind, m.text) for m in ozaru.find_sensitive(path, patterns=rules)] == [
        ("co_id", "CC-0123456789"), ("ref", "AB-42")
    ]
    run = subprocess.run(
        [sys.executable, "-m", "ozaru", "sensitive", str(path), "--pattern", rules[0], "--json"],
        check=True, capture_output=True,
    )
    assert b"0123456789" not in run.stdout + run.stderr
    row, = json.loads(run.stdout)
    assert row["kind"] == "co_id" and row["page"] == 1 and row["boxes"]


def test_hidden_layers():
    layers = ROOT / "crates/engine/tests/files/layers/layers.pdf"
    assert len(ozaru.find_sensitive(layers, patterns=["test=HIDDEN"])) == 6
    assert not ozaru.find_sensitive(layers, patterns=["test=HIDDEN"], hidden=False)


@pytest.mark.parametrize("rules", [[], ["bad"], ["phone", "phone"], ["x="], ["x=" + "#" * 129]])
def test_invalid_rules(rules):
    with pytest.raises(ValueError):
        ozaru.find_sensitive(PDF, patterns=rules)


def test_bulk_removes_overlapping_rules_without_nearby_text(tmp_path):
    source, out = tmp_path / "source.pdf", tmp_path / "out.pdf"
    ozaru.draw(PDF, source, [
        ozaru.Text(page, 48, 450, "Keep CC-1234567890 here and first@example.org end")
        for page in (1, 2)
    ])
    rules = ["co_id=CC-##########", "phone", "email"]
    with source.open("rb") as stream:
        result = ozaru.redact_sensitive(stream, out, patterns=rules, pages=[1], fill=None)
    assert result.by_kind == {"co_id": 1, "phone": 1, "email": 1}
    assert result.matches == 3 and result.areas == 2 and result.removed.glyphs > 0
    assert "1234567890" not in repr(result)
    assert not ozaru.find_sensitive(out, patterns=rules, pages=[1])
    assert len(ozaru.find_sensitive(out, patterns=rules, pages=[2])) == 3
    for word in ("Keep", "here", "and", "end"):
        assert ozaru.search(out, word, pages=[1])


def test_bulk_hidden_layer_and_no_match(tmp_path):
    layers = ROOT / "crates/engine/tests/files/layers/layers.pdf"
    output = tmp_path / "out.pdf"
    report = ozaru.redact_sensitive(layers, output, patterns=["secret=HIDDEN"])
    assert report.matches == 6
    assert not ozaru.search(output, "HIDDEN", hidden=True, case_sensitive=True)
    assert ozaru.search(output, "hidden", hidden=True, case_sensitive=True)
    unchanged = tmp_path / "unchanged.pdf"
    empty = ozaru.redact_sensitive(PDF.read_bytes(), unchanged, patterns=["id=ZZZZ-######"])
    assert empty.matches == empty.areas == 0 and empty.removed.empty
    assert ozaru.extract_text(unchanged) == ozaru.extract_text(PDF)


def test_bulk_password_and_errors_leave_source_untouched(tmp_path):
    source, locked, out = (tmp_path / name for name in ("a.pdf", "locked.pdf", "out.pdf"))
    ozaru.draw(PDF, source, [ozaru.Text(1, 40, 440, "Email sender@example.org")])
    ozaru.encrypt(source, locked, user_password="demo")
    original = locked.read_bytes()
    with locked.open("rb") as stream, pytest.raises(ValueError, match="different"):
        ozaru.redact_sensitive(stream, locked, password="demo")
    with pytest.raises(ozaru.PasswordError):
        ozaru.redact_sensitive(locked, out, patterns=["email"])
    with pytest.raises(ValueError):
        ozaru.redact_sensitive(locked, locked, password="demo")
    with pytest.raises(ValueError):
        ozaru.redact_sensitive(source, out, patterns=["invalid"])
    assert not out.exists() and locked.read_bytes() == original
    report = ozaru.redact_sensitive(locked, out, patterns=["email"], password="demo")
    assert report.matches == 1
    assert not ozaru.search(out, "sender@example.org", password="demo")


def test_bulk_cli_does_not_disclose_matches(tmp_path):
    path, out = tmp_path / "source.pdf", tmp_path / "result.pdf"
    ozaru.draw(PDF, path, [ozaru.Text(1, 48, 450, "Keep sender@example.org and 192.0.2.1")])
    run = subprocess.run(
        [sys.executable, "-m", "ozaru", "redact-sensitive", str(path), "-o", str(out),
         "--pattern", "email", "--json"],
        check=True, capture_output=True,
    )
    assert b"sender@example.org" not in run.stdout + run.stderr
    assert json.loads(run.stdout)["by_kind"] == {"email": 1}
    assert not ozaru.search(out, "sender@example.org") and ozaru.search(out, "192.0.2.1")


@pytest.mark.parametrize("prefix, value, suffix, kind", [
    ("https://", "192.0.2.1", ":443/demo", "ip"),
    ("Host ", "192.0.2.1", "...", "ip"),
    ("https://[", "2001:db8::1", "]:8443/demo", "ip"),
    ("Contact ", "user+news@example.org", "...", "email"),
    ("Call ", "+57 (300) 123-4567", ".", "phone"),
    ("Card ", "4111  1111  1111  1111", ".", "credit_card"),
])
def test_sensitive_boundaries_survive_round_trip(tmp_path, prefix, value, suffix, kind):
    source, clean = tmp_path / "source.pdf", tmp_path / "clean.pdf"
    base = ROOT / "crates/engine/tests/corpus/one-page.pdf"
    ozaru.draw(base, source, [ozaru.Text(1, 40, 150, prefix + value + suffix)])
    assert ozaru.verify_redaction(source).status == "failed"
    assert ozaru.redaction_report(source)["status"] == "failed"
    match, = ozaru.find_sensitive(source)
    assert (match.kind, match.text) == (kind, value)
    assert match.boxes == ozaru.search(source, value)[0].boxes
    assert ozaru.redact_sensitive(source, clean).by_kind == {kind: 1}
    text = ozaru.extract_text(clean)
    assert value not in text
    assert prefix.strip() in text and suffix in text
    assert ozaru.verify_redaction(clean).status == "verified"
    assert ozaru.redaction_report(clean)["status"] == "verified"


def test_ipv4_port_in_metadata_is_not_verified(tmp_path):
    path = tmp_path / "metadata.pdf"
    base = ROOT / "crates/engine/tests/corpus/one-page.pdf"
    ozaru.set_metadata(base, path, {"title": "https://192.0.2.1:443/demo"})
    result = ozaru.verify_redaction(path, patterns=["ip"])
    assert result.status == "failed"
    assert [(item.kind, item.source) for item in result.findings] == [("ip", "metadata.title")]
    assert "192.0.2.1" not in json.dumps(ozaru.redaction_report(path))
