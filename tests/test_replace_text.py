"""Replacing text in place, and labels on redactions."""

from pathlib import Path

import pytest

import ozaru
from ozaru import Redaction, Text

ONE_PAGE = Path(__file__).parent.parent / "crates/engine/tests/corpus/one-page.pdf"


def sample(tmp_path, font="Helvetica", size=14.0, color=(200, 0, 0), rotation=0.0):
    out = tmp_path / "sample.pdf"
    ozaru.draw(
        ONE_PAGE,
        out,
        [Text(1, 72, 300, "Invoice number 12345 due", font=font, size=size, color=color, rotation=rotation)],
    )
    return out


def text_of(path):
    return ozaru.open(path)[0].text


def test_search_tells_how_the_text_is_written(tmp_path):
    found = ozaru.search(sample(tmp_path, "Times-Bold", 14.0), "12345")[0]
    assert found.size == pytest.approx(14.0)
    assert found.bold and found.serif and not found.italic and not found.monospaced
    assert found.color == (200, 0, 0)
    assert found.origin[1] == pytest.approx(300, abs=0.5)
    assert found.line_end[0] > found.origin[0]
    assert "Times" in found.font


def test_replaces_the_text_and_removes_the_old(tmp_path):
    source = sample(tmp_path)
    out = tmp_path / "out.pdf"
    assert ozaru.replace_text(source, out, "12345", "98765") == 1
    text = text_of(out)
    assert "98765" in text and "12345" not in text
    assert "Invoice number" in text and "due" in text
    assert b"12345" not in out.read_bytes()
    new = ozaru.search(out, "98765")[0]
    assert new.size == pytest.approx(14.0)
    assert new.color == (200, 0, 0)
    assert new.origin[0] == pytest.approx(ozaru.search(source, "12345")[0].origin[0], abs=0.5)


def test_new_text_keeps_the_family_and_style(tmp_path):
    out = tmp_path / "out.pdf"
    ozaru.replace_text(sample(tmp_path, "Courier-Bold"), out, "12345", "98765")
    new = ozaru.search(out, "98765")[0]
    assert new.monospaced and new.bold


def test_longer_text_shrinks_to_the_old_width(tmp_path):
    source = sample(tmp_path)
    old = ozaru.search(source, "12345")[0]
    out = tmp_path / "out.pdf"
    ozaru.replace_text(source, out, "12345", "9876543210123456789")
    new = ozaru.search(out, "9876543210123456789")[0]
    assert new.size < 14.0
    assert new.line_end[0] - new.origin[0] <= old.line_end[0] - old.origin[0] + 0.5
    out2 = tmp_path / "out2.pdf"
    ozaru.replace_text(source, out2, "12345", "9876543210123456789", shrink=False)
    assert ozaru.search(out2, "9876543210123456789")[0].size == pytest.approx(14.0)


def test_font_size_and_color_can_be_given(tmp_path):
    out = tmp_path / "out.pdf"
    ozaru.replace_text(
        sample(tmp_path), out, "12345", "42", font="Courier", size=9, color="blue", shrink=False
    )
    new = ozaru.search(out, "42")[0]
    assert new.size == pytest.approx(9.0) and new.monospaced and new.color == (0, 0, 255)


def test_turned_text_is_replaced_at_the_same_angle(tmp_path):
    source = sample(tmp_path, rotation=30.0)
    out = tmp_path / "out.pdf"
    assert ozaru.replace_text(source, out, "12345", "98765") == 1
    new = ozaru.search(out, "98765")[0]
    old = ozaru.search(source, "12345")[0]
    assert new.origin[0] == pytest.approx(old.origin[0], abs=0.5)
    assert new.line_end[1] < new.origin[1]


def test_no_match_writes_the_file_unchanged(tmp_path):
    out = tmp_path / "out.pdf"
    assert ozaru.replace_text(sample(tmp_path), out, "zzz", "x") == 0
    assert "Invoice number 12345 due" in text_of(out)


def test_replacement_with_letters_the_font_lacks_fails_clearly(tmp_path):
    with pytest.raises(ValueError):
        ozaru.replace_text(sample(tmp_path), tmp_path / "out.pdf", "12345", "漢字")


def test_redaction_can_write_a_label(tmp_path):
    source = sample(tmp_path)
    found = ozaru.search(source, "12345")[0]
    out = tmp_path / "out.pdf"
    ozaru.redact(source, out, [Redaction(1, found.bbox, "black", text="REDACTED")])
    text = text_of(out)
    assert "REDACTED" in text and "12345" not in text
    assert b"12345" not in out.read_bytes()
    label = ozaru.search(out, "REDACTED")[0]
    assert label.color == (255, 255, 255)


def test_label_color_is_black_over_light_fill_and_can_be_given(tmp_path):
    source = sample(tmp_path)
    box = ozaru.search(source, "12345")[0].bbox
    light = tmp_path / "light.pdf"
    ozaru.redact(source, light, [Redaction(1, box, "yellow", text="X")])
    assert ozaru.search(light, "X")[0].color == (0, 0, 0)
    chosen = tmp_path / "chosen.pdf"
    ozaru.redact(source, chosen, [Redaction(1, box, "black", text="X", color="red", size=8)])
    found = ozaru.search(chosen, "X")[0]
    assert found.color == (255, 0, 0) and found.size == pytest.approx(8.0)
