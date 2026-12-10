"""Makes tests/files/pdfa/: a PDF/A-2b file written by hand, and copies of it
that each break one rule of PDF/A, named after the rule.

    python3 pdfa.py ../files/pdfa

The base file embeds the Liberation-based OzaruStdSans font of the engine and
a small sRGB display profile made here (ICC version 2), so nothing in it comes
from another program. Ghostscript's PDF/A files (`gs -dPDFA=2`) pass the same
checks.
"""

import struct
import sys
import zlib
from pathlib import Path

FONT = Path(__file__).parent.parent.parent / "src" / "fonts" / "data" / "standard" / "OzaruStdSans-Regular.ttf"
TEXT = "PDF/A sample: kept for the long term."


def s15(value):
    return struct.pack(">i", round(value * 65536))


def icc_profile():
    """A display profile in RGB, version 2.1: D50 white, sRGB primaries
    adapted to D50, and a gamma of 2.2."""
    def xyz(x, y, z):
        return b"XYZ \0\0\0\0" + s15(x) + s15(y) + s15(z)

    def curve(gamma):
        return b"curv\0\0\0\0" + struct.pack(">IH", 1, round(gamma * 256)) + b"\0\0"

    name = b"ozaru sRGB\0"
    desc = b"desc\0\0\0\0" + struct.pack(">I", len(name)) + name + struct.pack(">II", 0, 0)
    desc += struct.pack(">HB", 0, 0) + bytes(67)
    desc += bytes(-len(desc) % 4)
    copyright_ = b"text\0\0\0\0" + b"No copyright, use freely\0"
    copyright_ += bytes(-len(copyright_) % 4)
    tags = [
        (b"desc", desc),
        (b"cprt", copyright_),
        (b"wtpt", xyz(0.9642, 1.0, 0.8249)),
        (b"rXYZ", xyz(0.4361, 0.2225, 0.0139)),
        (b"gXYZ", xyz(0.3851, 0.7169, 0.0971)),
        (b"bXYZ", xyz(0.1431, 0.0606, 0.7141)),
        (b"rTRC", curve(2.2)),
        (b"gTRC", curve(2.2)),
        (b"bTRC", curve(2.2)),
    ]
    offset = 128 + 4 + 12 * len(tags)
    table = struct.pack(">I", len(tags))
    data = b""
    for signature, body in tags:
        table += signature + struct.pack(">II", offset + len(data), len(body))
        data += body
    size = offset + len(data)
    header = struct.pack(">I", size) + b"\0\0\0\0" + bytes([2, 0x10, 0, 0])
    header += b"mntrRGB XYZ " + struct.pack(">6H", 2026, 12, 10, 0, 0, 0)
    header += b"acsp" + bytes(4) + bytes(4) + bytes(8) + bytes(8) + struct.pack(">I", 0)
    header += s15(0.9642) + s15(1.0) + s15(0.8249) + bytes(4) + bytes(16) + bytes(28)
    assert len(header) == 128
    return header + table + data


def truetype_widths(font, codes):
    """The advance widths of `codes`, in thousandths of an em, from the
    font's cmap (format 4) and hmtx."""
    count = struct.unpack(">H", font[4:6])[0]
    tables = {}
    for i in range(count):
        tag, _, offset, length = struct.unpack(">4sIII", font[12 + 16 * i: 28 + 16 * i])
        tables[tag] = (offset, length)
    head = tables[b"head"][0]
    units = struct.unpack(">H", font[head + 18: head + 20])[0]
    hhea = tables[b"hhea"][0]
    metrics = struct.unpack(">H", font[hhea + 34: hhea + 36])[0]
    hmtx = tables[b"hmtx"][0]
    cmap = tables[b"cmap"][0]
    subtables = struct.unpack(">H", font[cmap + 2: cmap + 4])[0]
    glyphs = {}
    for i in range(subtables):
        platform, encoding, offset = struct.unpack(">HHI", font[cmap + 4 + 8 * i: cmap + 12 + 8 * i])
        at = cmap + offset
        if (platform, encoding) != (3, 1) or struct.unpack(">H", font[at: at + 2])[0] != 4:
            continue
        segments = struct.unpack(">H", font[at + 6: at + 8])[0] // 2
        ends = struct.unpack(f">{segments}H", font[at + 14: at + 14 + 2 * segments])
        starts_at = at + 16 + 2 * segments
        starts = struct.unpack(f">{segments}H", font[starts_at: starts_at + 2 * segments])
        deltas = struct.unpack(f">{segments}h", font[starts_at + 2 * segments: starts_at + 4 * segments])
        ranges_at = starts_at + 4 * segments
        ranges = struct.unpack(f">{segments}H", font[ranges_at: ranges_at + 2 * segments])
        for code in codes:
            for k in range(segments):
                if starts[k] <= code <= ends[k]:
                    if ranges[k] == 0:
                        glyph = (code + deltas[k]) & 0xFFFF
                    else:
                        where = ranges_at + 2 * k + ranges[k] + 2 * (code - starts[k])
                        glyph = struct.unpack(">H", font[where: where + 2])[0]
                        glyph = (glyph + deltas[k]) & 0xFFFF if glyph else 0
                    glyphs[code] = glyph
                    break
    widths = []
    for code in codes:
        glyph = min(glyphs.get(code, 0), metrics - 1)
        advance = struct.unpack(">H", font[hmtx + 4 * glyph: hmtx + 4 * glyph + 2])[0]
        widths.append(round(advance * 1000 / units))
    return widths


def xmp(part=2, conformance="B", title="PDF/A sample", identify=True):
    pdfaid = (f'<rdf:Description rdf:about="" xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/" '
              f'pdfaid:part="{part}" pdfaid:conformance="{conformance}"/>') if identify else ""
    return f"""<?xpacket begin="﻿" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/">
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:dc="http://purl.org/dc/elements/1.1/">
<dc:title><rdf:Alt><rdf:li xml:lang="x-default">{title}</rdf:li></rdf:Alt></dc:title>
</rdf:Description>
<rdf:Description rdf:about="" xmlns:pdf="http://ns.adobe.com/pdf/1.3/" pdf:Producer="ozaru tests"/>
<rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:CreateDate="2026-12-10T12:00:00Z"/>
{pdfaid}
</rdf:RDF>
</x:xmpmeta>
<?xpacket end="w"?>""".encode("utf-8")


def lzw_encode(data):
    """LZW as PDF decodes it (early change 1): codes of 9 to 12 bits, a clear
    code first and an end-of-data code last."""
    table = {bytes([i]): i for i in range(256)}
    width, next_code = 9, 258
    codes = [(256, 9)]
    current = b""
    for byte in data:
        candidate = current + bytes([byte])
        if candidate in table:
            current = candidate
            continue
        codes.append((table[current], width))
        table[candidate] = next_code
        next_code += 1
        if next_code + 1 >= (1 << width) and width < 12:
            width += 1
        current = bytes([byte])
    if current:
        codes.append((table[current], width))
    codes.append((257, width))
    bits = "".join(format(code, f"0{size}b") for code, size in codes)
    bits += "0" * (-len(bits) % 8)
    return bytes(int(bits[i:i + 8], 2) for i in range(0, len(bits), 8))


def make(name, *, part=2, conformance="B", font_embedded=True, intent=True, javascript=False,
         hidden_annotation=False, info_title="PDF/A sample", lzw=False, transparency=False,
         after_eof=b"", interpolate=False, operator=False, transfer=False, identify=True,
         attachment=False, need_appearances=False, no_id=False, spaced_header=False,
         glued_endstream=False, inherited_resources=False, colour=True, compatibility=False,
         unnamed_file=False, composite=False, symbolic=False, lzw_data=False, widget_action=False,
         small_page=False, signed=False):
    font = FONT.read_bytes()
    codes = list(range(32, 127))
    objects = {}

    def stream(number, entries, data, compress=True):
        if compress:
            data = zlib.compress(data)
            entries = entries + " /Filter /FlateDecode"
        objects[number] = (f"<<{entries} /Length {len(data)}>>\nstream\n".encode() + data
                           + (b"endstream" if glued_endstream and number == 4 else b"\nendstream"))

    content = "/GS1 gs " if transparency else ""
    content += f"q {'0.1 0.2 0.6 rg ' if colour else ''}BT /F1 18 Tf 72 720 Td ({TEXT}) Tj ET Q"
    content += " q 100 0 0 50 72 600 cm /Im1 Do Q"
    if transfer:
        content += " /GS2 gs"
    if operator:
        content += " 1 2 3 zz"
    if compatibility:
        content += " BX 1 2 3 zz EX"
    catalog = "/Type /Catalog /Pages 2 0 R /Metadata 7 0 R"
    if intent:
        catalog += " /OutputIntents [<</Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /DestOutputProfile 8 0 R>>]"
    if javascript:
        catalog += " /OpenAction <</S /JavaScript /JS (app.alert\\(1\\))>>"
    if attachment:
        catalog += " /Names <</EmbeddedFiles <</Names [(notes.txt) 12 0 R]>>>>"
    if need_appearances:
        catalog += " /AcroForm <</Fields [] /NeedAppearances true>>"
    objects[1] = f"<<{catalog}>>".encode()
    objects[2] = b"<</Type /Pages /Kids [3 0 R] /Count 1>>"
    states = ""
    if transparency or transfer:
        states = " /ExtGState <<" + (" /GS1 <</ca 0.5>>" if transparency else "") + (" /GS2 <</TR /Identity>>" if transfer else "") + ">>"
    flags = 0 if hidden_annotation else 4
    resources = f"/Resources <</Font <</F1 5 0 R>> /XObject <</Im1 10 0 R>>{states}>>"
    if inherited_resources:
        objects[2] = f"<</Type /Pages /Kids [3 0 R] /Count 1 {resources}>>".encode()
        resources = ""
    media = "[0 0 2 792]" if small_page else "[0 0 612 792]"
    widget = " 20 0 R" if widget_action or signed else ""
    objects[3] = (f"<</Type /Page /Parent 2 0 R /MediaBox {media} /Contents 4 0 R "
                  f"{resources} "
                  f"/Annots [<</Type /Annot /Subtype /Link /Rect [72 715 400 740] /F {flags} /Border [0 0 0] "
                  f"/A <</S /URI /URI (https://example.org)>>>>{widget}]>>").encode()
    if widget_action or signed:
        # A field whose widget opens an address, or a signature field signed
        # with a /ByteRange that isn't the file.
        kind = "/FT /Sig /V 22 0 R" if signed else "/FT /Tx /A <</S /URI /URI (https://example.org)>>"
        objects[20] = (f"<</Type /Annot /Subtype /Widget {kind} /T (field) /Rect [72 500 200 520] /F 4 "
                       f"/P 3 0 R /AP <</N 21 0 R>>>>").encode()
        stream(21, " /Type /XObject /Subtype /Form /BBox [0 0 128 20] /Resources <<>>", b"")
        if signed:
            objects[22] = (b"<</Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached "
                           b"/ByteRange [0 10 20 30] /Contents <00>>>")
        objects[1] = objects[1][:-2] + b" /AcroForm <</Fields [20 0 R]>>>>"
    if lzw_data:
        # The content compressed with LZW for real, so it can be decoded.
        data = lzw_encode(content.encode())
        objects[4] = f"<</Filter /LZWDecode /Length {len(data)}>>\nstream\n".encode() + data + b"\nendstream"
    elif lzw:
        # The content left as it is, but said to be LZW: the rule is on the filter.
        objects[4] = f"<</Filter /LZWDecode /Length {len(content)}>>\nstream\n{content}\nendstream".encode()
    else:
        stream(4, "", content.encode())
    if composite:
        # A composite font whose CMap is named but neither predefined nor
        # embedded, and whose CIDFont has no /CIDToGIDMap.
        objects[5] = (b"<</Type /Font /Subtype /Type0 /BaseFont /OzaruStdSans /Encoding /OzaruCustom-H "
                      b"/DescendantFonts [14 0 R]>>")
        objects[14] = (b"<</Type /Font /Subtype /CIDFontType2 /BaseFont /OzaruStdSans "
                       b"/CIDSystemInfo <</Registry (Adobe) /Ordering (Identity) /Supplement 0>> "
                       b"/FontDescriptor 6 0 R /DW 600>>")
        objects[6] = (b"<</Type /FontDescriptor /FontName /OzaruStdSans /Flags 32 /FontBBox [-200 -220 1100 920] "
                      b"/ItalicAngle 0 /Ascent 905 /Descent -212 /CapHeight 716 /StemV 80 /FontFile2 9 0 R>>")
        stream(9, f" /Length1 {len(font)}", font)
    elif font_embedded:
        widths = " ".join(str(w) for w in truetype_widths(font, codes))
        objects[5] = (f"<</Type /Font /Subtype /TrueType /BaseFont /OzaruStdSans /FirstChar 32 /LastChar 126 "
                      f"/Widths [{widths}] /Encoding /WinAnsiEncoding /FontDescriptor 6 0 R>>").encode()
        flags = 4 if symbolic else 32
        objects[6] = (f"<</Type /FontDescriptor /FontName /OzaruStdSans /Flags {flags} /FontBBox [-200 -220 1100 920] "
                      f"/ItalicAngle 0 /Ascent 905 /Descent -212 /CapHeight 716 /StemV 80 /FontFile2 9 0 R>>").encode()
        stream(9, f" /Length1 {len(font)}", font)
    else:
        objects[5] = b"<</Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding>>"
    metadata = xmp(part, conformance, identify=identify)
    stream(7, " /Type /Metadata /Subtype /XML", metadata, compress=False)
    stream(8, " /N 3", icc_profile())
    image = bytes(range(0, 240, 16)) * 3 * 4
    interpolation = " /Interpolate true" if interpolate else ""
    stream(10, f" /Type /XObject /Subtype /Image /Width 4 /Height 4 /ColorSpace [/ICCBased 8 0 R] /BitsPerComponent 8{interpolation}",
           image[:48])
    objects[11] = (f"<</Title (PDF/A sample{'' if info_title == 'PDF/A sample' else ' changed'}) /Producer (ozaru tests) "
                   f"/CreationDate (D:20261210120000Z)>>").encode() if info_title else b"<<>>"
    if attachment:
        stream(13, " /Type /EmbeddedFile /Subtype /text#2Fplain", b"Some notes.\n")
        names = b"/F (notes.txt)" if unnamed_file else b"/F (notes.txt) /UF (notes.txt)"
        objects[12] = b"<</Type /Filespec " + names + b" /AFRelationship /Data /EF <</F 13 0 R>>>>"

    out = bytearray(f"%PDF-1.{7 if part >= 2 else 4}\n%\xe2\xe3\xcf\xd3\n".encode("latin-1"))
    offsets = {}
    for number in sorted(objects):
        offsets[number] = len(out)
        spacing = "  " if spaced_header and number == 3 else " "
        out += f"{number}{spacing}0 obj\n".encode() + objects[number] + b"\nendobj\n"
    size = max(objects) + 1
    xref = len(out)
    out += f"xref\n0 {size}\n0000000000 65535 f \n".encode()
    for number in range(1, size):
        if number in offsets:
            out += f"{offsets[number]:010d} 00000 n \n".encode()
        else:
            out += b"0000000000 65535 f \n"
    identifier = "" if no_id else " /ID [<0123456789abcdef0123456789abcdef> <0123456789abcdef0123456789abcdef>]"
    out += f"trailer\n<</Size {size} /Root 1 0 R /Info 11 0 R{identifier}>>\nstartxref\n{xref}\n%%EOF\n".encode()
    out += after_eof
    (OUT / f"{name}.pdf").write_bytes(bytes(out))



if __name__ == "__main__":
    OUT = Path(sys.argv[1])
    OUT.mkdir(parents=True, exist_ok=True)
    make("pdfa-2b")
    make("pdfa-1b", part=1)
    make("font-not-embedded", font_embedded=False)
    make("device-colour", intent=False)
    make("action", javascript=True)
    make("annotation-print", hidden_annotation=True)
    make("info-xmp", part=1, info_title="changed")
    make("lzw", lzw=True)
    make("transparency", part=1, transparency=True)
    make("after-end", after_eof=b"junk after the end\n")
    make("image", interpolate=True)
    make("undefined-operator", operator=True)
    make("transfer-function", transfer=True)
    make("pdfa-identification", identify=False)
    make("embedded-file", attachment=True)
    make("need-appearances", need_appearances=True)
    make("trailer-id", no_id=True)
    make("object-header", spaced_header=True)
    make("stream-length", glued_endstream=True)
    make("resources", inherited_resources=True)
    make("implicit-gray", intent=False, colour=False)
    make("compatibility", compatibility=True)
    make("blending-space", intent=False, transparency=True)
    make("unnamed-file", attachment=True, unnamed_file=True)
    make("composite-font", composite=True)
    make("symbolic-encoding", symbolic=True)
    make("lzw-data", lzw_data=True)
    make("form-action", widget_action=True)
    make("limits", small_page=True)
    make("signature", signed=True)
