"""Every function reads a PDF from a path, bytes, a file object or a URL."""

import contextlib
import functools
import http.server
import io
import threading
from pathlib import Path

import pytest

import ozaru
from ozaru._cli import main

FILES = Path(__file__).parent
PDF = FILES / "factura.pdf"
DATA = PDF.read_bytes()


def test_bytes_bytearray_and_memoryview():
    expected = ozaru.extract_text(PDF)
    assert ozaru.extract_text(DATA) == expected
    assert ozaru.extract_text(bytearray(DATA)) == expected
    assert ozaru.extract_text(memoryview(DATA)) == expected
    assert ozaru.page_count(DATA) == 3


def test_file_objects():
    with open(PDF, "rb") as file:
        assert ozaru.page_count(file) == 3
    assert ozaru.page_count(io.BytesIO(DATA)) == 3
    assert ozaru.metadata(io.BytesIO(DATA)) == ozaru.metadata(PDF)


def test_text_mode_file_is_explained():
    with open(PDF, encoding="latin-1") as file:
        with pytest.raises(ValueError, match="binary mode"):
            ozaru.page_count(file)


def test_wrong_type_is_a_type_error():
    with pytest.raises(TypeError, match="bytes"):
        ozaru.page_count(42)


def test_every_reader_takes_bytes():
    assert ozaru.extract_words(DATA) == ozaru.extract_words(PDF)
    assert ozaru.extract_blocks(DATA) == ozaru.extract_blocks(PDF)
    assert ozaru.page_info(DATA) == ozaru.page_info(PDF)
    assert ozaru.annotations(DATA) == ozaru.annotations(PDF)
    assert ozaru.form_fields(DATA) == ozaru.form_fields(PDF)
    assert ozaru.permissions(DATA) == ozaru.permissions(PDF)
    assert len(ozaru.extract_images(DATA)) == len(ozaru.extract_images(PDF))
    assert ozaru.render_page(DATA, 1) == ozaru.render_page(PDF, 1)


def test_writers_take_bytes(tmp_path):
    ozaru.rotate(DATA, tmp_path / "r.pdf", 90, pages=[1])
    assert ozaru.page_info(tmp_path / "r.pdf")[0].rotation == 90
    ozaru.extract_pages(DATA, tmp_path / "e.pdf", [3, 1])
    assert ozaru.page_count(tmp_path / "e.pdf") == 2
    ozaru.fill_form(DATA, tmp_path / "f.pdf", {})
    ozaru.encrypt(DATA, tmp_path / "x.pdf", user_password="a")
    with pytest.raises(ozaru.PasswordError):
        ozaru.extract_text(tmp_path / "x.pdf")
    assert ozaru.page_count(tmp_path / "x.pdf", password="a") == 3


def test_split_and_merge_with_bytes(tmp_path):
    parts = ozaru.split(DATA, tmp_path / "parts")
    assert [part.name for part in parts] == ["part-1.pdf", "part-2.pdf", "part-3.pdf"]
    ozaru.merge([DATA, io.BytesIO(DATA), PDF], tmp_path / "all.pdf")
    assert ozaru.page_count(tmp_path / "all.pdf") == 9


def test_merge_names_the_damaged_file():
    with pytest.raises(ValueError, match="from memory"):
        ozaru.merge([DATA, b"not a pdf"], "unused.pdf")


def test_url():
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(FILES))
    handler.log_message = lambda *args: None
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        url = f"http://127.0.0.1:{server.server_port}/factura.pdf"
        assert ozaru.page_count(ozaru.fetch(url)) == 3
        with pytest.raises(TypeError, match="fetch"):
            ozaru.page_count(url)
        with pytest.raises(TypeError, match="fetch"):
            ozaru.validate(url.replace("http", "HTTP"))
        with pytest.raises(ValueError, match="larger"):
            ozaru.fetch(url, max_bytes=100)
        with pytest.raises(TimeoutError):
            ozaru.fetch(url, timeout=1e-9)
        with contextlib.redirect_stdout(io.StringIO()) as out:
            main(["count", url])
        assert out.getvalue().strip() == "3"
        with pytest.raises(OSError):
            ozaru.fetch(f"http://127.0.0.1:{server.server_port}/missing.pdf")
    finally:
        server.shutdown()


@pytest.mark.parametrize("url", ["file:///etc/passwd", "ftp://example.com/a.pdf", "factura.pdf"])
def test_fetch_only_takes_web_urls(url):
    with pytest.raises(ValueError, match="http"):
        ozaru.fetch(url)


def test_fetch_refuses_a_redirect_to_another_protocol():
    class Redirect(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(302)
            self.send_header("Location", "ftp://example.com/a.pdf")
            self.end_headers()

        def log_message(self, *args):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Redirect)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        with pytest.raises(ValueError, match="redirects"):
            ozaru.fetch(f"http://127.0.0.1:{server.server_port}/a.pdf")
    finally:
        server.shutdown()
