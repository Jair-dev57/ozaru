"""The text trace, the text in a rectangle and the text between two points."""

import pytest

import ozaru
from test_structured import make_pdf

LINES = (
    "BT /F1 12 Tf 20 80 Td (Hello big world) Tj ET "
    "BT /F2 12 Tf 20 50 Td (second line here) Tj ET"
)


def test_the_trace_has_each_string_in_painting_order():
    data = make_pdf("1 0 0 rg BT /F1 12 Tf 20 80 Td (Hi) Tj 3 Tr (hidden) Tj ET 0 0 1 RG BT 1 Tr /F2 10 Tf 20 40 Td 2 w (ab) Tj ET")
    (page,) = ozaru.extract_trace(data)
    assert page["page"] == 1
    a, b, c = page["spans"]
    assert [s["seqno"] for s in (a, b, c)] == sorted(s["seqno"] for s in (a, b, c))
    assert (a["type"], b["type"], c["type"]) == ("fill", "invisible", "stroke")
    assert a["font"] == "Helvetica-Bold" and a["size"] == 12.0 and a["flags"] == 16
    assert a["color"] == (1.0, 0.0, 0.0) and a["opacity"] == 1.0 and a["linewidth"] == 0.0
    assert c["color"] == (0.0, 0.0, 1.0) and c["linewidth"] == 2.0
    text, code, origin, bbox = a["chars"][0]
    assert (text, code, origin) == ("H", ord("H"), (20.0, 20.0))
    assert bbox[0] == 20.0 and bbox[1] < bbox[3]
    assert "".join(ch[0] for ch in a["chars"]) == "Hi"


def test_trace_pages_and_errors():
    assert [p["page"] for p in ozaru.extract_trace(make_pdf(LINES), pages=[1])] == [1]
    with pytest.raises(IndexError):
        ozaru.extract_trace(make_pdf(LINES), pages=[2])


def test_text_in_a_rectangle():
    data = make_pdf(LINES)
    assert ozaru.extract_text_in(data, 1, (0, 0, 200, 100)) == "Hello big world\nsecond line here"
    # The first line is at y 20 from the top: a box over it only.
    assert ozaru.extract_text_in(data, 1, (0, 0, 200, 30)) == "Hello big world"
    # A box that cuts the line takes the characters whose center is inside.
    part = ozaru.extract_text_in(data, 1, (20, 0, 62, 30))
    assert part.startswith("Hello") and "world" not in part
    assert ozaru.extract_text_in(data, 1, (150, 90, 190, 100)) == ""
    # The corners can come in any order.
    assert ozaru.extract_text_in(data, 1, (200, 30, 0, 0)) == "Hello big world"


def test_text_between_two_points():
    data = make_pdf(LINES)
    # From inside "big" to inside "second".
    text = ozaru.extract_text_between(data, 1, (55, 18), (30, 48))
    assert text == "big world\nse"
    assert ozaru.extract_text_between(data, 1, (30, 48), (55, 18)) == text
    assert ozaru.extract_text_between(data, 1, (0, 0), (500, 500)) == "Hello big world\nsecond line here"


def test_page_methods_agree_with_the_functions():
    data = make_pdf(LINES)
    page = ozaru.open(data)[0]
    assert page.text_in((0, 0, 200, 30)) == ozaru.extract_text_in(data, 1, (0, 0, 200, 30))
    assert page.text_between((0, 0), (500, 500)) == ozaru.extract_text_between(data, 1, (0, 0), (500, 500))


def test_page_out_of_range():
    with pytest.raises(IndexError):
        ozaru.extract_text_in(make_pdf(LINES), 2, (0, 0, 1, 1))
