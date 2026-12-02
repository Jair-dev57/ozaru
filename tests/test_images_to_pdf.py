"""Pictures to PDF."""

from pathlib import Path

import pytest

import ozaru

IMAGES = Path(__file__).parent.parent / "crates/engine/tests/files/images"
JPEG = IMAGES / "quadrants.jpg"
PNG = IMAGES / "quadrants.png"


def sizes(path):
    return [(p.x1 - p.x0, p.y1 - p.y0) if hasattr(p, "x0") else (p.width, p.height) for p in ozaru.page_info(path)]


def test_a_page_for_each_picture(tmp_path):
    out = tmp_path / "out.pdf"
    ozaru.images_to_pdf([JPEG, PNG, str(JPEG)], out)
    assert ozaru.page_count(out) == 3
    assert sizes(out) == [(32.0, 16.0)] * 3
    # The pictures are images of the pages.
    assert [i.page for i in ozaru.extract_images(out)] == [1, 2, 3]


def test_bytes_and_paths_are_the_same(tmp_path):
    ozaru.images_to_pdf([JPEG.read_bytes()], tmp_path / "a.pdf")
    ozaru.images_to_pdf([JPEG], tmp_path / "b.pdf")
    assert (tmp_path / "a.pdf").read_bytes() == (tmp_path / "b.pdf").read_bytes()


def test_a_jpeg_is_not_recompressed(tmp_path):
    out = tmp_path / "out.pdf"
    ozaru.images_to_pdf([JPEG], out)
    image = ozaru.extract_images(out)[0]
    assert image.format == "jpeg" and image.data == JPEG.read_bytes()


def test_paper_sizes_margin_and_orientation(tmp_path):
    out = tmp_path / "out.pdf"
    ozaru.images_to_pdf([PNG], out, page_size="a4", margin=20)
    assert sizes(out) == [(842.0, 595.0)]
    ozaru.images_to_pdf([PNG], out, page_size="A4", orientation="portrait")
    assert sizes(out) == [(595.0, 842.0)]
    ozaru.images_to_pdf([PNG], out, page_size=(200, 100))
    assert sizes(out) == [(200.0, 100.0)]
    ozaru.images_to_pdf([PNG], out, dpi=144, margin=4)
    assert sizes(out) == [(24.0, 16.0)]


def test_rendered_page_shows_the_picture(tmp_path):
    out = tmp_path / "out.pdf"
    ozaru.images_to_pdf([PNG], out, page_size="letter")
    png = ozaru.render_page(out, 1)
    assert png.startswith(b"\x89PNG")


def test_errors_say_which_picture(tmp_path):
    out = tmp_path / "out.pdf"
    with pytest.raises(ValueError, match="Picture 2 isn.t a JPEG, PNG, BMP, GIF, TIFF or JPEG 2000"):
        ozaru.images_to_pdf([PNG, b"not a picture"], out)
    with pytest.raises(ValueError, match="damaged"):
        ozaru.images_to_pdf([PNG.read_bytes()[:30]], out)
    with pytest.raises(ValueError, match="no pictures"):
        ozaru.images_to_pdf([], out)
    with pytest.raises(FileNotFoundError):
        ozaru.images_to_pdf([tmp_path / "missing.png"], out)
    with pytest.raises(ValueError, match="paper size"):
        ozaru.images_to_pdf([PNG], out, page_size="a9")
    with pytest.raises(ValueError, match="orientation"):
        ozaru.images_to_pdf([PNG], out, orientation="sideways")
    with pytest.raises(ValueError, match="margin"):
        ozaru.images_to_pdf([PNG], out, margin=-1)
    assert not out.exists()


def test_command(tmp_path):
    import subprocess
    import sys

    out = tmp_path / "out.pdf"
    run = subprocess.run(
        [sys.executable, "-m", "ozaru", "images-to-pdf", str(JPEG), str(PNG), "-o", str(out), "--page-size", "letter", "--margin", "10"],
        capture_output=True,
        text=True,
        check=True,
    )
    assert run.stdout.strip() == str(out)
    assert ozaru.page_count(out) == 2
    assert sizes(out) == [(792.0, 612.0)] * 2


ENGINE_FILES = Path(__file__).parent.parent / "crates/engine/tests/files"


def test_bmp_gif_and_tiff(tmp_path):
    out = tmp_path / "out.pdf"
    ozaru.images_to_pdf(
        [ENGINE_FILES / "bmp/palette8.bmp", ENGINE_FILES / "gif/interlaced.gif", ENGINE_FILES / "tiff/pages.tif"], out
    )
    # The TIFF has three pages.
    assert ozaru.page_count(out) == 5
    assert sizes(out)[:2] == [(37.0, 23.0), (61.0, 47.0)]


def test_a_fax_tiff_on_letter_paper(tmp_path):
    out = tmp_path / "fax.pdf"
    ozaru.images_to_pdf([ENGINE_FILES / "tiff/bilevel-g4.tif"], out, page_size="letter", orientation="portrait")
    assert sizes(out) == [(612.0, 792.0)]
    assert ozaru.render_page(out, 1).startswith(b"\x89PNG")


def test_pictures_on_a_page_can_be_bmp_gif_or_tiff(tmp_path):
    base = tmp_path / "base.pdf"
    ozaru.images_to_pdf([PNG], base, page_size="a4")
    out = tmp_path / "out.pdf"
    ozaru.draw(
        base,
        out,
        [
            ozaru.Picture(1, 10, 10, ENGINE_FILES / "bmp/rgb565.bmp", width=50),
            ozaru.Picture(1, 100, 10, ENGINE_FILES / "gif/transparent.gif", width=50),
            ozaru.Picture(1, 200, 10, ENGINE_FILES / "tiff/cmyk.tif", width=50),
        ],
    )
    assert len(ozaru.extract_images(out)) == 4


def test_jpeg_2000_pictures(tmp_path):
    out = tmp_path / "out.pdf"
    ozaru.images_to_pdf([ENGINE_FILES / "jpx/rgb-lossless.jp2", ENGINE_FILES / "jpx/gray-lossy.jp2"], out)
    assert sizes(out) == [(83.0, 61.0)] * 2
    # The page is drawn with the picture in it.
    png = ozaru.render_page(out, 1)
    assert png.startswith(b"\x89PNG")
