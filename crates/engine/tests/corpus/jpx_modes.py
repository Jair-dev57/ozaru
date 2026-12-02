"""Makes the JPEG 2000 files of `tests/files/jpx` that use the modes of the
code-block style (bypass, reset, termination of every pass, vertically causal
contexts, segmentation symbols) and other options Pillow doesn't give, with
glymur (OpenJPEG), and next to each the pixels OpenJPEG decodes (`.raw`)."""

from pathlib import Path

import glymur
import numpy as np

OUT = Path(__file__).parent.parent / "files" / "jpx"

W, H = 83, 61
y, x = np.mgrid[0:H, 0:W]
edge = np.where(((x // 9) + (y // 7)) % 2 == 0, 60, 0)
rgb = np.stack([(x * 3 + edge) % 256, (y * 4) % 256, ((x + y) * 2 + edge // 2) % 256], axis=-1).astype(np.uint8)
gray16 = ((x * 700 + y * 300) % 65536).astype(np.uint16)

cases = {
    # Bit 1 bypass, 2 reset, 4 termination of every pass, 8 vertically causal,
    # 16 predictable termination, 32 segmentation symbols.
    "mode-bypass": (rgb, {"modesw": 1}),
    "mode-reset": (rgb, {"modesw": 2}),
    "mode-terminate": (rgb, {"modesw": 4}),
    "mode-causal": (rgb, {"modesw": 8}),
    "mode-predictable": (rgb, {"modesw": 16}),
    "mode-segmentation": (rgb, {"modesw": 32}),
    "mode-all": (rgb, {"modesw": 63}),
    "mode-all-lossy": (rgb, {"modesw": 63, "irreversible": True, "cratios": [10]}),
    "mode-bypass-layers": (rgb, {"modesw": 1, "cratios": [20, 5, 1]}),
    "sop-eph": (rgb, {"sop": True, "eph": True}),
    "gray-16bit": (gray16, {}),
}
for name, (data, options) in cases.items():
    path = OUT / (name + ".jp2")
    path.unlink(missing_ok=True)
    glymur.Jp2k(str(path), data=data, **options)
    decoded = glymur.Jp2k(str(path))[:]
    if decoded.dtype == np.uint16:
        decoded = (decoded >> 8).astype(np.uint8)
    path.with_suffix(".raw").write_bytes(decoded.astype(np.uint8).tobytes())
    print(path.name, decoded.shape, path.stat().st_size)
