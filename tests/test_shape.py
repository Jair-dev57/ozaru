"""The Shape builder: paths of lines, curves, arcs and figures."""

import math
from pathlib import Path

import pytest

import ozaru
from test_drawing import render

PDF = Path(__file__).parent / "factura.pdf"  # three A4 pages, 595 by 842


def drawn(tmp_path, *shapes):
    out = tmp_path / "out.pdf"
    ozaru.draw(PDF, out, list(shapes))
    return out


def test_lines_and_curves_make_one_path(tmp_path):
    shape = ozaru.Shape(1, fill="red", stroke=None)
    shape.move_to(100, 100).line_to(200, 100).curve_to(250, 100, 250, 200, 200, 200).close()
    (drawing,) = [
        d for d in ozaru.extract_drawings(drawn(tmp_path, shape)) if d.fill == (1.0, 0.0, 0.0)
    ]
    assert [item[0] for item in drawing.items] == ["l", "c", "l"]
    assert drawing.items[0] == ("l", (100.0, 100.0), (200.0, 100.0))
    assert drawing.closed


def test_a_circle_has_its_four_curves_and_fills_its_area(tmp_path):
    out = drawn(tmp_path, ozaru.Shape(1, fill=(0, 0, 255), stroke=None).circle(300, 300, 50))
    (drawing,) = [d for d in ozaru.extract_drawings(out) if d.fill == (0.0, 0.0, 1.0)]
    assert [item[0] for item in drawing.items] == ["c"] * 4
    x0, y0, x1, y1 = drawing.bbox
    assert (x0, y0, x1, y1) == pytest.approx((250, 250, 350, 350), abs=0.01)
    pixel = render(out)
    assert pixel(300, 300) == (0, 0, 255)
    assert pixel(300, 255) == (0, 0, 255)
    assert pixel(345, 345) != (0, 0, 255)  # outside the circle, inside its box


def test_an_arc_goes_the_way_the_sweep_says(tmp_path):
    # From the right (0 degrees) a quarter turn counterclockwise ends at the top.
    shape = ozaru.Shape(1, stroke="black").arc(300, 300, 50, 0, 90)
    out = drawn(tmp_path, shape)
    (drawing,) = [d for d in ozaru.extract_drawings(out) if d.stroke == (0.0, 0.0, 0.0)]
    start, end = drawing.items[0][1], drawing.items[-1][-1]
    assert start == pytest.approx((350, 300), abs=0.01)
    assert end == pytest.approx((300, 250), abs=0.01)
    # A negative sweep goes the other way, to the bottom.
    clockwise = ozaru.Shape(1, stroke="black").arc(300, 300, 50, 0, -90)
    (drawing,) = [
        d for d in ozaru.extract_drawings(drawn(tmp_path, clockwise)) if d.stroke == (0.0, 0.0, 0.0)
    ]
    assert drawing.items[-1][-1] == pytest.approx((300, 350), abs=0.01)


def test_arcs_stay_on_the_circle(tmp_path):
    shape = ozaru.Shape(1, stroke="black").arc(300, 300, 50, 30, 250)
    (drawing,) = [
        d for d in ozaru.extract_drawings(drawn(tmp_path, shape)) if d.stroke == (0.0, 0.0, 0.0)
    ]
    assert len(drawing.items) == 3  # 250 degrees need three quarter-turn curves
    for item in drawing.items:
        x, y = item[-1]
        assert math.hypot(x - 300, y - 300) == pytest.approx(50, abs=0.01)
    # The middle of a curve is on the circle too, to a small fraction of a point.
    _, (x0, y0), (x1, y1), (x2, y2), (x3, y3) = drawing.items[0]
    mx = (x0 + 3 * x1 + 3 * x2 + x3) / 8
    my = (y0 + 3 * y1 + 3 * y2 + y3) / 8
    assert math.hypot(mx - 300, my - 300) == pytest.approx(50, abs=0.05)


def test_a_rounded_rectangle_has_round_corners(tmp_path):
    out = drawn(tmp_path, ozaru.Shape(1, fill="red", stroke=None).rounded_rect(100, 100, 300, 200, 30))
    (drawing,) = [d for d in ozaru.extract_drawings(out) if d.fill == (1.0, 0.0, 0.0)]
    assert [item[0] for item in drawing.items].count("c") == 4
    assert drawing.bbox == pytest.approx((100, 100, 300, 200), abs=0.01)
    pixel = render(out)
    assert pixel(200, 150) == (255, 0, 0)
    assert pixel(102, 102) != (255, 0, 0)  # the corner is cut
    assert pixel(130, 102) == (255, 0, 0)
    # A radius bigger than half of the side is cut down to a pill.
    pill = drawn(tmp_path, ozaru.Shape(1, fill="red", stroke=None).rounded_rect(100, 100, 300, 140, 500))
    assert render(pill)(200, 120) == (255, 0, 0)


def test_even_odd_makes_the_inner_figure_a_hole(tmp_path):
    def paint(even_odd):
        shape = ozaru.Shape(1, fill="blue", stroke=None, even_odd=even_odd)
        shape.rect(100, 100, 300, 300).rect(150, 150, 250, 250)
        return render(drawn(tmp_path, shape))

    assert paint(True)(200, 200) == (255, 255, 255)
    assert paint(True)(120, 200) == (0, 0, 255)
    assert paint(False)(200, 200) == (0, 0, 255)


def test_the_stroke_style_is_kept(tmp_path):
    shape = ozaru.Shape(1, stroke="black", width=6, cap="round", join="bevel", dash=(10, 5))
    shape.polygon([(100, 100), (200, 100), (200, 200)], closed=False)
    (drawing,) = [
        d for d in ozaru.extract_drawings(drawn(tmp_path, shape)) if d.stroke == (0.0, 0.0, 0.0)
    ]
    assert drawing.width == 6
    assert drawing.line_cap == "round" and drawing.line_join == "bevel"
    assert drawing.miter_limit == 10
    assert list(drawing.dashes) == [10.0, 5.0]
    assert not drawing.closed


def test_quad_to_and_ellipse_and_polygon(tmp_path):
    shape = ozaru.Shape(1, stroke="black")
    shape.move_to(100, 100).quad_to(150, 50, 200, 100)
    shape.ellipse(300, 100, 400, 140)
    shape.polygon([(100, 300), (150, 350), (50, 350)])
    (drawing,) = [
        d for d in ozaru.extract_drawings(drawn(tmp_path, shape)) if d.stroke == (0.0, 0.0, 0.0)
    ]
    # One curve for the quadratic, four for the ellipse and three lines (closed) for the triangle.
    assert [i[0] for i in drawing.items] == ["c"] + ["c"] * 4 + ["l"] * 3
    # The box of a curve holds its control points, as PyMuPDF's does: 100 + 2/3 * (50 - 100).
    assert drawing.bbox == pytest.approx((50, 66.667, 400, 350), abs=0.01)


def test_chaining_and_errors(tmp_path):
    shape = ozaru.Shape(1)
    assert shape.move_to(1, 1) is shape and "1 parts" in repr(shape)
    with pytest.raises(ValueError, match="move_to"):
        ozaru.Shape(1).line_to(1, 1)
    with pytest.raises(ValueError, match="move_to"):
        ozaru.Shape(1).close()
    with pytest.raises(ValueError, match="empty"):
        ozaru.draw(PDF, tmp_path / "a.pdf", [ozaru.Shape(1)])
    with pytest.raises(ValueError, match="fill, a stroke or both"):
        ozaru.draw(PDF, tmp_path / "a.pdf", [ozaru.Shape(1, fill=None, stroke=None).rect(0, 0, 9, 9)])
    with pytest.raises(ValueError, match="cap must be"):
        ozaru.draw(PDF, tmp_path / "a.pdf", [ozaru.Shape(1, cap="x").rect(0, 0, 9, 9)])
    with pytest.raises(ValueError, match="join must be"):
        ozaru.draw(PDF, tmp_path / "a.pdf", [ozaru.Shape(1, join="x").rect(0, 0, 9, 9)])
    with pytest.raises(ValueError, match="miter_limit"):
        ozaru.draw(PDF, tmp_path / "a.pdf", [ozaru.Shape(1, miter_limit=0.5).rect(0, 0, 9, 9)])
    with pytest.raises(ValueError, match="sweep"):
        ozaru.Shape(1).arc(0, 0, 5, 0, 0)
    with pytest.raises(ValueError, match="at least two"):
        ozaru.Shape(1).polygon([(0, 0)])
    with pytest.raises(ValueError, match="some width"):
        ozaru.Shape(1).ellipse(0, 0, 0, 10)
    with pytest.raises(TypeError):
        ozaru.Shape(1).move_to("a", 1)
