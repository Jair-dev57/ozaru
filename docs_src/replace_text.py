import ozaru

# A page with a line of text, then the number in it replaced in place.
ozaru.draw(
    "brochure.pdf",
    "invoice.pdf",
    [ozaru.Text(1, 72, 100, "Invoice 12345 due in 30 days", font="Times-Bold", size=14, color="#a00000")],
)
with open("invoice.pdf", "rb") as source:
    print(ozaru.replace_text(source, "fixed.pdf", "12345", "98765"))
text = ozaru.open("fixed.pdf")[0].text
print("98765" in text, "12345" in text)
print(b"12345" in open("fixed.pdf", "rb").read())

new = ozaru.search("fixed.pdf", "98765")[0]
print(new.font.split("+")[-1], new.size, new.color, new.bold, new.serif)

# A redaction can write a label over the box once the content is gone.
box = ozaru.search("invoice.pdf", "12345")[0].bbox
ozaru.redact("invoice.pdf", "hidden.pdf", [ozaru.Redaction(1, box, "black", text="HIDDEN")])
text = ozaru.open("hidden.pdf")[0].text
print("HIDDEN" in text, "12345" in text)
