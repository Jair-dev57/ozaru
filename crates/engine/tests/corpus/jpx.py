"""Makes the JPEG 2000 files of `tests/files/jpx` with Pillow (OpenJPEG), and
next to each the pixels OpenJPEG decodes from it (`.raw`: the samples of each
pixel, 8 bits, with the mode in the name of the test), the reference of
`tests/jpx_decode.rs`."""

from pathlib import Path

from PIL import Image

OUT = Path(__file__).parent.parent / "files" / "jpx"
OUT.mkdir(exist_ok=True)

W, H = 83, 61
rgb = Image.new("RGB", (W, H))
for y in range(H):
    for x in range(W):
        edge = 60 if (x // 9 + y // 7) % 2 == 0 else 0
        rgb.putpixel((x, y), ((x * 3 + edge) % 256, (y * 4) % 256, ((x + y) * 2 + edge // 2) % 256))
rgba = rgb.convert("RGBA")
rgba.putalpha(Image.linear_gradient("L").resize((W, H)))
gray = rgb.convert("L")

cases = {
    "rgb-lossless": (rgb, {}),
    "rgb-lossless-j2k": (rgb, {"no_jp2": True}),
    "gray-lossless": (gray, {}),
    "rgb-lossy": (rgb, {"irreversible": True, "quality_mode": "rates", "quality_layers": [8]}),
    "gray-lossy": (gray, {"irreversible": True, "quality_mode": "rates", "quality_layers": [10]}),
    "rgb-no-mct": (rgb, {"mct": 0}),
    "rgb-layers": (rgb, {"quality_mode": "rates", "quality_layers": [40, 20, 0]}),
    "rgb-tiles": (rgb, {"tile_size": (32, 24)}),
    "rgb-tiles-offset": (rgb, {"tile_size": (32, 32), "tile_offset": (5, 3), "offset": (7, 4)}),
    "rgb-levels-1": (rgb, {"num_resolutions": 2}),
    "rgb-levels-5": (rgb, {"num_resolutions": 6}),
    "rgb-small-blocks": (rgb, {"codeblock_size": (8, 8)}),
    "rgb-precincts": (rgb, {"precinct_size": (32, 32), "progression": "RPCL"}),
    "rgb-rlcp": (rgb, {"progression": "RLCP", "quality_mode": "rates", "quality_layers": [30, 0]}),
    "rgb-pcrl": (rgb, {"progression": "PCRL", "precinct_size": (32, 32), "codeblock_size": (16, 16)}),
    "rgb-cprl": (rgb, {"progression": "CPRL", "precinct_size": (64, 64), "codeblock_size": (32, 32)}),
    "rgba-lossless": (rgba, {}),
    "rgb-lossy-tiles": (rgb, {"irreversible": True, "tile_size": (40, 40), "quality_mode": "dB", "quality_layers": [38]}),
    "rgb-plt": (rgb, {"plt": True}),
}
for name, (image, options) in cases.items():
    suffix = ".j2k" if options.get("no_jp2") else ".jp2"
    path = OUT / (name + suffix)
    image.save(path, **options)
    decoded = Image.open(path)
    decoded.load()
    path.with_suffix(".raw").write_bytes(decoded.tobytes())
    print(path.name, decoded.mode, decoded.size, path.stat().st_size)
