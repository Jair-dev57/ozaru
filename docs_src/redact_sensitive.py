import ozaru

ozaru.draw("report.pdf", "input.pdf", [
    ozaru.Text(1, 48, 670, "Contact: reviewer@example.org"),
    ozaru.Text(1, 48, 695, "CC-0123456789"),
])
rules = ["email", "co_id=CC-##########"]
report = ozaru.redact_sensitive("input.pdf", "output.pdf", patterns=rules)
print(report.matches, report.areas)
print(report.removed.widgets_left)
