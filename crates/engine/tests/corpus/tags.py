"""Makes tests/files/tags/tagged.pdf: two pages with a structure tree (tags),
written by hand so that every way of tagging is there.

    python3 tags.py ../files/tags

The page draws the second column before the first, so only the tags give the
reading order. Poppler reads the tree with `pdfinfo -struct-text`.
"""

import sys
from pathlib import Path

OUT = Path(sys.argv[1])


def text(mcid, x, y, words, size=12, tag="P"):
    return f"/{tag} <</MCID {mcid}>> BDC BT /F1 {size} Tf {x} {y} Td ({words}) Tj ET EMC"


page1 = "\n".join([
    # A header the tags leave out.
    "/Artifact <</Type /Pagination>> BDC BT /F1 8 Tf 72 770 Td (Page header) Tj ET EMC",
    # The second column first.
    text(2, 320, 700, "Second piece of the paragraph."),
    text(0, 72, 740, "Annual report", 20, "H1"),
    text(1, 72, 700, "First piece of the paragraph,"),
    "/Figure <</MCID 3>> BDC 0 0 1 rg 72 560 100 100 re f EMC",
    text(4, 72, 520, "Name", tag="TH"),
    text(5, 200, 520, "Amount", tag="TH"),
    text(6, 72, 500, "Ada", tag="TD"),
    text(7, 200, 500, "42", tag="TD"),
    text(8, 72, 460, "1.", tag="Lbl"),
    text(9, 90, 460, "First item", tag="LBody"),
    text(10, 72, 420, "Visit the site"),
    "/Span <</MCID 11 /ActualText (ozaru)>> BDC BT /F1 12 Tf 72 380 Td (o z a r u) Tj ET EMC",
    text(12, 72, 360, "PDF/UA"),
])
page2 = text(0, 72, 740, "Text of the second page.")

objects = {
    1: b"<< /Type /Catalog /Pages 2 0 R /Lang (es-CO) /MarkInfo << /Marked true >> /StructTreeRoot 30 0 R >>",
    2: b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
    3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R /StructParents 0 "
       b"/Annots [20 0 R] /Resources << /Font << /F1 7 0 R >> >> >>",
    4: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /StructParents 1 "
       b"/Resources << /Font << /F1 7 0 R >> >> >>",
    7: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    20: b"<< /Type /Annot /Subtype /Link /Rect [72 415 170 432] /Border [0 0 0] "
        b"/A << /S /URI /URI (https://example.com) >> /StructParent 2 >>",
    30: b"<< /Type /StructTreeRoot /K 31 0 R /ParentTree 50 0 R /ParentTreeNextKey 3 "
        b"/RoleMap << /Heading1 /H1 /Para /P >> >>",
    # The document, and its parts in reading order.
    31: b"<< /Type /StructElem /S /Document /P 30 0 R /K [32 0 R 33 0 R 34 0 R 35 0 R 40 0 R 44 0 R 45 0 R 46 0 R 47 0 R] >>",
    32: b"<< /Type /StructElem /S /Heading1 /P 31 0 R /Pg 3 0 R /K 0 /T (Title) >>",
    33: b"<< /Type /StructElem /S /Para /P 31 0 R /Pg 3 0 R /K [1 2] /Lang (en-US) >>",
    34: b"<< /Type /StructElem /S /Figure /P 31 0 R /Pg 3 0 R /K 3 /Alt (A blue square, the logo) "
        b"/A << /O /Layout /BBox [72 560 172 660] >> >>",
    35: b"<< /Type /StructElem /S /Table /P 31 0 R /Pg 3 0 R /K [36 0 R 37 0 R] >>",
    36: b"<< /Type /StructElem /S /TR /P 35 0 R /Pg 3 0 R /K [38 0 R 39 0 R] >>",
    37: b"<< /Type /StructElem /S /TR /P 35 0 R /Pg 3 0 R /K [41 0 R 42 0 R] >>",
    38: b"<< /Type /StructElem /S /TH /P 36 0 R /Pg 3 0 R /K 4 >>",
    39: b"<< /Type /StructElem /S /TH /P 36 0 R /Pg 3 0 R /K 5 >>",
    41: b"<< /Type /StructElem /S /TD /P 37 0 R /Pg 3 0 R /K 6 >>",
    42: b"<< /Type /StructElem /S /TD /P 37 0 R /Pg 3 0 R /K 7 >>",
    40: b"<< /Type /StructElem /S /L /P 31 0 R /K 43 0 R >>",
    43: b"<< /Type /StructElem /S /LI /P 40 0 R /K [48 0 R 49 0 R] >>",
    48: b"<< /Type /StructElem /S /Lbl /P 43 0 R /Pg 3 0 R /K 8 >>",
    49: b"<< /Type /StructElem /S /LBody /P 43 0 R /Pg 3 0 R /K << /Type /MCR /Pg 3 0 R /MCID 9 >> >>",
    44: b"<< /Type /StructElem /S /Link /P 31 0 R /Pg 3 0 R /K [10 << /Type /OBJR /Obj 20 0 R >>] >>",
    45: b"<< /Type /StructElem /S /Span /P 31 0 R /Pg 3 0 R /K 11 >>",
    46: b"<< /Type /StructElem /S /Span /P 31 0 R /Pg 3 0 R /K 12 "
        b"/E (Universal Accessibility) >>",
    47: b"<< /Type /StructElem /S /P /P 31 0 R /K << /Type /MCR /Pg 4 0 R /MCID 0 >> >>",
    50: b"<< /Nums [0 [32 0 R 33 0 R 33 0 R 34 0 R 38 0 R 39 0 R 41 0 R 42 0 R 48 0 R 49 0 R 44 0 R 45 0 R 46 0 R] "
        b"1 [47 0 R] 2 44 0 R] >>",
}
for number, content in ((5, page1), (6, page2)):
    data = content.encode()
    objects[number] = b"<< /Length %d >>\nstream\n" % len(data) + data + b"\nendstream"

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
(OUT / "tagged.pdf").write_bytes(out)
print(OUT / "tagged.pdf")
