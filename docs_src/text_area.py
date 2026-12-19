import ozaru

text = (
    "Ozaru breaks this text into lines so it fits the box, and every paragraph "
    "can be aligned.\n\nA new line starts a paragraph."
)
ozaru.draw(
    "brochure.pdf",
    "boxed.pdf",
    [
        ozaru.Rect(1, 72, 72, 272, 232, stroke="gray"),
        ozaru.TextArea(1, 72, 72, 272, 232, text, size=11, align="justify"),
    ],
)
page = ozaru.open("boxed.pdf")[0]
rows = {}
for word in page.words:
    rows.setdefault(round(word.bbox[1]), []).append(word)
for top, row in sorted(rows.items()):
    if row[0].bbox[0] < 275 and 70 < top < 240:
        print(f"{row[0].bbox[0]:6.1f} {row[-1].bbox[2]:6.1f}  {' '.join(w.text for w in row)}")
