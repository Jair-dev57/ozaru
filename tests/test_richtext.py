"""Text with changes of style inside a box."""

from pathlib import Path

import pytest

import ozaru
from ozaru import RichText, Run, TextArea

ONE_PAGE = Path(__file__).parent.parent / "crates/engine/tests/corpus/one-page.pdf"


def drawn(tmp_path, *items):
    out = tmp_path / "out.pdf"
    ozaru.draw(ONE_PAGE, out, list(items))
    return out


def mine(path):
    """The words the test drew, not the page's own footer."""
    return [w for w in ozaru.open(path)[0].words if w.text not in ("Page", "1", "of")]


def spans_of(path):
    return [s for s in ozaru.open(path)[0].spans if s.text.strip() and "Page" not in s.text]


def test_runs_keep_their_own_style(tmp_path):
    out = drawn(
        tmp_path,
        RichText(1, 50, 50, 300, 200, ["Hello ", Run("big", bold=True, size=20), " and ", Run("red", color="red")]),
    )
    by_text = {s.text.strip(): s for s in spans_of(out)}
    assert by_text["big"].size == pytest.approx(20) and by_text["big"].bold
    assert by_text["red"].color == (255, 0, 0) and by_text["red"].size == pytest.approx(12)
    assert not by_text["Hello"].bold


def test_text_reads_as_written_and_lines_break_across_runs(tmp_path):
    runs = ["one two three ", Run("four five six", italic=True), " seven eight nine ten"]
    out = drawn(tmp_path, RichText(1, 50, 50, 130, 300, runs))
    words = mine(out)
    assert " ".join(w.text for w in words) == "one two three four five six seven eight nine ten"
    assert all(w.bbox[2] <= 130 + 0.01 for w in words)
    assert len({round(w.bbox[1]) for w in words}) > 2


def test_plain_text_breaks_as_a_text_area_does(tmp_path):
    text = "one two three four five six seven eight nine ten"
    rich = drawn(tmp_path, RichText(1, 50, 50, 150, 200, [text]))
    plain = tmp_path / "plain.pdf"
    ozaru.draw(ONE_PAGE, plain, [TextArea(1, 50, 50, 150, 200, text)])
    pick = lambda p: [(w.text, round(w.bbox[0], 2), round(w.bbox[1], 2)) for w in mine(p)]
    assert pick(rich) == pick(plain)


def test_a_word_can_change_style_inside(tmp_path):
    out = drawn(tmp_path, RichText(1, 50, 50, 300, 100, ["un", Run("believ", bold=True), "able"]))
    words = mine(out)
    assert [w.text for w in words] == ["unbelievable"]


def test_markup(tmp_path):
    assert [(r.text, r.bold, r.italic) for r in ozaru.markup("a **b** *c* ***d***")] == [
        ("a ", None, None),
        ("b", True, None),
        (" ", None, None),
        ("c", None, True),
        (" ", None, None),
        ("d", True, True),
    ]
    assert ozaru.markup("2 \\* 3")[0].text == "2 * 3"
    assert ozaru.markup("open **never")[0].text == "open **never"
    out = drawn(tmp_path, RichText(1, 50, 50, 300, 100, "plain **strong** *slanted*"))
    by_text = {s.text.strip(): s for s in spans_of(out)}
    assert by_text["strong"].bold and by_text["slanted"].italic


def test_bold_and_italic_follow_the_font_family(tmp_path):
    out = drawn(
        tmp_path,
        RichText(1, 50, 50, 300, 100, [Run("a", bold=True), Run("b", italic=True)], font="Times-Roman"),
    )
    names = {s.text.strip(): s.font for s in spans_of(out)}
    assert names["a"] == "Times-Bold" and names["b"] == "Times-Italic"


def test_bold_needs_a_standard_font(tmp_path):
    with pytest.raises(ValueError, match="standard font"):
        drawn(tmp_path, RichText(1, 50, 50, 300, 100, [Run("a", bold=True)], font="data.ttf"))


def test_a_tall_piece_makes_its_line_taller(tmp_path):
    flat = drawn(tmp_path, RichText(1, 50, 50, 300, 200, ["a\nb"]))
    tall = tmp_path / "tall.pdf"
    ozaru.draw(ONE_PAGE, tall, [RichText(1, 50, 50, 300, 200, ["a\n", Run("b", size=30), "\nc"])])
    tops = lambda p: sorted(s.y0 for s in spans_of(p))
    # The line of the big piece is taller, and the one under it does not touch it.
    assert tops(tall)[2] - tops(tall)[1] > tops(flat)[1] - tops(flat)[0]
    big, below = [s for s in spans_of(tall) if s.text in ("b", "c")]
    assert below.y0 >= big.y1 - 0.01


def test_overflow_and_fit(tmp_path):
    runs = ["word " * 40, Run("end", bold=True)]
    with pytest.raises(ValueError, match="doesn't fit"):
        drawn(tmp_path, RichText(1, 50, 50, 150, 80, runs))
    clipped = drawn(tmp_path, RichText(1, 50, 50, 150, 80, runs, overflow="clip"))
    assert 0 < len(mine(clipped)) < 41
    fitted = drawn(tmp_path, RichText(1, 50, 50, 250, 120, runs, fit=True, min_size=3))
    sizes = {round(s.size, 2) for s in spans_of(fitted)}
    assert max(sizes) < 12 and min(sizes) > 3
    words = mine(fitted)
    assert max(w.bbox[3] for w in words) <= 120 + 0.5


def test_alignment_and_justify(tmp_path):
    runs = ["alpha beta ", Run("gamma", bold=True), " delta epsilon zeta eta theta iota kappa"]
    out = drawn(tmp_path, RichText(1, 50, 50, 200, 200, runs, align="justify"))
    rows = {}
    for w in mine(out):
        rows.setdefault(round(w.bbox[1]), []).append(w)
    full = [r for r in list(rows.values())[:-1]]
    assert full and all(abs(r[-1].bbox[2] - 200) < 0.6 for r in full)
    right = drawn(tmp_path, RichText(1, 50, 50, 200, 200, ["hi ", Run("you", bold=True)], align="right"))
    words = mine(right)
    assert words[-1].bbox[2] == pytest.approx(200, abs=0.6)


def test_blank_lines_and_empty_runs(tmp_path):
    out = drawn(tmp_path, RichText(1, 50, 50, 300, 200, ["a\n\nb", Run(""), ""]))
    ys = sorted({round(w.bbox[1]) for w in mine(out) if w.text in ("a", "b")})
    assert len(ys) == 2 and ys[1] - ys[0] > 20
    ozaru.draw(ONE_PAGE, tmp_path / "e.pdf", [RichText(1, 50, 50, 300, 200, [])])


def test_wide_word_breaks_between_letters(tmp_path):
    out = drawn(tmp_path, RichText(1, 50, 50, 80, 300, ["x", Run("y" * 30, bold=True)]))
    words = mine(out)
    assert len(words) > 2 and all(w.bbox[2] <= 80.5 for w in words)
    assert "".join(w.text for w in words) == "x" + "y" * 30


def test_bad_arguments(tmp_path):
    for bad in (dict(align="x"), dict(valign="x"), dict(overflow="x")):
        with pytest.raises(ValueError):
            drawn(tmp_path, RichText(1, 50, 50, 100, 100, ["a"], **bad))
    with pytest.raises(TypeError):
        drawn(tmp_path, RichText(1, 50, 50, 100, 100, [3]))
    with pytest.raises(TypeError):
        drawn(tmp_path, RichText(1, 50, 50, 100, 100, [Run(3)]))
