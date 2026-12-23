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
