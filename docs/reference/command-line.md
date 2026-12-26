# Command line

ozaru has a command with the same functions, for the terminal and for scripts. With
[uv](https://docs.astral.sh/uv/) nothing has to be installed:

```bash
uvx ozaru text report.pdf
```

If ozaru is installed, `ozaru text report.pdf` and `python -m ozaru text report.pdf` do the same.

`FILE` is the path of a PDF, the `http://` or `https://` URL of one, or `-` to read it from
the standard input:

```bash
cat report.pdf | uvx ozaru count -
uvx ozaru info https://example.com/report.pdf
```

Every command takes `-p PASSWORD` for protected PDFs.

| Command | What it does |
|---|---|
| `text FILE [--pages 1,3-5]` | prints the text, with a form feed between pages |
| `count FILE` | prints the number of pages |
| `info FILE` | prints, as JSON, the metadata, the permissions and the size of each page |
| `words FILE [--json]` | every word with its page, block, line and box, separated by tabs |
| `blocks FILE [--json]` | every block of text with its box |
| `annotations FILE [--json]` | the annotations |
| `fields FILE [--json]` | the fields of the form with their values |
| `sensitive FILE [--pattern RULE] [--pages 1,3] [--visible-only] [--json]` | candidate types, pages and boxes without the matched values. Repeat `--pattern` to select rules. |
| `search FILE TEXT [--case-sensitive] [--pages 1,3] [--json]` | where the text is: page, box and text, separated by tabs; exit 1 if it isn't there |
| `spans FILE [--json]` | the pieces of text with one font, size and color |
| `lines FILE [--json]` | every line of text with its font and size |
| `headings FILE [--json]` | the headings with their level |
| `regions FILE [--json]` | the headings, paragraphs, lists, tables and images, from the top |
| `tables FILE [--strategy lines\|text\|both] [--json]` | the tables, as Markdown |
| `markdown FILE [--page-markers] [--strategy lines\|text\|both]` | the document as Markdown |
| `bookmarks FILE [--json]` | the bookmarks, indented by level, with their pages |
| `labels FILE` | the label of each page (`i`, `ii`, `1`, `A-1`...) |
| `layers FILE [--json]` | lists the layers and whether each is shown |
| `layers FILE --show NAME... --hide NAME... -o OUT` | saves the PDF with those layers shown and hidden |
| `tags FILE [--json]` | prints the tags (structure tree), indented, with each element's text; figures are numbered `#1`, `#2`... |
| `tags FILE --alt N=TEXT... --language LANG -o OUT` | saves the PDF with the description of figure N, and the document's language, changed |
| `signatures FILE [--json]` | lists the digital signatures: who, when, and whether the file changed afterwards; it doesn't verify them |
| `verify FILE [--trust CERT]... [--revocation] [--online] [--json]` | checks the signatures against the certificates you trust, and with `--revocation` that none was revoked (`--online` asks the servers); exit status 1 unless all are good |
| `sign FILE -o OUT --key KEY [--key-password P] [--certificate C] [--chain C]... [--field F] [--page N] [--rect X0 Y0 X1 Y1] [--reason R] [--location L] [--contact C] [--name N] [--certify LEVEL] [--pades] [--hash H] [--timestamp URL] [--ltv]` | signs with a `.p12`, `.pfx`, PEM or DER key; the password comes from `--key-password`, `OZARU_KEY_PASSWORD` or a prompt |
| `timestamp FILE URL -o OUT [--field F] [--hash H]` | adds a document time stamp from the authority at `URL` |
| `ltv FILE -o OUT [--certificate C]... [--ocsp F]... [--crl F]... [--offline]` | keeps certificates and revocation answers in the file, asking the servers unless `--offline` |
| `attachments FILE [-o FOLDER]` | lists the attached files, or saves them to a folder, without replacing the files there |
| `images FILE [-o FOLDER]` | saves the images to a folder (`images` by default) |
| `render FILE PAGE -o OUT.png [--format png\|jpeg\|bmp\|pnm\|tiff] [--scale 2 \| --dpi 300] [--quality 85] [--gray] [--alpha] [--clip X0 Y0 X1 Y1] [--no-annotations]` | draws a page as a picture, in the format of the extension of OUT unless `--format`; `-o -` writes to the standard output |
| `render-pages FILE -o FOLDER [--pages 1,3-5] [--prefix page] [--format ...] [--dpi ...] [--gray] [--alpha]` | draws pages as files `page-1.png`... in a folder, several at once |
| `rotate FILE DEGREES -o OUT.pdf [--pages 1,2]` | turns pages clockwise |
| `extract-pages FILE PAGES -o OUT.pdf` | saves those pages, in that order, such as `3,1,5-7` |
| `split FILE -o FOLDER [--pages-per-file N]` | saves each page, or group of pages, as a file |
| `insert FILE SOURCE -o OUT.pdf [--at N] [--source-pages 1,3-4]` | puts pages of SOURCE into FILE, before page N (the end by default) |
| `replace FILE SOURCE -o OUT.pdf --at N [--count K] [--source-pages 1,3-4]` | replaces K pages from page N with pages of SOURCE |
| `move FILE PAGES -o OUT.pdf [--to N]` | moves pages to before page N (the end by default) |
| `merge FILE FILE... -o OUT.pdf` | joins PDFs |
| `set-metadata FILE -o OUT.pdf [--title T] [--author A]... [--remove NAME]` | changes the information: `--title`, `--author`, `--subject`, `--keywords`, `--creator`, `--producer` |
| `delete-pages FILE PAGES -o OUT.pdf` | removes pages, such as `2,5-7` |
| `crop FILE X0 Y0 X1 Y1 -o OUT.pdf [--pages 1,2]` | crops to a box measured from the top left |
| `blank-page FILE -o OUT.pdf [--position N] [--width W] [--height H]` | adds an empty page |
| `attach FILE ATTACHMENT -o OUT.pdf [--name NAME] [--description TEXT]` | attaches a file |
| `watermark FILE TEXT -o OUT.pdf [--pages 1,2] [--color red] [--opacity 0.3] [--size 60] [--rotation 45] [--font NAME]` | writes a text across the middle of the pages |
| `highlight FILE TEXT -o OUT.pdf [--kind highlight\|underline\|strikeout\|squiggly] [--color red] [--note TEXT] [--pages 1,2] [--case-sensitive]` | marks every place a text is found |
| `flatten FILE -o OUT.pdf [--field NAME] [--pages 1,2] [--annotations [--subtype Highlight]]` | makes the form fields (or the annotations) part of the page |
| `images-to-pdf IMAGE... -o OUT.pdf [--page-size image\|a4\|letter\|WxH] [--margin N] [--dpi N] [--orientation auto\|portrait\|landscape]` | makes a PDF with a page for each picture (JPEG, PNG, BMP, GIF, TIFF, JPEG 2000) |
| `compare OLD NEW [--visual] [--json] [--highlight PREFIX] [--report PDF] [--no-number-index]` | tells what changed between two PDFs; exit status 1 if they differ, as `diff` |
| `sanitize FILE -o OUT.pdf [--keep-info Title] [--keep-metadata] [--keep-scripts] [--keep-attachments] [--bookmarks] [--comments] [--form-values] [--structure] [--everything]` | takes metadata, scripts and attachments (and more if asked) out of a PDF |
| `compress FILE -o OUT.pdf [--no-deflate] [--keep-duplicates] [--no-clean] [--keep-layout] [--no-subset] [--linearize] [--max-dpi 150] [--jpeg-quality 80]` | saves a PDF smaller without changing what its pages show; with `--max-dpi` or `--jpeg-quality`, pictures lose detail |
| `validate FILE [--json]` | reads all of a PDF and reports what is wrong with it; exit status 1 if there are errors |
| `pdfa FILE [--level 2b] [--json]` | checks a PDF against PDF/A, at the level it claims or the one given; exit status 1 if it doesn't comply |
| `to-pdfa FILE -o OUT.pdf [--level 2b] [--json]` | converts a PDF to PDF/A and checks the file written; exit status 1 if it still doesn't comply |
| `pdfua FILE [--json]` | checks a PDF against PDF/UA-1, the standard for accessible PDFs; exit status 1 if it doesn't comply |
| `redaction-report FILE [--pattern RULE] [--pdf FILE] [--json FILE]` | Writes reports and prints the status, or prints JSON when neither output is given. Repeat `--pattern` to select rules. Exit 0 for verified, 1 for failed or suspicious, 3 for inconclusive. |
| `audit-redactions FILE [--pages 1,2] [--json]` | locates rectangles drawn over text. Exit 1 for suspicious, 3 for inconclusive and 0 for no overlays found. |
| `verify-redaction FILE [--pattern RULE] [--json]` | checks saved text with repeatable rules. Exit 0 for verified, 1 for findings, 3 for inconclusive. |
| `redact-sensitive FILE -o OUT.pdf [--pattern RULE] [--pages 1,2] [--fill COLOR] [--json]` | removes matching page content including hidden layers. Repeat the pattern option for multiple rules. |
| `redact FILE TEXT -o OUT.pdf [--fill black\|none\|COLOR] [--pages 1,2] [--case-sensitive] [--images pixels\|remove\|keep] [--graphics covered\|touched\|keep]` | removes a text from the PDF for good and draws a box where it was |
| `add-note FILE PAGE X Y TEXT -o OUT.pdf [--author NAME] [--open]` | puts a sticky note on a page |
| `add-link FILE PAGE X0 Y0 X1 Y1 -o OUT.pdf (--uri URL \| --to-page N) [--border 1]` | makes an area of a page a link |
| `delete-annotations FILE -o OUT.pdf [--pages 1,2] [--subtype Highlight] [--author NAME] [--contains TEXT]` | removes the annotations that match (all, if none given) |
| `add-image FILE PAGE X Y IMAGE -o OUT.pdf [--width 80] [--height 60] [--opacity 1] [--rotation 0]` | puts a picture (JPEG, PNG, BMP, GIF, TIFF, JPEG 2000) on a page, its top left corner at a position |
| `add-text FILE PAGE X Y TEXT -o OUT.pdf [--size 12] [--color black] [--font NAME] [--rotation 0]` | writes a text at a position measured from the top left of the page |
| `encrypt FILE -o OUT.pdf --user-password SECRET [--owner-password OTHER] [--algorithm aes-256]` | protects it with AES-256, or `aes-128` or `rc4-128` for old readers |
| `fill FILE name=value... -o OUT.pdf` | fills fields; `true` and `false` for check boxes |

A problem is a line starting with `ozaru:` on the standard error and the exit code 1; wrong
arguments exit with 2. `ozaru text file.pdf | head` ends quietly when `head` does.
