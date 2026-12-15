"""The text of a PDF as JSON, HTML and XML, made from `extract_dict`."""

from __future__ import annotations

import json
import math
from html import escape
from typing import Any, Sequence

from .ozaru import extract_dict

__all__ = ["extract_json", "extract_html", "extract_xml"]


def extract_json(
    path: Any,
    *,
    chars: bool = False,
    pages: Sequence[int] | None = None,
    password: str | None = None,
    indent: int | None = None,
) -> str:
    """Return the text of the PDF as JSON: the list `extract_dict` gives, one object for each page.

    `indent` is the indentation of the JSON, or `None` for one line.
    """
    return json.dumps(
        extract_dict(path, chars=chars, pages=pages, password=password),
        indent=indent,
        ensure_ascii=False,
    )


def _name(font: str | None) -> str:
    return (font or "").rsplit("+", 1)[-1]


def _color(value: int) -> str:
    return f"#{value:06x}"


def _numbers(values: Sequence[float]) -> str:
    return " ".join(f"{v:g}" for v in values)


def _flat(quad: Sequence[Sequence[float]]) -> list[float]:
    return [v for point in quad for v in point]


def extract_xml(
    path: Any,
    *,
    pages: Sequence[int] | None = None,
    password: str | None = None,
) -> str:
    """Return the text of the PDF as XML, down to each character with its quad.

    ```xml
    <document>
    <page number="1" width="595" height="842">
    <block bbox="x0 y0 x1 y1"><line bbox="..." wmode="0" dir="1 0"><font name="Arial" size="12">
    <char quad="ulx uly urx ury llx lly lrx lry" x="..." y="..." color="#000000" c="A"/>
    </font></line></block></page></document>
    ```

    A span is a `font` element. Points are measured as the box of a word is.
    """
    out = ["<document>"]
    for page in extract_dict(path, chars=True, pages=pages, password=password):
        out.append(f'<page number="{page["page"]}" width="{page["width"]:g}" height="{page["height"]:g}">')
        for block in page["blocks"]:
            out.append(f'<block bbox="{_numbers(block["bbox"])}">')
            for line in block["lines"]:
                out.append(
                    f'<line bbox="{_numbers(line["bbox"])}" wmode="{line["wmode"]}" '
                    f'dir="{_numbers(line["dir"])}">'
                )
                for span in line["spans"]:
                    out.append(
                        f'<font name="{escape(_name(span["font"]), quote=True)}" size="{span["size"]:g}" '
                        f'flags="{span["flags"]}" color="{_color(span["color"])}">'
                    )
                    for c in span["chars"]:
                        x, y = c["origin"]
                        out.append(
                            f'<char quad="{_numbers(_flat(c["quad"]))}" x="{x:g}" y="{y:g}" '
                            f'c="{escape(c["c"], quote=True)}"/>'
                        )
                    out.append("</font>")
                out.append("</line>")
            out.append("</block>")
        out.append("</page>")
    out.append("</document>")
    return "\n".join(out) + "\n"


def extract_html(
    path: Any,
    *,
    pages: Sequence[int] | None = None,
    password: str | None = None,
) -> str:
    """Return the text of the PDF as HTML, each line placed where it is on its page.

    Each page is a `div` as large as the page, and each line a `p` placed from its first character, with a
    `span` for each piece of one font, size and color. It is for looking at, not a reflowable document: the
    lines are where the PDF has them.
    """
    out = []
    for page in extract_dict(path, pages=pages, password=password):
        out.append(
            f'<div id="page{page["page"]}" style="position:relative;overflow:hidden;'
            f'width:{page["width"]:g}pt;height:{page["height"]:g}pt;background-color:white">'
        )
        for block in page["blocks"]:
            for line in block["lines"]:
                first = line["spans"][0]
                x, y = first["origin"]
                top = y - first["ascender"]
                height = first["ascender"] - first["descender"]
                dx, dy = line["dir"]
                turn = ""
                if abs(dx - 1) > 1e-6 or abs(dy) > 1e-6:
                    angle = math.degrees(math.atan2(dy, dx))
                    turn = f";transform-origin:0 {first['ascender']:g}pt;transform:rotate({angle:g}deg)"
                out.append(
                    f'<p style="position:absolute;white-space:pre;margin:0;padding:0;'
                    f'top:{top:g}pt;left:{x:g}pt;line-height:{height:g}pt{turn}">'
                    + "".join(_span_html(span) for span in line["spans"])
                    + "</p>"
                )
        out.append("</div>")
    return "\n".join(out) + "\n"


def _span_html(span: dict) -> str:
    style = [f"font-size:{span['size']:g}pt", f"color:{_color(span['color'])}"]
    name = _name(span["font"])
    if name:
        generic = "monospace" if span["flags"] & 8 else "serif" if span["flags"] & 4 else "sans-serif"
        style.append(f"font-family:'{name}',{generic}")
    if span["flags"] & 16:
        style.append("font-weight:bold")
    if span["flags"] & 2:
        style.append("font-style:italic")
    return f'<span style="{";".join(style)}">{escape(span["text"])}</span>'
