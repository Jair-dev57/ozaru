"""Compressing: saving a PDF smaller, with its pages as they were."""

import subprocess
import sys
from pathlib import Path

import pytest

import ozaru

FILES = Path(__file__).parent
PDF = FILES / "factura.pdf"  # three A4 pages


def same_pages(a, b):
    with ozaru.open(a) as first, ozaru.open(b) as second:
        assert first.page_count == second.page_count
        assert first.text == second.text
        for page in range(1, first.page_count + 1):
            assert first.render(page, scale=0.5) == second.render(page, scale=0.5)


def test_compress_keeps_the_pages_and_reports_the_sizes(tmp_path):
    out = tmp_path / "small.pdf"
    report = ozaru.compress(PDF, out)
    assert isinstance(report, ozaru.CompressReport)
    assert report.size_before == PDF.stat().st_size
    assert report.size_after == out.stat().st_size
    assert report.saved == report.size_before - report.size_after
    assert report.size_after < report.size_before
    assert 0 < report.ratio < 1
    assert b"/ObjStm" in out.read_bytes()
    same_pages(PDF, out)


def test_copies_of_the_same_pages_share_their_fonts_and_pictures(tmp_path):
    twice = tmp_path / "twice.pdf"
    ozaru.merge([PDF, PDF], twice)
    out = tmp_path / "small.pdf"
    report = ozaru.compress(twice, out)
    assert report.objects_merged > 0
    alone = ozaru.compress(PDF, tmp_path / "alone.pdf")
    # The second copy costs much less than the first: mostly its pages.
    assert report.size_after < alone.size_after * 1.5
    same_pages(twice, out)


def test_the_options_can_be_turned_off(tmp_path):
    out = tmp_path / "plain.pdf"
    report = ozaru.compress(PDF, out, object_streams=False, deflate=False, merge_duplicates=False)
    assert (report.streams_compressed, report.streams_recompressed, report.objects_merged) == (0, 0, 0)
    assert b"/ObjStm" not in out.read_bytes()
    same_pages(PDF, out)

    kept = tmp_path / "kept.pdf"
    ozaru.compress(out, kept, object_streams=None)
    assert b"/ObjStm" not in kept.read_bytes()


def test_a_protected_pdf_needs_its_password(tmp_path):
    protected = tmp_path / "protected.pdf"
    ozaru.encrypt(PDF, protected, user_password="secret")
    with pytest.raises(ozaru.PasswordError):
        ozaru.compress(protected, tmp_path / "out.pdf")
    out = tmp_path / "out.pdf"
    ozaru.compress(protected, out, password="secret")
    assert b"/Encrypt" not in out.read_bytes()
    same_pages(PDF, out)


def test_the_command(tmp_path):
    out = tmp_path / "small.pdf"
    result = subprocess.run(
        [sys.executable, "-m", "ozaru", "compress", str(PDF), "-o", str(out)],
        capture_output=True,
        text=True,
        check=True,
    )
    assert "smaller" in result.stdout
    same_pages(PDF, out)


def test_the_content_is_cleaned(tmp_path):
    # Drawing on a page wraps its content in a saved state and adds a stream:
    # cleaning joins them and drops what does nothing.
    drawn = tmp_path / "drawn.pdf"
    ozaru.add_watermark(PDF, drawn, "DRAFT")
    out = tmp_path / "clean.pdf"
    report = ozaru.compress(drawn, out)
    assert report.content_streams_cleaned >= 3
    assert report.operations_removed > 0
    same_pages(drawn, out)

    plain = ozaru.compress(drawn, tmp_path / "plain.pdf", clean=False)
    assert (plain.content_streams_cleaned, plain.operations_removed, plain.resources_removed) == (0, 0, 0)
    assert report.size_after < plain.size_after


def picture_pdf(tmp_path):
    """A page of A4 with a picture of 2380 pixels across: 288 dots per inch."""
    png = tmp_path / "page.png"
    png.write_bytes(ozaru.render_page(PDF, 1, scale=4))
    out = tmp_path / "picture.pdf"
    ozaru.images_to_pdf([png], out, page_size="a4")
    return out


def test_images_get_fewer_pixels_and_become_jpeg_only_when_asked(tmp_path):
    source = picture_pdf(tmp_path)
    lossless = ozaru.compress(source, tmp_path / "lossless.pdf")
    assert (lossless.images_downsampled, lossless.images_to_jpeg) == (0, 0)
    same_pages(source, tmp_path / "lossless.pdf")

    out = tmp_path / "small.pdf"
    report = ozaru.compress(source, out, max_dpi=100, jpeg_quality=70)
    # Text on white is smaller without loss than as JPEG: it stays so.
    assert (report.images_downsampled, report.images_to_jpeg) == (1, 0)
    assert report.image_bytes_saved > 0
    assert report.size_after < lossless.size_after / 2
    with ozaru.open(out) as pdf:
        assert pdf.page_count == 1
        [image] = pdf[0].images
        assert 820 <= image.width <= 830


def test_the_image_options_are_checked(tmp_path):
    with pytest.raises(ValueError, match="max_dpi"):
        ozaru.compress(PDF, tmp_path / "x.pdf", max_dpi=0)
    with pytest.raises(ValueError, match="jpeg_quality"):
        ozaru.compress(PDF, tmp_path / "x.pdf", jpeg_quality=101)


def test_the_command_takes_the_image_options(tmp_path):
    source = picture_pdf(tmp_path)
    out = tmp_path / "small.pdf"
    subprocess.run(
        [sys.executable, "-m", "ozaru", "compress", str(source), "-o", str(out), "--max-dpi", "100", "--jpeg-quality", "70"],
        capture_output=True,
        text=True,
        check=True,
    )
    assert out.stat().st_size < source.stat().st_size / 2


SANS = FILES.parent / "crates/engine/src/fonts/data/standard/OzaruStdSans-Regular.ttf"


def full_font_pdf(tmp_path):
    """A page of text in a TrueType font embedded whole, as some programs do."""
    font = SANS.read_bytes()
    content = b"BT /F1 24 Tf 20 60 Td (Hello, subsets!) Tj ET"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] /Contents 4 0 R "
        b"/Resources << /Font << /F1 5 0 R >> >> >>",
        b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content), content),
        b"<< /Type /Font /Subtype /TrueType /BaseFont /OzaruStdSans /Encoding /WinAnsiEncoding "
        b"/FontDescriptor 6 0 R >>",
        b"<< /Type /FontDescriptor /FontName /OzaruStdSans /Flags 32 /FontBBox [-200 -300 1200 1000] "
        b"/ItalicAngle 0 /Ascent 900 /Descent -200 /CapHeight 700 /StemV 80 /FontFile2 7 0 R >>",
        b"<< /Length %d /Length1 %d >>\nstream\n%s\nendstream" % (len(font), len(font), font),
    ]
    data = b"%PDF-1.7\n"
    offsets = []
    for number, body in enumerate(objects, start=1):
        offsets.append(len(data))
        data += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    table = len(data)
    data += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    data += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    data += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, table)
    out = tmp_path / "full-font.pdf"
    out.write_bytes(data)
    return out


def test_embedded_fonts_keep_only_the_glyphs_shown(tmp_path):
    source = full_font_pdf(tmp_path)
    out = tmp_path / "small.pdf"
    report = ozaru.compress(source, out)
    assert report.fonts_subset == 1
    assert report.font_bytes_saved > 10_000
    same_pages(source, out)
    with ozaru.open(out) as pdf:
        [line] = pdf[0].lines
        assert line.font[6] == "+" and line.font.endswith("OzaruStdSans")

    whole = ozaru.compress(source, tmp_path / "whole.pdf", subset_fonts=False)
    assert (whole.fonts_subset, whole.font_bytes_saved) == (0, 0)
    assert report.size_after < whole.size_after / 2


def test_the_command_can_keep_fonts_whole(tmp_path):
    source = full_font_pdf(tmp_path)
    small, whole = tmp_path / "small.pdf", tmp_path / "whole.pdf"
    for out, extra in [(small, []), (whole, ["--no-subset"])]:
        subprocess.run(
            [sys.executable, "-m", "ozaru", "compress", str(source), "-o", str(out), *extra],
            capture_output=True,
            text=True,
            check=True,
        )
    assert small.stat().st_size < whole.stat().st_size / 2


def test_linearized_files_put_the_first_page_first(tmp_path):
    out = tmp_path / "web.pdf"
    report = ozaru.compress(PDF, out, linearize=True)
    assert report.linearized
    data = out.read_bytes()
    assert b"/Linearized 1" in data[:1024]
    assert f"/L {len(data)}".encode() in data[:1024]
    assert b"/ObjStm" not in data
    same_pages(PDF, out)
    plain = ozaru.compress(PDF, tmp_path / "plain.pdf")
    assert not plain.linearized


def test_the_command_linearizes(tmp_path):
    out = tmp_path / "web.pdf"
    subprocess.run(
        [sys.executable, "-m", "ozaru", "compress", str(PDF), "-o", str(out), "--linearize"],
        capture_output=True,
        text=True,
        check=True,
    )
    assert b"/Linearized 1" in out.read_bytes()[:1024]
    same_pages(PDF, out)
