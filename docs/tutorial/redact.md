# Redact: remove text and images for good

## Locate candidates before editing

Use a named mask for a particular ID format. Here the literal prefix `CC-` is followed by ten digits.
This checks the format only. It cannot confirm an identity.

The `ip` rule selects the address in a URL and leaves the port and path outside the match.
Trailing periods are excluded from email and IP matches. Check the saved copy again if an
earlier scan missed addresses followed by a port or an ellipsis.

```python
;--8<-- "docs_src/find_sensitive.py"
```

```text
;--8<-- "docs_src/find_sensitive.out"
```

Inspect the boxes before removing anything. To list candidates without exposing values on the terminal:

```console
uvx ozaru sensitive sample.pdf --pattern email --pattern 'co_id=CC-##########' --pattern ip --json
```

See [find_sensitive](../reference/api.md#find_sensitive) for the defaults and limitations.

## Remove matches in one pass

Preview your rules with `find_sensitive` first. Supply the same rules and pages to remove the
matching page content. Hidden layers are always included. Keep the original in a separate location.

```python
;--8<-- "docs_src/redact_sensitive.py"
```

```text
;--8<-- "docs_src/redact_sensitive.out"
```

```console
uvx ozaru redact-sensitive input.pdf -o output.pdf --pattern email --pattern 'co_id=CC-##########' --pattern ip --json
```

Inspect the output before sharing. Counts describe what the engine processed. They cannot establish
that every occurrence was found. Review images and the other locations listed below separately.

## Look for possible cover-ups

Use `audit_redactions` when you have a PDF but do not know which words to look for.
It checks the order of painting. A background painted before the letters is different
from a solid box drawn over the letters later.

```python
;--8<-- "docs_src/audit_redactions.py"
```

```text
;--8<-- "docs_src/audit_redactions.out"
```

```console
uvx ozaru audit-redactions covered.pdf --pages 1,3 --json
```

Review the reported locations privately. A design element or a hidden layer can also
produce a hit. A scan with no hits cannot establish that information was erased.
Review `image_pages` and `incomplete_pages` even if other pages had findings.
Use [verification](#check-the-saved-result) separately for known patterns.

## Check the saved result

Run the same patterns on the saved file, even if another tool produced it. The check reads all pages
including hidden layers and the supported document properties. It does not use the editor's counts.

```python
;--8<-- "docs_src/verify_redaction.py"
```

```text
;--8<-- "docs_src/verify_redaction.out"
```

```console
uvx ozaru verify-redaction output.pdf --pattern email --json
```

- **failed** — a rule matched. Inspect `findings` for the source and, when available, page and boxes.
- **inconclusive** — no match was found but something needs separate inspection. Read `gaps`.
- **verified** — no match or known gap in the [supported scope](../reference/api.md#verify_redaction).

Review gaps even when a match was found. A negative scan shares the detector's blind spots.
It cannot certify that every sensitive value is gone or that an edit preserved other content.

## Save a review for another person

This example draws a cover over an email address. The text remains readable to software.
Run the same check on the saved copy after removal.

```python
;--8<-- "docs_src/redaction_report.py"
```

```text
;--8<-- "docs_src/redaction_report.out"
```

```console
uvx ozaru redaction-report covered.pdf --pattern email --pdf review.pdf --json review.json
```

Use the PDF to locate affected pages and the JSON for individual boxes. Compare their SHA-256
digests to confirm they refer to the same input. Check gaps even when a match takes priority.
Keep both reports private. See [redaction_report](../reference/api.md#redaction_report).

## Remove text and images

Drawing a black rectangle over a secret hides it, but the text is still in the file: anyone can select
it, search it or extract it. `ozaru.redact` **takes it out**.

```python
import ozaru

# every place a text is found
count = ozaru.redact_text("contract.pdf", "contract-redacted.pdf", "ID 1234567")

# or the areas you choose (points from the top left of the page, as the boxes of words are)
report = ozaru.redact("contract.pdf", "contract-redacted.pdf", [
    ozaru.Redaction(1, (72, 200, 300, 220)),
    ozaru.Redaction(2, (72, 100, 200, 130), fill="white"),
])
print(report)   # RedactionReport(glyphs=31, images_blanked=1, ...)
```

What happens under each area:

- **Text**: the letters are removed from the page's content, one by one. The rest of the line stays
  exactly where it was (the removed letters leave their space), so nothing around it moves. The
  letters aren't in the saved file: not in the page content, not in a hidden layer. A letter goes if
  the center of its box is in the area or a quarter of it is.
- **Images**: by default (`images="pixels"`) the pixels under the area are blanked and the rest of the
  picture stays (it is written again as gray or RGB, so spot and CMYK colors may shift a little). `images="remove"` takes out whole images that touch the area, and `"keep"` leaves
  them (only the box hides them, and the data is still in the file).
- **Lines and shapes**: those that are all inside the area are removed (`graphics="covered"`), or those
  that touch it (`"touched"`), or none (`"keep"`).
- **Annotations** under the area are removed (turn it off with `annotations=False`).
- A **box** of `fill` (black by default; `fill=None` draws nothing) covers the area.

It works inside the reusable drawings (form XObjects) a page uses, which are copied and rewritten
for that page only, so another page that shares them is left as it was.

`ozaru.redact_text` takes the same options and finds the text for you as `search` does (a match
over several lines is several boxes). Both `redact_text` and `replace_text` read a binary stream
once from its current position and reuse the bytes for the search and edit. The stream can be
non-seekable.

From the terminal:
`uvx ozaru redact contract.pdf "ID 1234567" -o redacted.pdf`.

## What it does not reach

A PDF holds text in other places, which redaction doesn't clean: **bookmarks**, **form fields** and
their values (a warning says how many are under an area), the structure of **tagged** files, the
**metadata** (title, author, XMP) and **attachments**. The glyphs of Type 3 fonts and what
tiling patterns paint aren't reached either. Check the result with `extract_text`, and clean those
places with [`sanitize(..., everything=True)`](sanitize.md) if they matter. If a page is so complex that its content can't be checked to the end,
`redact` raises an error and saves nothing, rather than saving a page that is only partly redacted.

The result is never saved incrementally, since that would keep the old content in the file.

Next: [sanitize a PDF](sanitize.md).
