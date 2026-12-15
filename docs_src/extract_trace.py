import ozaru

for span in ozaru.extract_trace("brochure.pdf")[0]["spans"]:
    print(f"{span['seqno']:>2} {span['type']} {span['font']} {span['size']:g} pt {span['color']}: {len(span['chars'])} glyphs")

print(repr(ozaru.extract_text_in("brochure.pdf", 1, (60, 60, 400, 100))))
print(repr(ozaru.extract_text_between("brochure.pdf", 1, (72, 70), (150, 70))))
