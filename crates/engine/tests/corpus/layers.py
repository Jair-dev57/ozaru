"""Makes tests/files/layers/layers.pdf: one page whose content is in layers
(optional content), written by hand so that every way of marking it is there.

    python3 layers.py ../files/layers

Each line of text says whether it should show with the default configuration:
"shown ..." lines show, "HIDDEN ..." lines don't. The hidden layer also paints a
red square, has a red annotation, and a form with text. "Design" is a layer for
designing, hidden by the configuration: Poppler and MuPDF hide it, though the
configuration is for viewing.
"""

import sys
from pathlib import Path

OUT = Path(sys.argv[1])

lines = [
    (None, "shown always"),
    ("/L1", "shown layer one"),
    ("/L2", "HIDDEN layer two"),
    ("/L3", "HIDDEN design layer"),
    ("/AnyOn", "shown any of one and two"),
    ("/AllOn", "HIDDEN all of one and two"),
    ("/NotTwo", "shown not two"),
    ("/AndOneTwo", "HIDDEN one and two"),
]
content = []
y = 760
for oc, text in lines:
    show = f"BT /F1 12 Tf 72 {y} Td ({text}) Tj ET"
    content.append(f"/OC {oc} BDC {show} EMC" if oc else show)
    y -= 20
# Nested: a span inside the hidden layer, then a sequence after it that shows.
content.append(f"/OC /L2 BDC /Span <</ActualText (x)>> BDC BT /F1 12 Tf 72 {y} Td (HIDDEN nested) Tj ET EMC EMC")
y -= 20
content.append(f"/Span <<>> BDC BT /F1 12 Tf 72 {y} Td (shown after the hidden one) Tj ET EMC")
y -= 20
# The hidden layer's state still applies: its text moves the position.
content.append(f"BT /F1 12 Tf 72 {y} Td /OC /L2 BDC (HIDDEN start ) Tj EMC (shown end) Tj ET")
y -= 20
# A red square in the hidden layer, a green one shown; and the hidden form.
content.append("/OC /L2 BDC 1 0 0 rg 300 300 100 100 re f EMC")
content.append("0 1 0 rg 300 150 100 100 re f")
content.append("/Fm1 Do")
stream = "\n".join(content).encode()

form = b"BT /F1 12 Tf 72 100 Td (HIDDEN form) Tj ET"
look = b"1 0 0 rg 0 0 50 50 re f"
objects = {
    1: b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [10 0 R 11 0 R 12 0 R] "
       b"/D << /Name (Default) /Order [10 0 R 11 0 R 12 0 R] /ON [10 0 R] /OFF [11 0 R 12 0 R] "
       b"/Locked [10 0 R] >> >> >>",
    2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Annots [20 0 R] "
       b"/Resources << /Font << /F1 5 0 R >> /XObject << /Fm1 6 0 R >> /Properties << "
       b"/L1 10 0 R /L2 11 0 R /L3 12 0 R /AnyOn 13 0 R /AllOn 14 0 R /NotTwo 15 0 R /AndOneTwo 16 0 R >> >> >>",
    4: b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"\nendstream",
    5: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    6: b"<< /Type /XObject /Subtype /Form /BBox [0 0 612 792] /OC 11 0 R "
       b"/Resources << /Font << /F1 5 0 R >> >> /Length %d >>\nstream\n" % len(form) + form + b"\nendstream",
    10: b"<< /Type /OCG /Name (Layer one) >>",
    11: b"<< /Type /OCG /Name (Layer two) >>",
    12: b"<< /Type /OCG /Name (Design) /Intent /Design >>",
    13: b"<< /Type /OCMD /OCGs [10 0 R 11 0 R] >>",
    14: b"<< /Type /OCMD /OCGs [10 0 R 11 0 R] /P /AllOn >>",
    15: b"<< /Type /OCMD /VE [/Not 11 0 R] >>",
    16: b"<< /Type /OCMD /VE [/And 10 0 R [/Or 11 0 R]] /OCGs 10 0 R >>",
    20: b"<< /Type /Annot /Subtype /Square /Rect [450 600 500 650] /OC 11 0 R /AP << /N 21 0 R >> >>",
    21: b"<< /Type /XObject /Subtype /Form /BBox [0 0 50 50] /Length %d >>\nstream\n" % len(look) + look + b"\nendstream",
}
out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
offsets = {}
for number in sorted(objects):
    offsets[number] = len(out)
    out += b"%d 0 obj\n" % number + objects[number] + b"\nendobj\n"
size = max(objects) + 1
xref = len(out)
out += b"xref\n0 %d\n0000000000 65535 f \n" % size
for number in range(1, size):
    out += b"%010d 00000 n \n" % offsets[number] if number in offsets else b"0000000000 65535 f \n"
out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (size, xref)
OUT.mkdir(parents=True, exist_ok=True)
(OUT / "layers.pdf").write_bytes(out)
print(OUT / "layers.pdf")
