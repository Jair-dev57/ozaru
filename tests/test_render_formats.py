"""Pages as pictures: formats, dots per inch, gray, transparency, a part of the
page, and many pages at once."""

import struct
from pathlib import Path

import pytest

import ozaru

PDF = Path(__file__).parent / "factura.pdf"
MANY = Path(__file__).parent.parent / "crates/engine/tests/corpus/sizes-and-rotations.pdf"


def png_size(png):
    assert png[:8] == b"\x89PNG\r\n\x1a\n"
    return struct.unpack(">II", png[16:24])


def test_every_format_has_its_signature():
    signatures = {
        "png": b"\x89PNG",
        "jpeg": b"\xff\xd8\xff",
        "jpg": b"\xff\xd8\xff",
        "bmp": b"BM",
        "pnm": b"P6\n",
        "tiff": b"II*\x00",
    }
    for format, start in signatures.items():
        assert ozaru.render_page(PDF, 1, format=format).startswith(start), format
    assert ozaru.render_page(PDF, 1, format="pnm", gray=True).startswith(b"P5\n")


def test_dpi_is_scale_and_goes_into_the_file():
    by_dpi = ozaru.render_page(PDF, 1, dpi=144)
    assert png_size(by_dpi) == png_size(ozaru.render_page(PDF, 1, scale=2))
    # pHYs: 144 dots per inch is 5669 per meter.
    at = by_dpi.index(b"pHYs")
    assert struct.unpack(">II", by_dpi[at + 4 : at + 12]) == (5669, 5669)
    jpeg = ozaru.render_page(PDF, 1, dpi=300, format="jpeg")
    assert jpeg[6:11] == b"JFIF\x00" and struct.unpack(">H", jpeg[14:16]) == (300,)


def test_quality_changes_the_size_of_a_jpeg():
    low = ozaru.render_page(PDF, 1, format="jpeg", quality=20)
    high = ozaru.render_page(PDF, 1, format="jpeg", quality=95)
    assert len(low) < len(high)


def test_gray_and_alpha():
    gray = ozaru.render_page(PDF, 1, gray=True)
    assert gray[25] == 0  # PNG color type 0: gray
    alpha = ozaru.render_page(PDF, 1, alpha=True)
    assert alpha[25] == 6  # PNG color type 6: RGB and alpha


def test_a_part_of_the_page():
    whole = png_size(ozaru.render_page(PDF, 1, scale=2))
    part = png_size(ozaru.render_page(PDF, 1, scale=2, clip=(10, 20, 110, 70)))
    assert part == (200, 100) and whole[0] > 200
    with pytest.raises(ValueError, match="outside"):
        ozaru.render_page(PDF, 1, clip=(5000, 5000, 6000, 6000))
    with pytest.raises(ValueError, match="clip"):
        ozaru.render_page(PDF, 1, clip=(10, 10, 5, 5))


def test_bad_arguments():
    with pytest.raises(ValueError, match="format"):
        ozaru.render_page(PDF, 1, format="gif")
    with pytest.raises(ValueError, match="quality"):
        ozaru.render_page(PDF, 1, format="jpeg", quality=0)
    with pytest.raises(ValueError, match="dpi"):
        ozaru.render_page(PDF, 1, dpi=-5)


def test_document_and_page_render_the_same():
    pdf = ozaru.open(PDF)
    assert pdf.render(1, format="jpeg", dpi=100) == ozaru.render_page(PDF, 1, format="jpeg", dpi=100)
    assert pdf[0].render(gray=True, clip=(0, 0, 50, 50)) == ozaru.render_page(PDF, 1, gray=True, clip=(0, 0, 50, 50))


def test_render_pages_writes_a_file_for_each_page(tmp_path):
    count = ozaru.page_count(MANY)
    paths = ozaru.render_pages(MANY, tmp_path / "out", format="jpeg", dpi=50)
    assert [p.name for p in paths] == [f"page-{n}.jpg" for n in range(1, count + 1)]
    for number, path in enumerate(paths, start=1):
        assert path.read_bytes() == ozaru.render_page(MANY, number, format="jpeg", dpi=50)
    some = ozaru.render_pages(MANY, tmp_path / "some", pages=[3, 1], format="pnm", gray=True, prefix="scan")
    assert [p.name for p in some] == ["scan-3.pgm", "scan-1.pgm"]
    assert ozaru.open(MANY).render_pages(tmp_path / "doc", pages=[2]) == [tmp_path / "doc" / "page-2.png"]


def test_render_pages_errors(tmp_path):
    with pytest.raises(ValueError, match="prefix"):
        ozaru.render_pages(PDF, tmp_path, prefix="a/b")
    file = tmp_path / "file"
    file.write_text("x")
    with pytest.raises(ValueError, match="not a folder"):
        ozaru.render_pages(PDF, file)
    with pytest.raises(IndexError):
        ozaru.render_pages(PDF, tmp_path / "x", pages=[99])


def test_mesh_gradients_are_drawn():
    meshes = Path(__file__).parent.parent / "crates/engine/tests/files/meshes/shadings-mesh.pdf"
    pgm = ozaru.render_page(meshes, 1, format="pnm", gray=True)
    header = b"P5\n300 300\n255\n"
    assert pgm.startswith(header)
    painted = sum(1 for v in pgm[len(header) :] if v < 250)
    # Most of the page is covered by the meshes.
    assert painted > 300 * 300 // 3
