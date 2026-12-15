import ozaru

ozaru.draw(
    "brochure.pdf",
    "marked.pdf",
    [
        ozaru.Rect(1, 72, 72, 172, 122, fill="red", stroke=None),
        ozaru.Line(1, 72, 150, 300, 150, color="blue", width=2, dash=(4, 2)),
    ],
)
for d in ozaru.extract_drawings("marked.pdf"):
    print(d.kind, d.bbox, d.fill, d.stroke, d.width, d.dashes)
    print(" ", d.items)
