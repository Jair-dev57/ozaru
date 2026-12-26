import ozaru

# A synthetic example of covering text without removing it.
ozaru.draw("report.pdf", "covered.pdf", [
    ozaru.Text(1, 50, 660, "Example"),
    ozaru.Rect(1, 45, 635, 150, 675, fill="black", stroke=None),
])
audit = ozaru.audit_redactions("covered.pdf")
print(audit.status)
for item in audit.overlays:
    print(item.page, item.glyphs)
