import ozaru

ozaru.draw("report.pdf", "input.pdf", [
    ozaru.Text(1, 48, 670, "Contact: reviewer@example.org"),
    ozaru.Text(1, 48, 695, "CC-0123456789"),
    ozaru.Text(1, 48, 720, "https://192.0.2.1:443/demo"),
])
rules = ["email", "co_id=CC-##########", "ip"]
report = ozaru.redact_sensitive("input.pdf", "output.pdf", patterns=rules)
print(report.matches, report.areas)
print(report.removed.widgets_left)
text = ozaru.extract_text("output.pdf")
assert "192.0.2.1" not in text and ":443/demo" in text
