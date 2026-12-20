# Asian text, kerning and ligatures

## Chinese, Japanese and Korean

The fonts of `ozaru.Text` and `ozaru.TextArea` can be one of four names, for the scripts every PDF reader
has a font for:

| `font=` | Script | PDF font | CMap |
|---|---|---|---|
| `"china-s"` | Simplified Chinese | `STSong-Light` | `UniGB-UCS2-H` |
| `"china-t"` | Traditional Chinese | `MSung-Light` | `UniCNS-UCS2-H` |
| `"japan"` | Japanese | `HeiseiMin-W3` | `UniJIS-UCS2-H` |
| `"korea"` | Korean | `HYSMyeongJo-Medium` | `UniKS-UCS2-H` |

```python
--8<-- "docs_src/asian_text.py"
```

```text
--8<-- "docs_src/asian_text.out"
```

The font **isn't in the file**: the PDF names it, and the reader draws the characters with a font of its
own for that script. A file with Asian text stays small, and the text is selectable, searchable and
extracts as what you wrote. The same happens in PyMuPDF with `china-s`, `japan` and the like.

Things to know:

- A reader without a font for the script shows the characters as blanks or boxes; nearly all of them
  have one. For a font that is always shown, give a TrueType file of the script as `font` (it is embedded,
  with only the glyphs used).
- Characters are two-byte codes, so those outside the Basic Multilingual Plane (emoji, rare ideographs) are
  a `ValueError`, as are control characters.
- **Widths:** ideographs, kana, hangul and punctuation of the script are a whole em; ASCII characters have
  the widths of Helvetica. PyMuPDF's `get_text_length` counts every character as a whole em.
- In a [`TextArea`](text-area.md) text with no spaces breaks between characters, so Chinese and Japanese lines
  fill the box. Line breaking rules for punctuation (not starting a line with `。`) aren't applied.
- ozaru's own page drawing (`render_page`) has no Asian font, so it shows the text as blanks; viewers show it.

## Kerning and ligatures

Fonts of a TrueType file can say which pairs of letters sit closer or farther apart (kerning: `AV`, `To`,
`Wa`) and which letters are one glyph (ligatures: `fi`, `fl`, `ffi`). Both are off by default; give
`kerning=True` and `ligatures=True` to `Text` and `TextArea`:

```python
ozaru.draw("in.pdf", "out.pdf", [
    ozaru.Text(1, 72, 100, "AVATAR Toy office fluffy", font="fonts/OpenSans-Regular.ttf",
               size=26, kerning=True, ligatures=True),
])
```

- The kerning is read from the `GPOS` table (the `kern` feature: pairs and classes of letters) or, if the
  font has none, from the old `kern` table.
- The ligatures are those of the `liga` feature of `GSUB`, the longest first (`ffi` before `fi`).
- A ligature is one glyph in the file but **extracts as the letters**: copying or searching "office" works.
- Both change the width of the text: `ozaru.text_width` and `ozaru.measure_text` take the same two options, and a
  `TextArea` breaks its lines with them.
- They only act on fonts of a file that have those tables. The standard fonts and the Asian fonts ignore them,
  and so does a TrueType font without the tables.
