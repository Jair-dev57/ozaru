"""Makes the CFF fonts of the subsetting tests from the engine's own sans font
(OzaruStdSans, a subset of Liberation Sans under the SIL Open Font License).

Run with fontTools: python make.py. Writes ozaru-sans-cff.otf, an OpenType font
with CFF outlines, and ozaru-sans.cff, its bare CFF table, as /FontFile3 holds
it with /Subtype /Type1C.
"""

from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.t2CharStringPen import T2CharStringPen
from fontTools.ttLib import TTFont

here = Path(__file__).parent
source = TTFont(here / "../../../src/fonts/data/standard/OzaruStdSans-Regular.ttf")
order = source.getGlyphOrder()
glyphs = source.getGlyphSet()
metrics = source["hmtx"].metrics
charstrings = {}
for name in order:
    pen = T2CharStringPen(metrics[name][0], glyphs)
    glyphs[name].draw(pen)
    charstrings[name] = pen.getCharString()

builder = FontBuilder(source["head"].unitsPerEm, isTTF=False)
builder.setupGlyphOrder(order)
builder.setupCharacterMap(source.getBestCmap())
builder.setupCFF("OzaruStdSans-CFF", {"FullName": "Ozaru Std Sans CFF"}, charstrings, {})
builder.setupHorizontalMetrics(metrics)
builder.setupHorizontalHeader(ascent=905, descent=-212)
builder.setupNameTable({"familyName": "Ozaru Std Sans CFF", "styleName": "Regular"})
builder.setupOS2()
builder.setupPost()
builder.save(here / "ozaru-sans-cff.otf")
font = TTFont(here / "ozaru-sans-cff.otf")
(here / "ozaru-sans.cff").write_bytes(font.reader["CFF "])
