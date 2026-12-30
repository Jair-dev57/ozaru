import ozaru

ozaru.draw("report.pdf", "sample.pdf", [
    ozaru.Text(1, 48, 670, "Contact: reviewer@example.org"),
    ozaru.Text(1, 48, 695, "CC-0123456789"),
    ozaru.Text(1, 48, 720, "https://192.0.2.1:443/demo"),
])
for match in ozaru.find_sensitive("sample.pdf", patterns=["email", "co_id=CC-##########", "ip"]):
    print(match.kind, match.page, len(match.boxes))
