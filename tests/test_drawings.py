"""The vector drawings of a page: `extract_drawings`, `Document.drawings` and
`Page.drawings`."""

import ozaru


def make_pdf(content: str, box: str = "0 0 200 100") -> bytes:
    objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        f"<< /Type /Page /Parent 2 0 R /MediaBox [{box}] /Contents 4 0 R /Resources << >> >>",
        f"<< /Length {len(content)} >>\nstream\n{content}\nendstream",
    ]
    out = b"%PDF-1.7\n"
    offsets = []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n{body}\nendobj\n".encode()
    start = len(out)
    out += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode()
    for offset in offsets:
        out += f"{offset:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n".encode()
    return out


def test_a_filled_rectangle_is_measured_from_the_top_left():
    (drawing,) = ozaru.extract_drawings(make_pdf("1 0 0 rg 10 20 30 40 re f"))
    assert (drawing.page, drawing.number, drawing.kind) == (1, 1, "f")
    assert drawing.items == [("re", (10.0, 40.0, 40.0, 80.0))]
    assert drawing.bbox == (10.0, 40.0, 40.0, 80.0)
    assert drawing.fill == (1.0, 0.0, 0.0)
    assert drawing.stroke is None
    assert drawing.closed and not drawing.even_odd


def test_lines_curves_and_the_line_style():
    content = "3 w 1 J 2 j [4 2] 1 d 0 0 1 RG 0 100 m 50 100 l 60 90 70 90 80 100 c S"
    (drawing,) = ozaru.extract_drawings(make_pdf(content))
    assert drawing.kind == "s"
    assert drawing.items == [
        ("l", (0.0, 0.0), (50.0, 0.0)),
        ("c", (50.0, 0.0), (60.0, 10.0), (70.0, 10.0), (80.0, 0.0)),
    ]
    assert drawing.stroke == (0.0, 0.0, 1.0)
    assert (drawing.width, drawing.line_cap, drawing.line_join) == (3.0, "round", "bevel")
    assert (drawing.dashes, drawing.dash_phase) == ([4.0, 2.0], 1.0)
    assert not drawing.closed


def test_fill_and_stroke_together_and_opacity():
    pdf = make_pdf("/G gs 0 0 10 10 re B*")
    # The graphics state has no /G: the opacity stays 1.
    (drawing,) = ozaru.extract_drawings(pdf)
    assert (drawing.kind, drawing.even_odd) == ("fs", True)
    assert (drawing.fill_opacity, drawing.stroke_opacity) == (1.0, 1.0)


def test_clips_and_unpainted_paths_are_not_drawings():
    pdf = make_pdf("0 0 5 5 re W n 0 0 m 9 9 l n 1 1 2 2 re f 3 3 4 4 re S")
    drawings = ozaru.extract_drawings(pdf)
    assert [d.number for d in drawings] == [1, 2]
    assert drawings[0].sequence < drawings[1].sequence


def test_document_and_page_give_the_same_drawings():
    pdf = ozaru.open(make_pdf("0 0 5 5 re f"))
    assert pdf.drawings == pdf[0].drawings
    assert pdf.drawings == ozaru.extract_drawings(make_pdf("0 0 5 5 re f"))
    assert pdf[0].drawings is not pdf[0].drawings


def test_equality_hash_and_repr():
    data = make_pdf("0 0 5 5 re f")
    a, b = ozaru.extract_drawings(data)[0], ozaru.extract_drawings(data)[0]
    assert a == b and hash(a) == hash(b)
    assert repr(a) == "Drawing(page=1, number=1, kind='f', items=1, x0=0.00, y0=95.00, x1=5.00, y1=100.00)"


def test_the_origin_of_the_visible_area_is_the_corner():
    (drawing,) = ozaru.extract_drawings(make_pdf("60 20 10 10 re f", box="50 10 150 110"))
    assert drawing.bbox == (10.0, 80.0, 20.0, 90.0)


def test_fill_then_stroke_is_one_drawing_and_patterns_have_no_color():
    (drawing,) = ozaru.extract_drawings(make_pdf("1 0 0 rg 0 0 1 RG 0 0 m 9 0 l 9 9 l h f 0 0 m 9 0 l 9 9 l h S"))
    assert (drawing.kind, drawing.fill, drawing.stroke) == ("fs", (1.0, 0.0, 0.0), (0.0, 0.0, 1.0))
    assert not drawing.fill_pattern and not drawing.stroke_pattern
