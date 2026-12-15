"""The text of a PDF as a tree, JSON, HTML and XML."""

import json
import math
import xml.etree.ElementTree as ET
from pathlib import Path

import pytest

import ozaru

FILES = Path(__file__).parent
PDF = FILES / "factura.pdf"


def make_pdf(content: str) -> bytes:
    objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R "
        "/Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> >>",
        f"<< /Length {len(content)} >>\nstream\n{content}\nendstream",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>",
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


def test_the_tree_goes_from_the_page_to_the_characters():
    (page,) = ozaru.extract_dict(make_pdf("BT /F1 10 Tf 20 50 Td (Hi) Tj ET"), chars=True)
    assert (page["page"], page["width"], page["height"]) == (1, 200.0, 100.0)
    (block,) = page["blocks"]
    (line,) = block["lines"]
    (span,) = line["spans"]
    assert block["type"] == 0 and line["wmode"] == 0 and line["dir"] == (1.0, 0.0)
    assert (span["text"], span["font"], span["size"]) == ("Hi", "Helvetica-Bold", 10.0)
    assert span["flags"] == 16 and span["color"] == 0
    assert span["origin"] == (20.0, 50.0)
    assert [c["c"] for c in span["chars"]] == ["H", "i"]
    assert span["chars"][0]["origin"] == (20.0, 50.0)
    assert span["ascender"] > 0 > span["descender"]


def test_chars_only_with_chars_and_quads_are_four_corners():
    data = make_pdf("BT /F1 10 Tf 20 50 Td (Hi) Tj ET")
    (span,) = ozaru.extract_dict(data)[0]["blocks"][0]["lines"][0]["spans"]
    assert "chars" not in span
    ul, ur, ll, lr = span["quad"]
    assert ul[1] == ur[1] < ll[1] == lr[1] and ul[0] == ll[0] < ur[0] == lr[0]
    assert span["bbox"] == (ul[0], ul[1], lr[0], lr[1])


def test_a_turned_line_has_a_turned_quad_and_direction():
    data = make_pdf("BT /F1 10 Tf 0.866 0.5 -0.5 0.866 50 20 Tm (Turned) Tj ET")
    (line,) = ozaru.extract_dict(data)[0]["blocks"][0]["lines"]
    dx, dy = line["dir"]
    assert dx == pytest.approx(0.866, abs=1e-3) and dy == pytest.approx(-0.5, abs=1e-3)
    ul, ur, ll, lr = line["quad"]
    # A side of the quad runs along the text, so the quad isn't aligned with the page.
    assert ur[1] != ul[1]
    assert math.hypot(ur[0] - ul[0], ur[1] - ul[1]) > 20


def test_flags_and_spans_by_font():
    data = make_pdf("BT /F1 10 Tf 10 50 Td (Bold ) Tj /F2 10 Tf (code) Tj ET")
    (line,) = ozaru.extract_dict(data)[0]["blocks"][0]["lines"]
    assert [(s["text"], s["flags"]) for s in line["spans"]] == [("Bold ", 16), ("code", 8)]


def test_pages_choose_pages_and_mistakes():
    assert [p["page"] for p in ozaru.extract_dict(PDF, pages=[3, 1])] == [1, 3]
    with pytest.raises(IndexError):
        ozaru.extract_dict(PDF, pages=[9])


def test_json_is_the_dict():
    assert json.loads(ozaru.extract_json(PDF, chars=True, pages=[1])) == json.loads(
        json.dumps(ozaru.extract_dict(PDF, chars=True, pages=[1]))
    )
    assert "\n" in ozaru.extract_json(PDF, indent=2)


def test_xml_is_well_formed_and_has_every_char():
    root = ET.fromstring(ozaru.extract_xml(PDF, pages=[1]))
    chars = root.findall(".//char")
    spans = [s for p in ozaru.extract_dict(PDF, chars=True, pages=[1]) for b in p["blocks"]
             for l in b["lines"] for s in l["spans"]]
    assert len(chars) == sum(len(s["chars"]) for s in spans)
    assert len(chars[0].get("quad").split()) == 8
    assert root.find("page").get("number") == "1"


def test_html_escapes_text_and_places_lines():
    data = make_pdf("BT /F1 10 Tf 10 50 Td (a <b> & c) Tj ET")
    html = ozaru.extract_html(data)
    assert "a &lt;b&gt; &amp; c" in html
    assert 'id="page1"' in html and "position:absolute" in html and "font-weight:bold" in html
    ET.fromstring(html.replace("&nbsp;", " ").join(["<root>", "</root>"]))
