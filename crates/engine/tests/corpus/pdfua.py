"""Makes tests/files/pdfua/: a PDF/UA-1 file written by hand, and copies of it
that each break one rule of PDF/UA, named after the rule.

    python3 pdfua.py ../files/pdfua

The base file is tagged: a heading, a paragraph, a figure with its
description, a table with its headers, a list and a link, the page number
marked as an artifact. It embeds the engine's OzaruStdSans font, as the files
of pdfa.py do. veraPDF (PDF/UA-1 profile) finds no fault in it.
"""

import sys
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from pdfa import FONT, truetype_widths  # noqa: E402


def metadata(title=True, identify=True):
    title_ = ('<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/">'
              '<dc:title><rdf:Alt><rdf:li xml:lang="x-default">PDF/UA sample</rdf:li></rdf:Alt></dc:title>'
              '</rdf:Description>') if title else ""
    pdfuaid = ('<rdf:Description rdf:about="" xmlns:pdfuaid="http://www.aiim.org/pdfua/ns/id/" '
               'pdfuaid:part="1"/>') if identify else ""
    return f"""<?xpacket begin="﻿" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
{title_}
<rdf:Description rdf:about="" xmlns:pdf="http://ns.adobe.com/pdf/1.3/" pdf:Producer="ozaru tests"/>
{pdfuaid}
</rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>""".encode("utf-8")


def make(name, *, language=True, display_title=True, title=True, identify=True, marked=True,
         suspects=False, untagged=False, figure_alt=True, table_cell_in_table=False,
         item_outside_list=False, first_heading="H1", link_contents=True, tabs=True,
         remap_standard=False, unknown_type=False, artifact_in_tags=False, scope=True,
         note=None):
    font = FONT.read_bytes()
    codes = list(range(32, 127))
    objects = {}

    def stream(number, entries, data, compress=True):
        if compress:
            data = zlib.compress(data)
            entries = entries + " /Filter /FlateDecode"
        objects[number] = f"<<{entries} /Length {len(data)}>>\nstream\n".encode() + data + b"\nendstream"

    def text(mcid, tag, x, y, words, size=12):
        return f"/{tag} <</MCID {mcid}>> BDC BT /F1 {size} Tf {x} {y} Td ({words}) Tj ET EMC\n"

    heading = first_heading
    content = "/Artifact BMC BT /F1 9 Tf 300 30 Td (1) Tj ET EMC\n"
    content += text(0, heading, 72, 720, "Accessible PDF", 20)
    content += text(1, "P", 72, 690, "A paragraph a screen reader can read.")
    content += "/Figure <</MCID 2>> BDC 0.2 0.4 0.8 rg 72 600 120 60 re f EMC\n"
    content += text(3, "TH", 72, 560, "Name")
    content += text(4, "TH", 200, 560, "Value")
    content += text(5, "TD", 72, 540, "Width")
    content += text(6, "TD", 200, 540, "120")
    content += text(7, "Lbl", 72, 500, "1.")
    content += text(8, "LBody", 90, 500, "An item of a list.")
    content += text(9, "Link", 72, 460, "example.org")
    if untagged:
        content += "BT /F1 12 Tf 72 420 Td (Text in no tag.) Tj ET\n"
    if artifact_in_tags:
        content += "/P <</MCID 10>> BDC /Artifact BMC BT /F1 12 Tf 72 400 Td (Inside.) Tj ET EMC EMC\n"
    if note:
        content += text(10, "Note", 72, 380, "A note.")

    catalog = "/Type /Catalog /Pages 2 0 R /Metadata 7 0 R /StructTreeRoot 20 0 R"
    catalog += " /MarkInfo <</Marked true>>" if marked and not suspects else ""
    catalog += " /MarkInfo <</Marked true /Suspects true>>" if suspects else ""
    catalog += " /Lang (en-US)" if language else ""
    catalog += " /ViewerPreferences <</DisplayDocTitle true>>" if display_title else ""
    objects[1] = f"<<{catalog}>>".encode()
    objects[2] = b"<</Type /Pages /Kids [3 0 R] /Count 1>>"
    tab = " /Tabs /S" if tabs else ""
    objects[3] = (f"<</Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R "
                  f"/Resources <</Font <</F1 5 0 R>>>> /StructParents 0{tab} /Annots [40 0 R]>>").encode()
    stream(4, "", content.encode())
    widths = " ".join(str(w) for w in truetype_widths(font, codes))
    objects[5] = (f"<</Type /Font /Subtype /TrueType /BaseFont /OzaruStdSans /FirstChar 32 /LastChar 126 "
                  f"/Widths [{widths}] /Encoding /WinAnsiEncoding /FontDescriptor 6 0 R>>").encode()
    objects[6] = (b"<</Type /FontDescriptor /FontName /OzaruStdSans /Flags 32 /FontBBox [-200 -220 1100 920] "
                  b"/ItalicAngle 0 /Ascent 905 /Descent -212 /CapHeight 716 /StemV 80 /FontFile2 9 0 R>>")
    stream(9, f" /Length1 {len(font)}", font)
    stream(7, " /Type /Metadata /Subtype /XML", metadata(title, identify), compress=False)

    # The tags.
    roles = ""
    if remap_standard:
        roles = " /RoleMap <</P /Span>>"
    if unknown_type:
        roles = " /RoleMap <</Aside2 /Aside3>>"
    objects[20] = f"<</Type /StructTreeRoot /K 21 0 R /ParentTree 37 0 R /ParentTreeNextKey 2{roles}>>".encode()
    kids = "22 0 R 23 0 R 24 0 R 25 0 R 32 0 R 36 0 R"
    extra = []
    if unknown_type:
        extra.append(38)
    if artifact_in_tags or note:
        extra.append(39)
    kids += "".join(f" {n} 0 R" for n in extra)
    objects[21] = f"<</Type /StructElem /S /Document /P 20 0 R /K [{kids}]>>".encode()

    def element(number, tag, parent, kids, more=""):
        objects[number] = f"<</Type /StructElem /S /{tag} /P {parent} 0 R /Pg 3 0 R /K {kids}{more}>>".encode()

    element(22, heading, 21, "0")
    element(23, "P", 21, "1")
    element(24, "Figure", 21, "2", " /Alt (A blue box)" if figure_alt else "")
    th = " /A <</O /Table /Scope /Column>>" if scope else ""
    if table_cell_in_table:
        element(25, "Table", 21, "[26 0 R 29 0 R 30 0 R]")
    else:
        element(25, "Table", 21, "[26 0 R 29 0 R]")
    element(26, "TR", 25, "[27 0 R 28 0 R]")
    element(27, "TH", 26, "3", th)
    element(28, "TH", 26, "4", th)
    if table_cell_in_table:
        element(29, "TR", 25, "[31 0 R]")
        element(30, "TD", 25, "5")
        element(31, "TD", 29, "6")
    else:
        element(29, "TR", 25, "[30 0 R 31 0 R]")
        element(30, "TD", 29, "5")
        element(31, "TD", 29, "6")
    if item_outside_list:
        element(32, "Div", 21, "33 0 R")
    else:
        element(32, "L", 21, "33 0 R")
    element(33, "LI", 32, "[34 0 R 35 0 R]")
    element(34, "Lbl", 33, "7")
    element(35, "LBody", 33, "8")
    objects[36] = b"<</Type /StructElem /S /Link /P 21 0 R /Pg 3 0 R /K [9 <</Type /OBJR /Obj 40 0 R>>]>>"
    if unknown_type:
        element(38, "Aside2", 21, "[]")
    if artifact_in_tags:
        element(39, "P", 21, "10")
    if note:
        element(39, "Note", 21, "10", f" /ID ({note})" if note != "none" else "")
    numbers = "22 0 R 23 0 R 24 0 R 27 0 R 28 0 R 30 0 R 31 0 R 34 0 R 35 0 R 36 0 R"
    if artifact_in_tags or note:
        numbers += " 39 0 R"
    objects[37] = f"<</Nums [0 [{numbers}] 1 36 0 R]>>".encode()
    contents = " /Contents (A link to example.org)" if link_contents else ""
    objects[40] = (f"<</Type /Annot /Subtype /Link /Rect [72 455 160 475] /F 4 /Border [0 0 0] "
                   f"/StructParent 1{contents} /A <</S /URI /URI (https://example.org)>>>>").encode()
    objects[11] = b"<</Title (PDF/UA sample) /Producer (ozaru tests)>>"

    out = bytearray("%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".encode("latin-1"))
    offsets = {}
    for number in sorted(objects):
        offsets[number] = len(out)
        out += f"{number} 0 obj\n".encode() + objects[number] + b"\nendobj\n"
    size = max(objects) + 1
    xref = len(out)
    out += f"xref\n0 {size}\n0000000000 65535 f \n".encode()
    for number in range(1, size):
        if number in offsets:
            out += f"{offsets[number]:010d} 00000 n \n".encode()
        else:
            out += b"0000000000 65535 f \n"
    out += (f"trailer\n<</Size {size} /Root 1 0 R /Info 11 0 R "
            f"/ID [<0123456789abcdef0123456789abcdef> <0123456789abcdef0123456789abcdef>]>>\n"
            f"startxref\n{xref}\n%%EOF\n").encode()
    (OUT / f"{name}.pdf").write_bytes(bytes(out))


if __name__ == "__main__":
    OUT = Path(sys.argv[1])
    OUT.mkdir(parents=True, exist_ok=True)
    make("pdfua")
    make("language", language=False)
    make("display-title", display_title=False)
    make("title", title=False)
    make("pdfua-identification", identify=False)
    make("not-tagged", marked=False)
    make("suspects", suspects=True)
    make("untagged-content", untagged=True)
    make("figure-alt", figure_alt=False)
    make("table-structure", table_cell_in_table=True)
    make("list-structure", item_outside_list=True)
    make("headings", first_heading="H2")
    make("annotation-alt", link_contents=False)
    make("tab-order", tabs=False)
    make("role-map", remap_standard=True)
    make("structure-type", unknown_type=True)
    make("artifact-in-tags", artifact_in_tags=True)
    make("table-headers", scope=False)
    make("note-id", note="none")
