import ozaru

ozaru.draw("report.pdf", "sample.pdf", [
    ozaru.Text(1, 48, 670, "Contact: reviewer@example.org"),
    ozaru.Text(1, 48, 695, "CC-0123456789"),
])
for match in ozaru.find_sensitive("sample.pdf", patterns=["email", "co_id=CC-##########"]):
    print(match.kind, match.page, len(match.boxes))
