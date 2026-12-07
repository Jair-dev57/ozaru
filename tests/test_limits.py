import zlib
from pathlib import Path

import pytest

import ozaru


def slow_pdf() -> bytes:
    """A page of millions of operations in a few kilobytes."""
    content = zlib.compress(b"0 0 m S\n" * (1 << 20), 9)
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Contents 4 0 R >>",
        b"<< /Filter /FlateDecode /Length %d >>\nstream\n" % len(content) + content + b"\nendstream",
    ]
    data = bytearray(b"%PDF-1.7\n")
    for number, body in enumerate(objects, 1):
        data += b"%d 0 obj\n" % number + body + b"\nendobj\n"
    return bytes(data + b"trailer\n<< /Root 1 0 R >>\n%%EOF\n")


SLOW = slow_pdf()
PDF = Path(__file__).parent / "factura.pdf"


@pytest.fixture(autouse=True)
def default_limits():
    yield
    ozaru.set_limits()


@pytest.mark.parametrize(
    "call",
    [
        lambda out: ozaru.extract_text(SLOW),
        lambda out: ozaru.render_page(SLOW, 1),
        lambda out: ozaru.validate(SLOW),
        lambda out: ozaru.compress(SLOW, out),
    ],
)
def test_a_call_that_takes_too_long_is_stopped_and_writes_nothing(tmp_path, call):
    ozaru.set_limits(timeout=0.01)
    with pytest.raises(TimeoutError, match="set_limits"):
        call(tmp_path / "out.pdf")
    assert not (tmp_path / "out.pdf").exists()


def test_a_document_still_reads_after_its_time_ran_out():
    document = ozaru.open(SLOW)
    ozaru.set_limits(timeout=0.01)
    with pytest.raises(TimeoutError):
        document.text
    ozaru.set_limits(timeout=300)
    assert document.text == ""


def test_limits_apply_until_they_are_set_again(tmp_path):
    ozaru.set_limits(max_pages=1)
    with pytest.raises(ValueError):
        ozaru.extract_text(PDF)
    ozaru.set_limits()
    assert ozaru.page_count(PDF) == 3


@pytest.mark.parametrize("timeout", [0, -1, float("nan"), float("inf")])
def test_the_timeout_must_be_a_positive_number(timeout):
    with pytest.raises(ValueError, match="positive"):
        ozaru.set_limits(timeout=timeout)
