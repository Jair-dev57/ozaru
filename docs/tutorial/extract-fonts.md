# Fonts

`ozaru.extract_fonts` lists the fonts of a PDF as `Font` objects: their name, kind,
encoding, the pages that use them and, for those that are embedded in the file, the
font file itself, which you can save and open in a font editor or install.

The example uses the [sample brochure](../assets/brochure.pdf){ download }, adds a
line of text in a TrueType font ([the font](../assets/OzaruStdSans-Regular.ttf){ download })
and lists the fonts that result.

```python
--8<-- "docs_src/extract_fonts.py"
```

Output:

```text
--8<-- "docs_src/extract_fonts.out"
```

## What a font says

| Attribute | What it is |
|-----------|------------|
| `name` | Its `/BaseFont`, with the subset tag (`FWEKXM+`) if it has one |
| `subtype` | `"Type1"`, `"TrueType"`, `"Type0"` (composite, for large alphabets and Unicode text), `"Type3"` or `"MMType1"` |
| `descendant` | For `"Type0"`, `"CIDFontType0"` or `"CIDFontType2"` |
| `encoding` | `"WinAnsiEncoding"`, `"Identity-H"`, `"Custom"`... |
| `embedded` | Whether the font program is in the file. The 14 standard fonts usually aren't: the reader brings its own |
| `subset` | Whether the name has a subset tag: only the glyphs the PDF uses are in it |
| `pages` | The pages, from 1, whose resources have it, also through the forms they paint |
| `xref` | The number of its object in the file (`None` for a font written inside the resources) |
| `extension`, `data` | The kind of font file (`"ttf"`, `"otf"`, `"cff"` or `"pfa"`) and its bytes, for an embedded font |

`font.save("name.ttf")` writes the font file. A subset font only has the glyphs the
PDF uses, so it can show that text but not write other text. Fonts have licenses:
that you can extract a font doesn't mean you may reuse it.

In a `Document`, `pdf.fonts` lists all the fonts and `page.fonts` those of a page.
The same font used on several pages is one `Font` with all its `pages`.

Next: [count pages](count-pages.md).
