import ozaru

text = "Ozaru breaks this text into lines so it fits the box, and every paragraph can be aligned."

measure = ozaru.measure_text(text, width=200, size=11)
print(len(measure.lines), "lines,", round(measure.width, 1), "wide,", round(measure.height, 1), "high")

# The box is 200 by 40 points: at size 14 the text needs too many lines.
box = (72, 72, 272, 112)
try:
    ozaru.draw("brochure.pdf", "boxed.pdf", [ozaru.TextArea(1, *box, text, size=14)])
except ValueError as error:
    print(str(error).split(" (")[0])

# With fit=True the size shrinks until it fits.
ozaru.draw("brochure.pdf", "boxed.pdf", [ozaru.TextArea(1, *box, text, size=14, fit=True)])
page = ozaru.open("boxed.pdf")[0]
words = [w for w in page.words if 70 < w.bbox[1] < 115 and w.bbox[0] < 275 and w.text in text.split()]
print(len(words), "words, the lowest ends at", round(max(w.bbox[3] for w in words), 1))
