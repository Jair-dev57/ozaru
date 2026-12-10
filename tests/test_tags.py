"""Tags (the structure tree): read with each element's text."""

import json
import subprocess
import sys
from pathlib import Path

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
    assert "  Figure\t[alt: A blue square, the logo]" in lines
    tree = json.loads(subprocess.run([*run, "--json", str(TAGGED)], capture_output=True, text=True, check=True).stdout)
    assert tree[0]["children"][0]["tag"] == "Heading1"
    empty = subprocess.run([*run, str(FILES / "report-flate.pdf")], capture_output=True, text=True, check=True).stdout
    assert empty == "No tags.\n"
