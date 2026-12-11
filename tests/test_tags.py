"""Tags (the structure tree): read with each element's text."""

import json
import subprocess
import sys
from pathlib import Path

import pytest

import ozaru

FILES = Path(__file__).parent.parent / "crates" / "engine" / "tests" / "files"
TAGGED = FILES / "tags" / "tagged.pdf"


def test_the_tree_is_read():
    roots = ozaru.tags(TAGGED)
    assert [root.kind for root in roots] == ["Document"]
    parts = roots[0].children
    assert [part.kind for part in parts] == ["H1", "P", "Figure", "Table", "L", "Link", "Span", "Span", "P"]
    heading = parts[0]
    assert (heading.tag, heading.title, heading.text) == ("Heading1", "Title", "Annual report")
    assert parts[1].language == "en-US"
    assert parts[2].alt == "A blue square, the logo"
    # Its `/ActualText` is on the page content, not on the element.
    assert parts[6].actual_text is None and parts[6].text == "ozaru"
    assert parts[7].expansion == "Universal Accessibility"
    assert parts[8].pages == [2] and roots[0].pages == [1, 2]
    assert repr(heading) == 'Tag(kind="H1", text="Annual report")'
    assert ozaru.open(TAGGED).tags[0].kind == "Document"


def test_the_text_follows_the_tags():
    table = ozaru.tags(TAGGED)[0].children[3]
    assert table.text == "Name\tAmount\nAda\t42"
    assert [cell.text for cell in table.children[1].children] == ["Ada", "42"]
    # The paragraph is drawn in the other order; its tags put it right.
    paragraph = ozaru.tags(TAGGED)[0].children[1]
    assert paragraph.text == "First piece of the paragraph, Second piece of the paragraph."


def test_a_file_without_tags_has_none():
    assert ozaru.tags(FILES / "report-flate.pdf") == []


def test_the_command_prints_the_tree():
    run = [sys.executable, "-m", "ozaru", "tags"]
    out = subprocess.run([*run, str(TAGGED)], capture_output=True, text=True, check=True).stdout
    lines = out.splitlines()
    assert lines[0] == "Document"
    assert lines[1] == "  H1 (Heading1)\tAnnual report"
    assert "  Figure #1\t[alt: A blue square, the logo]" in lines
    tree = json.loads(subprocess.run([*run, "--json", str(TAGGED)], capture_output=True, text=True, check=True).stdout)
    assert tree[0]["children"][0]["tag"] == "Heading1"
    empty = subprocess.run([*run, str(FILES / "report-flate.pdf")], capture_output=True, text=True, check=True).stdout
    assert empty == "No tags.\n"


def test_tags_are_changed(tmp_path):
    out = tmp_path / "out.pdf"
    document = ozaru.tags(TAGGED)[0]
    heading, figure = document.children[0], document.children[2]
    ozaru.set_tags(
        TAGGED,
        out,
        {figure: {"alt": "El logo azul", "language": "es"}, heading: {"title": None}},
        language="es-ES",
    )
    changed = ozaru.tags(out)[0].children
    assert changed[2].alt == "El logo azul" and changed[2].language == "es"
    assert changed[0].title is None and changed[0].text == "Annual report"
    # Pairs work too, and so does the method, keeping what was there.
    ozaru.open(TAGGED).set_tags(out, [(figure, {"alt": "Logo"})], incremental=True)
    assert ozaru.tags(out)[0].children[2].alt == "Logo"
    assert ozaru.open(out).page_count == 2


def test_wrong_changes_are_refused(tmp_path):
    out = tmp_path / "out.pdf"
    figure = ozaru.tags(TAGGED)[0].children[2]
    with pytest.raises(ValueError, match='no "colour"'):
        ozaru.set_tags(TAGGED, out, {figure: {"colour": "blue"}})
    with pytest.raises(TypeError):
        ozaru.set_tags(TAGGED, out, {"Figure": {"alt": "x"}})
    # A tag read from another file isn't taken for one of this.
    with pytest.raises(ValueError, match="isn't one of this PDF"):
        ozaru.set_tags(FILES / "report-flate.pdf", out, {figure: {"alt": "x"}})
    assert figure == ozaru.tags(TAGGED)[0].children[2]
    assert len({figure, ozaru.tags(TAGGED)[0].children[2]}) == 1


def test_split_and_merge_keep_the_tags(tmp_path):
    second = tmp_path / "second.pdf"
    ozaru.extract_pages(TAGGED, second, [2])
    assert [tag.kind for tag in ozaru.tags(second)[0].children] == ["P"]
    assert ozaru.tags(second)[0].text == "Text of the second page."
    joined = tmp_path / "joined.pdf"
    ozaru.merge([TAGGED, second], joined)
    roots = ozaru.tags(joined)
    assert len(roots) == 1 and roots[0].pages == [1, 2, 3]
    assert roots[0].children[-1].pages == [3]


def test_the_command_changes_a_figure(tmp_path):
    out = tmp_path / "out.pdf"
    run = [sys.executable, "-m", "ozaru", "tags", str(TAGGED)]
    subprocess.run([*run, "--alt", "1=Logo", "--language", "es", "-o", str(out)], check=True, capture_output=True)
    assert ozaru.tags(out)[0].children[2].alt == "Logo"
    wrong = subprocess.run([*run, "--alt", "2=Logo", "-o", str(out)], capture_output=True, text=True)
    assert wrong.returncode != 0 and "from 1 to 1" in wrong.stderr
