import ozaru

ozaru.draw("report.pdf", "revised.pdf", [ozaru.Text(1, 45, 650, "Budget 1500")])
with open("report.pdf", "rb") as original:
    changes = ozaru.compare(original, "revised.pdf", visual=True)
changes.report("review.pdf")
print(ozaru.page_count("review.pdf"))
