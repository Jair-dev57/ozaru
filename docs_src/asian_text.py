import ozaru

ozaru.draw(
    "brochure.pdf",
    "asian.pdf",
    [
        ozaru.Text(1, 72, 100, "你好，世界 Hello", font="china-s", size=20),
        ozaru.Text(1, 72, 140, "こんにちは", font="japan", size=20),
        ozaru.Text(1, 72, 180, "안녕하세요", font="korea", size=20),
    ],
)
for font in ozaru.extract_fonts("asian.pdf"):
    if font.subtype == "Type0":
        print(font.name, font.encoding, "embedded" if font.embedded else "not embedded")
print([line for line in ozaru.open("asian.pdf")[0].text.splitlines() if line][-3:])
print(ozaru.text_width("你好", font="china-s", size=10), round(ozaru.text_width("Hello", font="korea", size=10), 2))
