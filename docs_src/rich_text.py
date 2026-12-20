import ozaru

runs = [
    "Plain, ",
    ozaru.Run("bold", bold=True),
    ", ",
    ozaru.Run("italic red", italic=True, color="red"),
    " and a ",
    ozaru.Run("BIG", size=24),
    " word, all in one box.",
]
ozaru.draw("brochure.pdf", "rich.pdf", [ozaru.RichText(1, 72, 200, 300, 400, runs, align="justify")])
for span in ozaru.open("rich.pdf")[0].spans:
    if span.y0 > 190 and span.text.strip():
        print(f"{span.text.strip()!r} {span.font} {span.size:g} {span.color}")

# The same with marks in one string.
ozaru.draw("brochure.pdf", "marks.pdf", [ozaru.RichText(1, 72, 200, 300, 400, "Some **strong** and *slanted* text")])
print([(run.text, run.bold, run.italic) for run in ozaru.markup("Some **strong** and *slanted* text")])
