"""Makes the TIFF files of `tests/files/tiff` with Pillow and ImageMagick, and
next to each the pixels Pillow reads from each of its pages as RGBA (`.rgba`,
the pages one after the other), the reference of `tests/tiff_read.rs`."""

import subprocess
from pathlib import Path

from PIL import Image, ImageSequence

OUT = Path(__file__).parent.parent / "files" / "tiff"
OUT.mkdir(exist_ok=True)

base = Image.new("RGBA", (45, 33))
for y in range(33):
    for x in range(45):
        base.putpixel((x, y), ((x * 5) % 256, (y * 7) % 256, ((x + 2 * y) * 3) % 256, 255 if x < 35 else 60 + x * 4))
rgb = base.convert("RGB")
# Text-like black and white, as faxes are.
bilevel = Image.new("1", (90, 40), 1)
for y in range(40):
    for x in range(90):
        if (x // 3 + y // 5) % 4 == 0 or (5 < y < 9 and x % 7 < 5):
            bilevel.putpixel((x, y), 0)

rgb.save(OUT / "rgb-raw.tif")
rgb.save(OUT / "rgb-lzw.tif", compression="tiff_lzw")
rgb.save(OUT / "rgb-deflate.tif", compression="tiff_adobe_deflate")
rgb.save(OUT / "rgb-packbits.tif", compression="packbits")
rgb.save(OUT / "rgb-jpeg.tif", compression="jpeg", quality=95)
base.save(OUT / "rgba-lzw.tif", compression="tiff_lzw")
rgb.convert("L").save(OUT / "gray-raw.tif")
rgb.convert("P", palette=Image.ADAPTIVE, colors=60).save(OUT / "palette.tif")
rgb.convert("CMYK").save(OUT / "cmyk.tif")
bilevel.save(OUT / "bilevel-raw.tif")
bilevel.save(OUT / "bilevel-g4.tif", compression="group4")
bilevel.save(OUT / "bilevel-g3.tif", compression="group3")
bilevel.save(OUT / "bilevel-ccitt.tif", compression="tiff_ccitt")
bilevel.save(OUT / "bilevel-packbits.tif", compression="packbits")
# Three pages.
pages = [rgb, rgb.rotate(90, expand=True), rgb.convert("L")]
pages[0].save(OUT / "pages.tif", save_all=True, append_images=pages[1:], compression="tiff_lzw")
rgb.save(OUT / "_base.png")
base.save(OUT / "_alpha.png")
bilevel.save(OUT / "_bilevel.png")

def magick(name, *options, source="_base.png"):
    subprocess.run(["magick", str(OUT / source), *options, str(OUT / name)], check=True)

magick("tiles.tif", "-define", "tiff:tile-geometry=16x16", "-compress", "LZW")
magick("predictor.tif", "-compress", "LZW", "-define", "tiff:predictor=2")
magick("planar.tif", "-interlace", "plane", "-compress", "None")
magick("rgb16-big-endian.tif", "-depth", "16", "-define", "tiff:endian=msb", "-compress", "Zip", "-define", "tiff:predictor=2")
magick("gray4.tif", "-colorspace", "Gray", "-depth", "4", "-compress", "None")
magick("fill-order.tif", "-define", "tiff:fill-order=lsb", "-compress", "Group4", source="_bilevel.png")
magick("white-is-zero.tif", "-define", "tiff:photometric=min-is-white", "-compress", "None", source="_bilevel.png")
magick("associated-alpha.tif", "-define", "tiff:alpha=associated", "-compress", "None", source="_alpha.png")
magick("strips.tif", "-define", "tiff:rows-per-strip=5", "-compress", "Zip")
magick("ycbcr-jpeg.tif", "-compress", "JPEG", "-quality", "95", "-sampling-factor", "2x2")
for name in ("_base.png", "_alpha.png", "_bilevel.png"):
    (OUT / name).unlink()

for path in sorted(OUT.glob("*.tif")):
    image = Image.open(path)
    data = b""
    count = 0
    for page in ImageSequence.Iterator(image):
        data += page.convert("RGBA").tobytes()
        count += 1
    path.with_suffix(".rgba").write_bytes(data)
    print(path.name, image.mode, image.size, image.info.get("compression"), count)
