"""Makes the BMP files of `tests/files/bmp` with ImageMagick and Pillow, and
next to each the pixels Pillow reads from it as RGBA (`.rgba`), the reference
of `tests/bmp_read.rs`."""

import subprocess
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parent.parent / "files" / "bmp"
OUT.mkdir(exist_ok=True)

# A picture with every kind of pixel: a gradient, flat colors and a gray band.
base = Image.new("RGBA", (37, 23))
for y in range(23):
    for x in range(37):
        a = 255 if x < 30 else 40 + x * 5
        base.putpixel((x, y), ((x * 7) % 256, (y * 11) % 256, (x * y) % 256, a))
base.save(OUT / "_base.png")

def magick(name, *options, source="_base.png"):
    subprocess.run(["magick", str(OUT / source), *options, str(OUT / name)], check=True)

magick("rgb24.bmp", "-alpha", "off", "-type", "TrueColor")
magick("rgb24-bmp3.bmp", "-alpha", "off", "-type", "TrueColor", "-define", "bmp:format=bmp3") if False else None
subprocess.run(["magick", str(OUT / "_base.png"), "-alpha", "off", "-type", "TrueColor", "BMP3:" + str(OUT / "rgb24-v3.bmp")], check=True)
subprocess.run(["magick", str(OUT / "_base.png"), "-alpha", "off", "-type", "TrueColor", "BMP2:" + str(OUT / "rgb24-os2.bmp")], check=True)
magick("argb32.bmp", "-define", "bmp:format=bmp4")
magick("rgb565.bmp", "-alpha", "off", "-define", "bmp:subtype=RGB565")
magick("argb1555.bmp", "-define", "bmp:subtype=ARGB1555")
magick("palette8.bmp", "-alpha", "off", "-colors", "200", "-type", "Palette")
subprocess.run(["magick", str(OUT / "_base.png"), "-alpha", "off", "-colors", "200", "-type", "Palette", "-compress", "RLE", "BMP3:" + str(OUT / "rle8.bmp")], check=True)
magick("palette4.bmp", "-alpha", "off", "-colors", "12", "-type", "Palette", "-depth", "4")
subprocess.run(["magick", str(OUT / "_base.png"), "-alpha", "off", "-colors", "12", "-type", "Palette", "-depth", "4", "-compress", "RLE", "BMP3:" + str(OUT / "rle4.bmp")], check=True)
magick("bilevel.bmp", "-alpha", "off", "-threshold", "50%", "-type", "Bilevel")
magick("gray8.bmp", "-alpha", "off", "-colorspace", "Gray", "-type", "Grayscale")
Image.open(OUT / "_base.png").convert("RGB").transpose(Image.FLIP_TOP_BOTTOM).save(OUT / "_flip.png")
# Rows from the top: Pillow writes them bottom up, so make the header negative.
data = bytearray((OUT / "rgb24.bmp").read_bytes())
import struct
offset = struct.unpack_from("<I", data, 10)[0]
height = struct.unpack_from("<i", data, 22)[0]
width = struct.unpack_from("<i", data, 18)[0]
stride = (width * 3 + 3) // 4 * 4
rows = [data[offset + i * stride: offset + (i + 1) * stride] for i in range(height)]
data[offset:] = b"".join(reversed(rows))
struct.pack_into("<i", data, 22, -height)
(OUT / "top-down.bmp").write_bytes(bytes(data))
(OUT / "_base.png").unlink()
(OUT / "_flip.png").unlink()

for path in sorted(OUT.glob("*.bmp")):
    image = Image.open(path)
    image.load()
    rgba = image.convert("RGBA")
    path.with_suffix(".rgba").write_bytes(rgba.tobytes())
    print(path.name, image.mode, image.size, image.info.get("compression"))
