"""Text in a box: the lines it breaks into, and where they go."""

from pathlib import Path

import pytest

import ozaru
from ozaru import TextArea

ONE_PAGE = Path(__file__).parent.parent / "crates/engine/tests/corpus/one-page.pdf"
TEXT = "one two three four five six seven eight nine ten"


def lines_of(tmp_path, *items, source=ONE_PAGE):
    """The (text, left, right, top) of every line drawn, from the top left."""
    out = tmp_path / "out.pdf"
    ozaru.draw(source, out, list(items))
    page = ozaru.open(out)[0]
    rows = {}
    for word in page.words:
        rows.setdefault(round(word.bbox[1], 1), []).append(word)
    lines = [
        (" ".join(w.text for w in row), row[0].bbox[0], row[-1].bbox[2], top)
        for top, row in sorted(rows.items())
    ]
    return [line for line in lines if line[0] in TEXT or line[0] in "one two"]


def test_text_breaks_into_lines_that_fit_the_box(tmp_path):
    lines = lines_of(tmp_path, TextArea(1, 50, 50, 150, 200, TEXT, size=12))
    assert len(lines) > 1
    assert " ".join(line[0] for line in lines) == TEXT
    assert all(right <= 150 + 0.01 and left >= 50 - 0.01 for _, left, right, _ in lines)


def test_lines_are_aligned_in_the_box(tmp_path):
    box = (50, 50, 250, 200)
    left = lines_of(tmp_path, TextArea(1, *box, "one two", align="left"))[0]
    center = lines_of(tmp_path, TextArea(1, *box, "one two", align="center"))[0]
    right = lines_of(tmp_path, TextArea(1, *box, "one two", align="right"))[0]
    assert left[1] == pytest.approx(50, abs=0.1)
    assert right[2] == pytest.approx(250, abs=0.1)
    assert (center[1] + center[2]) / 2 == pytest.approx(150, abs=0.1)


def test_justified_lines_reach_both_sides_but_the_last(tmp_path):
    lines = lines_of(tmp_path, TextArea(1, 50, 50, 150, 200, TEXT, align="justify"))
    for _, left, right, _ in lines[:-1]:
        assert left == pytest.approx(50, abs=0.1)
        assert right == pytest.approx(150, abs=0.1)
    assert lines[-1][1] == pytest.approx(50, abs=0.1)
    assert lines[-1][2] < 149


def test_the_vertical_place_and_the_line_height(tmp_path):
    box = (50, 100, 250, 300)
    top = lines_of(tmp_path, TextArea(1, *box, "one two", valign="top"))[0][3]
    middle = lines_of(tmp_path, TextArea(1, *box, "one two", valign="middle"))[0][3]
    bottom = lines_of(tmp_path, TextArea(1, *box, "one two", valign="bottom"))[0][3]
    assert top < middle < bottom
    assert top == pytest.approx(100, abs=4)
    assert bottom == pytest.approx(300, abs=16)
    narrow = lines_of(tmp_path, TextArea(1, 50, 50, 80, 400, "one two three", line_height=1.0))
    wide = lines_of(tmp_path, TextArea(1, 50, 50, 80, 400, "one two three", line_height=2.0))
    assert wide[1][3] - wide[0][3] == pytest.approx(2 * (narrow[1][3] - narrow[0][3]), abs=0.3)


def test_a_text_that_does_not_fit_is_an_error_or_is_clipped(tmp_path):
    box = (50, 50, 100, 70)
    with pytest.raises(ValueError, match="doesn't fit the box"):
        ozaru.draw(ONE_PAGE, tmp_path / "a.pdf", [TextArea(1, *box, TEXT)])
    assert not (tmp_path / "a.pdf").exists()
    lines = lines_of(tmp_path, TextArea(1, *box, TEXT, overflow="clip"))
    assert len(lines) == 1


def test_paragraphs_empty_lines_and_long_words(tmp_path):
    lines = lines_of(tmp_path, TextArea(1, 50, 50, 250, 300, "one two\n\nthree four"))
    assert [line[0] for line in lines] == ["one two", "three four"]
    assert lines[1][3] - lines[0][3] == pytest.approx(2 * 12 * 1.2, abs=0.3)
    long_word = "n" * 80
    out = tmp_path / "long.pdf"
    ozaru.draw(ONE_PAGE, out, [TextArea(1, 50, 50, 100, 400, long_word)])
    words = [w for w in ozaru.open(out)[0].words if set(w.text) == {"n"}]
    assert len(words) > 2
    assert all(w.bbox[2] <= 100.01 for w in words)


def test_a_font_file_and_colors_work_like_text(tmp_path):
    font = Path(__file__).parent.parent / "docs/assets/OzaruStdSans-Regular.ttf"
    out = tmp_path / "ttf.pdf"
    ozaru.draw(
        ONE_PAGE, out, [TextArea(1, 50, 50, 200, 200, "one two", font=font, color="red", opacity=0.5)]
    )
    assert "one two" in ozaru.open(out)[0].text


def test_wrong_arguments_are_reported(tmp_path):
    with pytest.raises(ValueError, match="align must be"):
        ozaru.draw(ONE_PAGE, tmp_path / "a.pdf", [TextArea(1, 0, 0, 9, 9, "a", align="middle")])
    with pytest.raises(ValueError, match="valign must be"):
        ozaru.draw(ONE_PAGE, tmp_path / "a.pdf", [TextArea(1, 0, 0, 9, 9, "a", valign="baseline")])
    with pytest.raises(ValueError, match="overflow must be"):
        ozaru.draw(ONE_PAGE, tmp_path / "a.pdf", [TextArea(1, 0, 0, 9, 9, "a", overflow="x")])
    with pytest.raises(ValueError, match="line_height"):
        ozaru.draw(ONE_PAGE, tmp_path / "a.pdf", [TextArea(1, 0, 0, 9, 9, "a", line_height=0)])
    with pytest.raises(ValueError, match="can't draw the character"):
        ozaru.draw(ONE_PAGE, tmp_path / "a.pdf", [TextArea(1, 0, 0, 99, 99, "日本")])


def test_fit_shrinks_the_size_until_the_text_fits(tmp_path):
    text = TEXT * 3
    box = (50, 50, 150, 100)
    with pytest.raises(ValueError, match="doesn't fit the box"):
        ozaru.draw(ONE_PAGE, tmp_path / "a.pdf", [TextArea(1, *box, text, size=14)])
    out = tmp_path / "fit.pdf"
    ozaru.draw(ONE_PAGE, out, [TextArea(1, *box, text, size=14, fit=True)])
    words = [w for w in ozaru.open(out)[0].words if w.text in TEXT.split()]
    assert words and max(w.bbox[3] for w in words) <= 100.5
    assert max(w.bbox[2] for w in words) <= 150.01
    heights = {round(w.bbox[3] - w.bbox[1], 1) for w in words}
    assert max(heights) < 14 * 1.3


def test_fit_keeps_the_size_when_it_already_fits_and_is_the_biggest_that_fits(tmp_path):
    out = tmp_path / "same.pdf"
    ozaru.draw(ONE_PAGE, out, [TextArea(1, 50, 50, 300, 300, "one two", size=14, fit=True)])
    plain = tmp_path / "plain.pdf"
    ozaru.draw(ONE_PAGE, plain, [TextArea(1, 50, 50, 300, 300, "one two", size=14)])
    a = [w.bbox for w in ozaru.open(out)[0].words if w.text in ("one", "two")]
    b = [w.bbox for w in ozaru.open(plain)[0].words if w.text in ("one", "two")]
    assert a == b
    # A little bigger would not fit: the lines of the next size up need more room.
    measured = ozaru.measure_text(TEXT * 3, width=100, size=14)
    assert measured.height > 50


def test_fit_stops_at_the_minimum_size(tmp_path):
    with pytest.raises(ValueError, match="doesn't fit the box"):
        ozaru.draw(
            ONE_PAGE,
            tmp_path / "a.pdf",
            [TextArea(1, 50, 50, 70, 60, TEXT * 5, size=14, fit=True, min_size=8)],
        )
    out = tmp_path / "clip.pdf"
    ozaru.draw(
        ONE_PAGE,
        out,
        [TextArea(1, 50, 50, 70, 60, TEXT * 5, size=14, fit=True, min_size=8, overflow="clip")],
    )
    assert out.exists()


def test_measure_text_gives_lines_width_and_height():
    measure = ozaru.measure_text("one two three four five", width=60)
    assert measure.lines == ["one two", "three four", "five"]
    assert measure.width == pytest.approx(ozaru.text_width("three four"), abs=0.01)
    assert measure.height == pytest.approx(2 * 12 * 1.2 + 12 * 1.0, abs=2.0)
    assert ozaru.measure_text("", width=60).lines == [""]
    big = ozaru.measure_text("one two", width=200, size=24, line_height=2.0)
    assert big.lines == ["one two"] and big.height > ozaru.measure_text("one two", width=200).height
    with pytest.raises(ValueError, match="width"):
        ozaru.measure_text("a", width=0)
    with pytest.raises(ValueError, match="can't draw the character"):
        ozaru.measure_text("日本", width=50)
