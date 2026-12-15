"""The fonts of a PDF and their font files."""

from pathlib import Path

import pytest

import ozaru

FILES = Path(__file__).parent
PDF = FILES / "factura.pdf"
FONT = FILES.parent / "crates/engine/src/fonts/data/standard/OzaruStdSans-Regular.ttf"


@pytest.fixture
def with_font(tmp_path):
    out = tmp_path / "embedded.pdf"
    ozaru.draw(PDF, out, [ozaru.Text(2, 72, 72, "Hello", font=FONT)])
    return out


def test_the_standard_fonts_are_listed_but_not_embedded():
    fonts = ozaru.extract_fonts(PDF)
    assert [f.name for f in fonts] == ["Helvetica", "Helvetica-Bold"]
    first = fonts[0]
    assert (first.subtype, first.encoding, first.embedded) == ("Type1", "WinAnsiEncoding", False)
    assert first.pages == [1, 2, 3] and first.xref is not None
    assert first.data is None and first.extension is None and not first.subset
    with pytest.raises(ValueError, match="isn't embedded"):
        first.save("x.ttf")


def test_an_embedded_font_gives_its_file(with_font, tmp_path):
    new = [f for f in ozaru.extract_fonts(with_font) if f.embedded]
    (font,) = new
    assert font.pages == [2]
    assert font.extension == "ttf" and font.subset and "+" in font.name
    assert font.subtype in ("TrueType", "Type0")
    assert font.data[:4] in (b"\x00\x01\x00\x00", b"true")
    out = tmp_path / f"font.{font.extension}"
    font.save(out)
    assert out.read_bytes() == font.data


def test_document_and_page_fonts(with_font):
    pdf = ozaru.open(with_font)
    assert pdf.fonts == ozaru.extract_fonts(with_font)
    assert [f.name for f in pdf[0].fonts] == ["Helvetica", "Helvetica-Bold"]
    assert any(f.embedded for f in pdf[1].fonts)
    assert not any(f.embedded for f in pdf[0].fonts)
    assert pdf[0].fonts is not pdf[0].fonts


def test_equality_hash_and_repr():
    a, b = ozaru.extract_fonts(PDF)[0], ozaru.extract_fonts(PDF)[0]
    assert a == b and hash(a) == hash(b) and a != ozaru.extract_fonts(PDF)[1]
    assert repr(a) == "Font(name='Helvetica', subtype='Type1', embedded=False, pages=[1, 2, 3])"
