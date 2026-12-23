import ozaru

ozaru.draw("report.pdf", "input.pdf", [
    ozaru.Text(1, 48, 670, "Contact: reviewer@example.org"),
])
patterns = ["email"]
print(ozaru.verify_redaction("input.pdf", patterns=patterns).status)
ozaru.redact_sensitive("input.pdf", "output.pdf", patterns=patterns)
result = ozaru.verify_redaction("output.pdf", patterns=patterns)
print(result.status)
