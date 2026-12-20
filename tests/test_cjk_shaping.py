"""Asian fonts every reader has, and the kerning and ligatures of font files."""

import struct
from pathlib import Path

import pytest

import ozaru
from ozaru import Text, TextArea

ONE_PAGE = Path(__file__).parent.parent / "crates/engine/tests/corpus/one-page.pdf"
FONT = Path(__file__).parent.parent / "docs/assets/OzaruStdSans-Regular.ttf"


def origins(path):
    """The x of every character drawn on the first page, by the character."""
    found = {}
    for block in ozaru.extract_dict(path, chars=True)[0]["blocks"]:
        for line in block.get("lines", []):
            for span in line["spans"]:
                for char in span["chars"]:
                    found.setdefault(char["c"], char["origin"][0])
    return found


def draw(tmp_path, *items):
    out = tmp_path / "out.pdf"
    ozaru.draw(ONE_PAGE, out, list(items))
    return out


# --- Asian fonts ---------------------------------------------------------------


@pytest.mark.parametrize(
    "font, text, base, cmap",
    [
        ("china-s", "你好，世界", "STSong-Light", "UniGB-UCS2-H"),
        ("china-t", "漢字測試", "MSung-Light", "UniCNS-UCS2-H"),
        ("japan", "こんにちは世界", "HeiseiMin-W3", "UniJIS-UCS2-H"),
        ("korea", "안녕하세요", "HYSMyeongJo-Medium", "UniKS-UCS2-H"),
    ],
)
def test_asian_text_is_written_without_a_font_file_and_extracts(tmp_path, font, text, base, cmap):
    out = draw(tmp_path, Text(1, 72, 100, text, font=font, size=20))
    assert text in ozaru.open(out)[0].text
    fonts = [f for f in ozaru.extract_fonts(out) if f.name == base]
    assert fonts and fonts[0].subtype == "Type0" and fonts[0].encoding == cmap
    assert not fonts[0].embedded
    assert out.stat().st_size < ONE_PAGE.stat().st_size + 3000


def test_the_names_of_the_asian_fonts_and_their_widths():
    assert ozaru.text_width("你好", font="china-s", size=10) == 20.0
    assert ozaru.text_width("你好", font="China_T", size=10) == 20.0
    assert ozaru.text_width("日本", font="japan", size=10) == 20.0
    # ASCII has the widths of Helvetica, in any of them.
    ascii_width = ozaru.text_width("Hello", font="korea", size=10)
    assert ascii_width == pytest.approx(ozaru.text_width("Hello", font="Helvetica", size=10), abs=0.01)
    with pytest.raises(ValueError, match="Basic Multilingual Plane"):
        ozaru.text_width("😀", font="japan")
    with pytest.raises(ValueError, match="Unknown font"):
        ozaru.text_width("a", font="klingon")


def test_text_without_spaces_breaks_between_characters_in_a_box(tmp_path):
    text = "日本語のテキストは、スペースがなくても行を折り返します。"
    measure = ozaru.measure_text(text, width=100, font="japan", size=14)
    assert len(measure.lines) > 2 and "".join(measure.lines) == text
    assert measure.width <= 100.01
    out = draw(tmp_path, TextArea(1, 72, 72, 172, 300, text, font="japan", size=14))
    assert "日本語" in ozaru.open(out)[0].text


# --- Kerning and ligatures -----------------------------------------------------


def _u16s(*values):
    return b"".join(struct.pack(">H", v) for v in values)


def _layout(tag, lookups):
    feature = _u16s(0, len(lookups), *range(len(lookups)))
    features = _u16s(1) + tag + _u16s(8) + feature
    body, offsets, at = b"", [], 2 + 2 * len(lookups)
    for lookup in lookups:
        offsets.append(at)
        body += lookup
        at += len(lookup)
    lookup_list = _u16s(len(lookups), *offsets) + body
    scripts = _u16s(0)
    features_at = 10 + len(scripts)
    return (
        b"\x00\x01\x00\x00"
        + _u16s(10, features_at, features_at + len(features))
        + scripts
        + features
        + lookup_list
    )


def _lookup(kind, subtable):
    return _u16s(kind, 0, 1, 8) + subtable


def _with_tables(font, tables):
    count = struct.unpack(">H", font[4:6])[0]
    found = {}
    for i in range(count):
        tag, _, offset, length = struct.unpack(">4sIII", font[12 + 16 * i : 28 + 16 * i])
        found[tag] = font[offset : offset + length]
    found.update(tables)
    ordered = sorted(found.items())
    out = font[:4] + _u16s(len(ordered), 0, 0, 0)
    offset = 12 + 16 * len(ordered)
    for tag, data in ordered:
        out += struct.pack(">4sIII", tag, 0, offset, len(data))
        offset += (len(data) + 3) // 4 * 4
    for _, data in ordered:
        out += data + b"\0" * (-len(data) % 4)
    return out


def glyph(character):
    # The capitals and the lower case of this font come in code order.
    return ord(character) - 31


@pytest.fixture(scope="module")
def kerned_font(tmp_path_factory):
    """OzaruStdSans with its kerning and ligatures replaced by ours: A and V 100 units
    closer, and f+i and f+f+i as the glyphs of `X` and `Z`."""
    pair = _u16s(1, 12, 4, 0, 1, 18) + _u16s(1, 1, glyph("A")) + _u16s(1, glyph("V")) + struct.pack(">h", -100)
    gpos = _layout(b"kern", [_lookup(2, pair)])
    ligature_set = (
        _u16s(2, 6, 12)
        + _u16s(glyph("Z"), 2, glyph("i"))
        + _u16s(glyph("X"), 3, glyph("f"), glyph("i"))
    )
    subtable = _u16s(1, 8, 1, 14) + _u16s(1, 1, glyph("f")) + ligature_set
    gsub = _layout(b"liga", [_lookup(4, subtable)])
    path = tmp_path_factory.mktemp("font") / "Kerned.ttf"
    path.write_bytes(_with_tables(FONT.read_bytes(), {b"GPOS": gpos, b"GSUB": gsub}))
    return path


def test_kerning_changes_the_width_by_the_pair_of_the_font(kerned_font):
    plain = ozaru.text_width("AV", font=kerned_font, size=10)
    kerned = ozaru.text_width("AV", font=kerned_font, size=10, kerning=True)
    assert plain - kerned == pytest.approx(100 / 2048 * 10, abs=1e-6)
    assert ozaru.text_width("VA", font=kerned_font, size=10, kerning=True) == pytest.approx(
        ozaru.text_width("VA", font=kerned_font, size=10)
    )


def test_kerned_text_is_drawn_closer_and_extracts_the_same(tmp_path, kerned_font):
    def second_letter_x(kerning):
        out = draw(tmp_path, Text(1, 300, 100, "AV", font=kerned_font, size=40, kerning=kerning))
        assert "AV" in ozaru.open(out)[0].text
        return origins(out)["V"]

    assert second_letter_x(False) - second_letter_x(True) == pytest.approx(100 / 2048 * 40, abs=0.05)


def test_ligatures_draw_one_glyph_and_extract_as_the_letters(tmp_path, kerned_font):
    out = draw(tmp_path, Text(1, 72, 100, "office", font=kerned_font, size=20, ligatures=True))
    assert "office" in ozaru.open(out)[0].text
    with_ligature = origins(out)
    # The three letters are one glyph, which extracts as them.
    assert "ffi" in with_ligature
    plain = origins(draw(tmp_path, Text(1, 72, 100, "office", font=kerned_font, size=20)))
    # The ligature is a glyph of its own width, so what follows it moves.
    assert with_ligature["c"] != plain["c"] and "ffi" not in plain
    assert ozaru.text_width("fi", font=kerned_font, size=10, ligatures=True) != ozaru.text_width(
        "fi", font=kerned_font, size=10
    )


def test_a_text_area_counts_the_kerning_where_lines_break(tmp_path, kerned_font):
    text = "AVAVAVAV AVAVAVAV"
    wide = ozaru.measure_text(text, width=1000, font=kerned_font, size=20)
    kerned = ozaru.measure_text(text, width=1000, font=kerned_font, size=20, kerning=True)
    assert kerned.width < wide.width
    out = draw(tmp_path, TextArea(1, 72, 72, 300, 200, text, font=kerned_font, size=20, kerning=True, ligatures=True))
    assert "AVAVAVAV" in ozaru.open(out)[0].text


def test_standard_fonts_and_fonts_without_the_tables_ignore_the_options(tmp_path):
    assert ozaru.text_width("AVfi", size=10, kerning=True, ligatures=True) == ozaru.text_width("AVfi", size=10)
    assert ozaru.text_width("AVfi", font=FONT, size=10, kerning=True, ligatures=True) == pytest.approx(
        ozaru.text_width("AVfi", font=FONT, size=10)
    )
    out = draw(tmp_path, Text(1, 72, 100, "AVfi", font=FONT, kerning=True, ligatures=True))
    assert "AVfi" in ozaru.open(out)[0].text
