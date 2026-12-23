import ozaru

ozaru.draw("report.pdf", "covered.pdf", [
    ozaru.Text(1, 50, 660, "reviewer@example.org"),
    ozaru.Rect(1, 45, 635, 240, 675, fill="black", stroke=None),
])
report = ozaru.redaction_report(
    "covered.pdf", patterns=["email"], pdf="review.pdf", json_output="review.json"
)
print(report["status"])
print(report["audit"]["status"])
