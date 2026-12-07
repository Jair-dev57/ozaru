from pathlib import Path

import pytest

import ozaru
from ozaru._cli import main

PDF = Path(__file__).parent / "factura.pdf"


def with_attachments(tmp_path, names):
    source = PDF
    for number, name in enumerate(names):
        output = tmp_path / f"with-{number}.pdf"
        ozaru.open(source).add_attachment(output, name, b"theirs")
        source = output
    return source


@pytest.mark.parametrize(
    "name, safe",
    [
        ("report.csv", "report.csv"),
        ("año 2026.txt", "año 2026.txt"),
        ("../../escape.txt", "escape.txt"),
        ("..\\..\\escape.txt", "escape.txt"),
        ("/etc/passwd", "passwd"),
        ("..", "attachment"),
        (".bashrc", "bashrc"),
        ("folder/", "attachment"),
        ("a\x07\x08b\x7f.txt", "ab.txt"),
        ("photo‮gpj.exe", "photogpj.exe"),
        ('C:a<b>"c?.txt', "C_a_b__c_.txt"),
        ("con.txt", "_con.txt"),
        ("LPT1", "_LPT1"),
        ("console.txt", "console.txt"),
        ("trailing. . ", "trailing"),
        ("x" * 400 + ".pdf", "x" * 196 + ".pdf"),
        ("ñ" * 300, "ñ" * 100),
    ],
)
def test_safe_name(tmp_path, name, safe):
    attachment, = ozaru.attachments(with_attachments(tmp_path, [name]))
    assert attachment.safe_name == safe


def test_extracting_stays_in_the_folder_and_replaces_nothing(tmp_path, capsys):
    source = with_attachments(tmp_path, ["notes.txt", "../notes.txt", "..", "bell\x07.txt"])
    folder = tmp_path / "out"
    folder.mkdir()
    (folder / "notes.txt").write_bytes(b"mine")
    (folder / "attachment").symlink_to(tmp_path / "outside")

    main(["attachments", str(source), "-o", str(folder)])

    assert (folder / "notes.txt").read_bytes() == b"mine"
    assert not (tmp_path / "outside").exists()
    assert sorted(p.name for p in folder.iterdir()) == [
        "attachment", "attachment-2", "bell.txt", "notes-2.txt", "notes-3.txt", "notes.txt",
    ]
    capsys.readouterr()
    main(["attachments", str(source)])
    assert "\x07" not in capsys.readouterr().out
