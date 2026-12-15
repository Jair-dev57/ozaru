import ozaru

ozaru.draw("brochure.pdf", "with-font.pdf", [
    ozaru.Text(1, 72, 200, "Embedded", font="OzaruStdSans-Regular.ttf"),
])
for font in ozaru.extract_fonts("with-font.pdf"):
    kind = f"{font.extension} file, {len(font.data)} bytes" if font.embedded else "not embedded"
    print(f"{font.name}: {font.subtype}, pages {font.pages}, {kind}")
