"""Makes the GIF files of `tests/files/gif` with Pillow and ImageMagick, and
next to each the pixels Pillow reads from its first picture as RGBA (`.rgba`),
the reference of `tests/gif_read.rs`."""

import subprocess
from pathlib import Path

from PIL import Image

OUT = Path(__file__).parent.parent / "files" / "gif"
OUT.mkdir(exist_ok=True)

base = Image.new("RGB", (61, 47))
for y in range(47):
    for x in range(61):
        base.putpixel((x, y), ((x * 9) % 256, (y * 13) % 256, ((x + y) * 5) % 256))

base.convert("P", palette=Image.ADAPTIVE, colors=256).save(OUT / "colors256.gif")
base.convert("P", palette=Image.ADAPTIVE, colors=4).save(OUT / "colors4.gif")
base.convert("P", palette=Image.ADAPTIVE, colors=2).save(OUT / "colors2.gif")
base.convert("L").save(OUT / "gray.gif")
base.convert("P", palette=Image.ADAPTIVE, colors=64).save(OUT / "interlaced.gif", interlace=True)
p = base.convert("P", palette=Image.ADAPTIVE, colors=32)
p.save(OUT / "transparent.gif", transparency=3)
frames = [base.convert("P", palette=Image.ADAPTIVE, colors=16), base.rotate(90).convert("P", palette=Image.ADAPTIVE, colors=16)]
frames[0].save(OUT / "animated.gif", save_all=True, append_images=frames[1:], duration=100, loop=0)
base.save(OUT / "_base.png")
# A picture smaller than its screen, placed at (10, 7), and a GIF87a.
subprocess.run(["magick", str(OUT / "_base.png"), "-crop", "30x20+0+0", "+repage", "-colors", "50", "-set", "page", "61x47+10+7", str(OUT / "offset.gif")], check=True)
subprocess.run(["magick", str(OUT / "_base.png"), "-colors", "100", "GIF87:" + str(OUT / "gif87a.gif")], check=True)
# A big flat picture, whose codes reach 12 bits and clear the table.
big = Image.new("RGB", (400, 300))
for y in range(300):
    for x in range(400):
        big.putpixel((x, y), ((x * 3) % 256, (y * 5) % 256, ((x * y) // 7) % 256))
big.convert("P", palette=Image.ADAPTIVE, colors=256).save(OUT / "big.gif")
(OUT / "_base.png").unlink()

for path in sorted(OUT.glob("*.gif")):
    image = Image.open(path)
    image.seek(0)
    image.load()
    rgba = image.convert("RGBA")
    path.with_suffix(".rgba").write_bytes(rgba.tobytes())
    print(path.name, image.mode, image.size, image.info.get("transparency"), image.info.get("version"))
