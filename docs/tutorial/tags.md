# Tags

A **tagged** PDF says what its content is: this is a heading, this a
paragraph, this a table with its rows and cells, this a figure with a
description for people who can't see it. Screen readers follow the tags, and
so do tools that turn a PDF into another format. The tags are a tree (the
standard calls it the structure tree), in reading order, apart from the order
in which the page draws its text.

```python
import ozaru

for tag in ozaru.tags("report.pdf"):
    print(tag.kind, tag.text[:40])
```

`tags` returns the top elements (often one, `Document`), each with the ones
inside it in `children`; the list is empty if the PDF isn't tagged.

| Attribute | What it is |
|---|---|
| `kind` | The standard kind: `Document`, `H1`, `P`, `Figure`, `Table`, `TR`, `TH`, `TD`, `L`, `LI`, `Link`, `Span`... |
| `tag` | The name the PDF gives it. A PDF can use its own names (`Heading1`) and map them to standard kinds; `kind` is the kind it maps to. |
| `title` | Its title, if it has one. |
| `alt` | The alternate description, for figures and the like. |
| `language` | The language of its content, such as `en-US`, if it says. |
| `actual_text` | The text that stands for its content, if it gives one. |
| `expansion` | What an abbreviation in it stands for. |
| `pages` | The pages its content is on, counted from 1. |
| `text` | Its text, in the tags' reading order. |
| `children` | The elements inside it, in reading order. |

## The text of an element

`text` reads the content each element owns, in the order of the tags, not of
the page: a paragraph drawn in two pieces, the second first, still reads in
order. Headings, paragraphs, list items and other blocks are on lines of their
own; the cells of a table row are joined by tabs. Page headers, footers and
other content the PDF marks as an artifact aren't in any element.

```python
document = ozaru.tags("report.pdf")[0]
headings = [tag.text for tag in document.children if tag.kind in ("H1", "H2", "H3")]
figures = [tag.alt for tag in document.children if tag.kind == "Figure"]
```

A tree can be deep; walk it with a list rather than with recursion:

```python
pending = list(ozaru.tags("report.pdf"))
while pending:
    tag = pending.pop()
    if tag.kind == "Figure" and not tag.alt:
        print("A figure without a description on page", tag.pages)
    pending.extend(tag.children)
```

## Change the tags

A figure without a description says nothing to someone who can't see it.
`set_tags` changes the `alt`, `title`, `language`, `actual_text` and
`expansion` of the tags you read with `tags`, and with `language` the language
of the whole document; `None` removes an entry:

```python
document = ozaru.tags("report.pdf")[0]
changes = {}
for tag in document.children:
    if tag.kind == "Figure" and not tag.alt:
        changes[tag] = {"alt": "A chart of the sales by month"}
ozaru.set_tags("report.pdf", "described.pdf", changes, language="en-US")
```

The tags must come from the same file. With `incremental=True`, the change is
added at the end of the file, which keeps its signatures valid.

## Split and join

`extract_pages`, `split`, `merge`, `insert_pages` and `replace_pages` keep the
tags: the elements of the pages that are left out go, those of the pages put in
come with them, in their place, and each piece of content still leads to its
element. When joining, the elements of each PDF go into the first one's
`Document`, with their language if it differs.

## From the command line

```console
$ ozaru tags report.pdf
Document
  H1 (Heading1)	Annual report
  P	First piece of the paragraph, Second piece of the paragraph.
  Figure #1	[alt: A blue square, the logo]
  Table
    TR
      TH	Name
      TH	Amount
```

Each element is on its line, indented by its depth, with the PDF's own name
in brackets when it differs and the text of the elements that have no others
inside; figures are numbered. `--json` gives the whole tree with every
attribute.

To describe figure 1 and set the language of the document:

```console
$ ozaru tags report.pdf --alt "1=The company logo" --language en-US -o described.pdf
described.pdf
```
