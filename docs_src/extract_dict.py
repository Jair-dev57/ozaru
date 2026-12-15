import ozaru

page = ozaru.extract_dict("brochure.pdf", chars=True)[0]
print(f"{page['width']:.0f} x {page['height']:.0f} points, {len(page['blocks'])} block(s)")
block = page["blocks"][0]
line = block["lines"][0]
span = line["spans"][0]
print(f"first line: direction {line['dir']}, {len(line['spans'])} span(s)")
print(f"span: {span['text']!r} in {span['font']} {span['size']:g} pt, color {span['color']:06x}")
print(f"first character: {span['chars'][0]['c']!r} at {span['chars'][0]['origin']}")
