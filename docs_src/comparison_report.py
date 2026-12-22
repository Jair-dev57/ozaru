import ozaru

ozaru.draw("report.pdf", "revised.pdf", [ozaru.Text(1, 45, 650, "Budget 1500")])
changes = ozaru.compare("report.pdf", "revised.pdf", visual=True)
changes.report("review.pdf")
print(ozaru.page_count("review.pdf"))
