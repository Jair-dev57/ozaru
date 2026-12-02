"""Makes `files/meshes/shadings-mesh.pdf`: one page with a shading of each mesh type (4 to
7), packed with sizes of bits that fill bytes and that don't, with colors
given and through a function, and patches that share their edges (flags 1 to
3). Every vertex and every patch starts on a byte, as Poppler and Ghostscript
read them, and the engine is compared with Poppler's drawing (MuPDF reads
vertices that don't fill bytes otherwise)."""

import zlib
from pathlib import Path

OUT = Path(__file__).parent.parent / "files" / "meshes" / "shadings-mesh.pdf"


class Bits:
    def __init__(self):
        self.bits = []

    def put(self, value, count):
        for i in range(count - 1, -1, -1):
            self.bits.append((value >> i) & 1)

    def align(self):
        while len(self.bits) % 8:
            self.bits.append(0)

    def data(self):
        self.align()
        return bytes(int("".join(map(str, self.bits[i : i + 8])), 2) for i in range(0, len(self.bits), 8))


def scaled(value, low, high, bits):
    return round((value - low) / (high - low) * ((1 << bits) - 1))


def type4(vertices, flag_bits, coord_bits, comp_bits, components, decode):
    b = Bits()
    for flag, x, y, color in vertices:
        b.put(flag, flag_bits)
        b.put(scaled(x, decode[0], decode[1], coord_bits), coord_bits)
        b.put(scaled(y, decode[2], decode[3], coord_bits), coord_bits)
        for i, c in enumerate(color[:components]):
            b.put(scaled(c, decode[4 + 2 * i], decode[5 + 2 * i], comp_bits), comp_bits)
        b.align()
    return b.data()


def type5(rows, coord_bits, comp_bits, decode):
    b = Bits()
    for row in rows:
        for x, y, color in row:
            b.put(scaled(x, decode[0], decode[1], coord_bits), coord_bits)
            b.put(scaled(y, decode[2], decode[3], coord_bits), coord_bits)
            for i, c in enumerate(color):
                b.put(scaled(c, decode[4 + 2 * i], decode[5 + 2 * i], comp_bits), comp_bits)
            b.align()
    return b.data()


def patches(items, flag_bits, coord_bits, comp_bits, decode):
    b = Bits()
    for flag, points, colors in items:
        b.put(flag, flag_bits)
        for x, y in points:
            b.put(scaled(x, decode[0], decode[1], coord_bits), coord_bits)
            b.put(scaled(y, decode[2], decode[3], coord_bits), coord_bits)
        for color in colors:
            for i, c in enumerate(color):
                b.put(scaled(c, decode[4 + 2 * i], decode[5 + 2 * i], comp_bits), comp_bits)
        b.align()
    return b.data()


R, G, B, Y, W, K = (1, 0, 0), (0, 1, 0), (0, 0, 1), (1, 1, 0), (1, 1, 1), (0, 0, 0)
shadings = []
# Type 4, RGB, 8-bit flags, 16-bit coordinates: two triangles, then flags 1 and 2.
dec = [0, 300, 0, 300, 0, 1, 0, 1, 0, 1]
data = type4(
    [(0, 20, 220, R), (0, 120, 220, G), (0, 70, 290, B), (1, 0, 170, 290, Y), (2, 0, 20, 160, W)],
    8, 16, 8, 3, dec,
) if False else type4(
    [(0, 20, 220, R), (0, 120, 220, G), (0, 70, 290, B), (1, 170, 290, Y), (2, 20, 160, W)],
    8, 16, 8, 3, dec,
)
shadings.append((4, "/ColorSpace /DeviceRGB /BitsPerFlag 8 /BitsPerCoordinate 16 /BitsPerComponent 8", dec, data))
# Type 4 through a function, 2-bit flags, 12-bit coordinates: vertices that
# don't fill bytes.
dec = [0, 300, 0, 300, 0, 1]
data = type4([(0, 180, 200, (0,)), (0, 290, 200, (1,)), (0, 235, 290, (0.5,))], 2, 12, 4, 1, dec)
shadings.append((4, "/ColorSpace /DeviceRGB /BitsPerFlag 2 /BitsPerCoordinate 12 /BitsPerComponent 4 "
                 "/Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >>", dec, data))
# Type 5, a lattice of 4 by 3 in gray.
dec = [0, 300, 0, 300, 0, 1]
rows = [[(20 + 30 * i, 20 + 35 * j, ((i + j) % 2,)) for i in range(4)] for j in range(3)]
data = type5(rows, 12, 4, dec)
shadings.append((5, "/ColorSpace /DeviceGray /BitsPerCoordinate 12 /BitsPerComponent 4 /VerticesPerRow 4", dec, data))
# Type 6, Coons patches sharing their edges with flags 1, 2 and 3.
dec = [0, 300, 0, 300, 0, 1, 0, 1, 0, 1]
p0 = [(150, 20), (150, 40), (150, 60), (150, 80), (170, 85), (190, 75), (210, 80), (210, 60), (205, 40), (210, 20), (190, 25), (170, 15)]
items = [(0, p0, [R, G, B, Y])]
# Flag 1 reuses the edge u = 0 .. v = 1: 8 new points and 2 colors.
items.append((1, [(170, 110), (190, 100), (210, 110), (210, 95), (210, 90), (210, 85), (190, 88), (170, 90)][:8], [W, K]))
items.append((2, [(230, 95), (250, 100), (270, 95), (270, 85), (270, 75), (250, 70), (240, 72), (230, 78)], [G, R]))
items.append((3, [(230, 40), (250, 30), (270, 40), (270, 30), (265, 20), (250, 15), (240, 17), (230, 20)], [B, Y]))
data = patches(items, 2, 12, 4, dec)
shadings.append((6, "/ColorSpace /DeviceRGB /BitsPerFlag 2 /BitsPerCoordinate 12 /BitsPerComponent 4", dec, data))
# Type 7, a tensor patch with bent insides, 4-bit flag, 24-bit coordinates.
dec = [0, 300, 0, 300, 0, 1, 0, 1, 0, 1]
p7 = [(20, 120), (25, 150), (15, 170), (20, 190), (50, 195), (80, 185), (110, 190), (115, 160), (105, 140), (110, 120), (80, 115), (50, 125),
      (40, 140), (45, 175), (90, 170), (85, 135)]
p7b = [(x + 150, y - 100) for x, y in p7]
data = patches([(0, p7, [R, Y, B, G]), (0, p7b, [G, B, Y, R])], 4, 24, 16, dec)
shadings.append((7, "/ColorSpace /DeviceRGB /BitsPerFlag 4 /BitsPerCoordinate 24 /BitsPerComponent 16", dec, data))

objects = [b"<< /Type /Catalog /Pages 2 0 R >>", b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"]
names = " ".join(f"/Sh{i} {6 + i} 0 R" for i in range(len(shadings)))
objects.append(f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Shading << {names} >> >> >>".encode())
content = " ".join(f"/Sh{i} sh" for i in range(len(shadings))).encode()
objects.append(b"<< /Length %d >>\nstream\n" % len(content) + content + b"\nendstream")
objects.append(b"<< >>")
for kind, entries, decode, data in shadings:
    packed = zlib.compress(data)
    header = f"<< /ShadingType {kind} {entries} /Decode [{' '.join(map(str, decode))}] /Filter /FlateDecode /Length {len(packed)} >>"
    objects.append(header.encode() + b"\nstream\n" + packed + b"\nendstream")
out, offsets = b"%PDF-1.7\n", []
for i, body in enumerate(objects, 1):
    offsets.append(len(out))
    out += f"{i} 0 obj\n".encode() + body + b"\nendobj\n"
start = len(out)
out += f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode()
out += b"".join(f"{o:010} 00000 n \n".encode() for o in offsets)
out += f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n".encode()
OUT.write_bytes(out)
print(OUT.name, len(out))
