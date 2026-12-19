import ozaru

badge = ozaru.Shape(1, fill="orange", stroke="black", width=2)
badge.rounded_rect(72, 72, 272, 152, 16)  # a card with round corners
badge.circle(172, 112, 24)  # a hole in it, because of even_odd
badge.even_odd = True

arrow = ozaru.Shape(1, fill="blue", stroke=None)
arrow.polygon([(300, 100), (360, 100), (360, 80), (400, 120), (360, 160), (360, 140), (300, 140)])

wave = ozaru.Shape(1, stroke="green", width=3, cap="round")
wave.move_to(72, 220).quad_to(122, 170, 172, 220).quad_to(222, 270, 272, 220)

ozaru.draw("brochure.pdf", "shapes.pdf", [badge, arrow, wave])
for d in ozaru.extract_drawings("shapes.pdf")[-3:]:
    print(d.kind, [round(v, 1) for v in d.bbox], [item[0] for item in d.items])
