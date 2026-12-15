"""Where each image is on its page: matrix, quad, turn, mirror and resolution."""

import math

import pytest

import ozaru


def image_pdf(content: str, extra: str = "", resources: str = "") -> bytes:
    pixels = bytes([0, 85, 170, 255])  # 2 x 2, gray
    objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R "
        f"/Resources << /XObject << /Im 5 0 R >> {resources} >> >>",
        f"<< /Length {len(content)} >>\nstream\n{content}\nendstream",
        None,
    ]
    out = b"%PDF-1.7\n"
    offsets = []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        if body is None:
            head = f"{number} 0 obj\n<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 4 {extra} >>\nstream\n"
            out += head.encode() + pixels + b"\nendstream\nendobj\n"
        else:
            out += f"{number} 0 obj\n{body}\nendobj\n".encode()
    start = len(out)
    out += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode()
    for offset in offsets:
        out += f"{offset:010d} 00000 n \n".encode()
    out += f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n".encode()
    return out


def only(content: str):
    (image,) = ozaru.extract_images(image_pdf(content))
    return image


def test_a_plain_image():
    image = only("q 100 0 0 50 20 10 cm /Im Do Q")
    assert image.matrix == (100.0, 0.0, 0.0, 50.0, 20.0, 40.0)
    ul, ur, ll, lr = image.quad
    assert (ul, ur, ll, lr) == ((20.0, 40.0), (120.0, 40.0), (20.0, 90.0), (120.0, 90.0))
    assert (image.rotation, image.flipped) == (0.0, False)
    assert image.display_size == (100.0, 50.0)
    assert image.dpi == (2 / 100 * 72, 2 / 50 * 72)
    assert (image.colorspace, image.bpc, image.mask, image.opacity) == ("DeviceGray", 8, False, 1.0)
    assert image.xref == 5 and not image.inline
    assert image.bbox == (20.0, 40.0, 120.0, 90.0)


def test_a_turned_image():
    # Turned 90 degrees counterclockwise: its right edge points up the page.
    image = only("q 0 40 -40 0 100 20 cm /Im Do Q")
    assert image.rotation == pytest.approx(90.0)
    assert not image.flipped
    assert image.display_size == pytest.approx((40.0, 40.0))
    ul, ur, ll, lr = image.quad
    assert ur[1] < ul[1] and ur[0] == pytest.approx(ul[0])


def test_a_mirrored_image():
    assert only("q -100 0 0 50 120 10 cm /Im Do Q").flipped
    assert only("q 100 0 0 -50 20 60 cm /Im Do Q").flipped


def test_opacity_and_a_stencil_mask():
    data = image_pdf("q /G gs 100 0 0 50 0 0 cm /Im Do Q", resources="/ExtGState << /G << /ca 0.5 >> >>")
    (image,) = ozaru.extract_images(data)
    assert image.opacity == 0.5
    stencil = image_pdf("q 10 0 0 10 0 0 cm /Im Do Q", "/ImageMask true")
    stencil = stencil.replace(b"/ColorSpace /DeviceGray /BitsPerComponent 8", b"/BitsPerComponent 1")
    (mask,) = ozaru.extract_images(stencil)
    assert mask.mask and mask.bpc == 1 and mask.colorspace is None


def test_an_inline_image_has_no_xref():
    content = "q 20 0 0 20 5 5 cm BI /W 1 /H 1 /BPC 8 /CS /G ID \x80 EI Q"
    (image,) = ozaru.extract_images(image_pdf(content))
    assert image.inline and image.xref is None


def test_equality_still_tells_placements_apart():
    a = ozaru.extract_images(image_pdf("q 100 0 0 50 0 0 cm /Im Do Q"))[0]
    b = ozaru.extract_images(image_pdf("q 100 0 0 50 0 0 cm /Im Do Q"))[0]
    c = ozaru.extract_images(image_pdf("q 100 0 0 50 10 0 cm /Im Do Q"))[0]
    assert a == b and hash(a) == hash(b) and a != c


def test_data_false_only_locates_the_images():
    data = image_pdf("q 100 0 0 50 20 10 cm /Im Do Q")
    full = ozaru.extract_images(data)[0]
    (light,) = ozaru.extract_images(data, data=False)
    assert light.data is None and light.format is None
    assert (light.matrix, light.bbox, light.dpi, light.xref) == (full.matrix, full.bbox, full.dpi, full.xref)
    assert (light.width, light.height, light.colorspace, light.bpc) == (2, 2, "DeviceGray", 8)
    with pytest.raises(ValueError, match="wasn't read"):
        light.save("x.png")
