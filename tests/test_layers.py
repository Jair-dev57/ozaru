"""Layers (optional content): read, followed, shown and hidden."""

import json
import subprocess
import sys
from pathlib import Path

import pytest

import ozaru

LAYERS = Path(__file__).parent.parent / "crates" / "engine" / "tests" / "files" / "layers" / "layers.pdf"


def test_the_layers_are_listed():
    found = ozaru.layers(LAYERS)
    assert [layer.name for layer in found] == ["Layer one", "Layer two", "Design"]
    assert [layer.visible for layer in found] == [True, False, False]
    assert found[0].locked and found[2].intents == ["Design"]
    assert repr(found[1]) == 'Layer(name="Layer two", visible=False)'
    assert ozaru.open(LAYERS).layers[0].name == "Layer one"
    assert ozaru.layers(Path(__file__).parent.parent / "crates" / "engine" / "tests" / "files" / "report-flate.pdf") == []


def test_what_a_layer_hides_isnt_read():
    text = ozaru.extract_text(LAYERS)
    assert "shown layer one" in text and "HIDDEN" not in text
    assert ozaru.search(LAYERS, "HIDDEN", case_sensitive=True) == []
    # Seven hidden lines, one of them with an `/ActualText` that reads "x".
    assert len(ozaru.search(LAYERS, "HIDDEN", case_sensitive=True, hidden=True)) == 6
    assert len(ozaru.open(LAYERS).search("HIDDEN layer two", hidden=True)) == 1


def test_layers_are_shown_and_hidden(tmp_path):
    out = tmp_path / "shown.pdf"
    ozaru.set_layers(LAYERS, out, show="Layer two", hide=["Layer one"])
    assert [layer.visible for layer in ozaru.layers(out)] == [False, True, False]
    text = ozaru.extract_text(out)
    assert "HIDDEN layer two" in text and "shown layer one" not in text

    ozaru.open(out).set_layers(tmp_path / "all.pdf", show=["Layer one", "Design"], incremental=True)
    assert (tmp_path / "all.pdf").read_bytes().startswith(out.read_bytes())
    assert all(layer.visible for layer in ozaru.layers(tmp_path / "all.pdf"))

    with pytest.raises(ValueError, match='no layer "Nope"; it has "Layer one"'):
        ozaru.set_layers(LAYERS, out, hide="Nope")
    with pytest.raises(ValueError, match="both shown and hidden"):
        ozaru.set_layers(LAYERS, out, show="Design", hide="Design")


def test_a_redaction_reaches_hidden_layers(tmp_path):
    out = tmp_path / "redacted.pdf"
    assert ozaru.redact_text(LAYERS, out, "HIDDEN layer two") == 1
    ozaru.set_layers(out, tmp_path / "all.pdf", show=["Layer two", "Design"])
    text = ozaru.extract_text(tmp_path / "all.pdf")
    assert "HIDDEN layer two" not in text and "HIDDEN design layer" in text


def test_the_command_line(tmp_path):
    def run(*args):
        command = [sys.executable, "-X", "utf8", "-m", "ozaru", "layers", *map(str, args)]
        return subprocess.run(command, capture_output=True, encoding="utf-8", check=True).stdout

    assert run(LAYERS).splitlines() == ["shown\tLayer one", "hidden\tLayer two", "hidden\tDesign"]
    assert json.loads(run(LAYERS, "--json"))[2] == {
        "name": "Design", "visible": False, "locked": False, "intents": ["Design"],
    }
    run(LAYERS, "--show", "Design", "-o", tmp_path / "out.pdf")
    assert ozaru.layers(tmp_path / "out.pdf")[2].visible
