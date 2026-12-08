import json
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

import pytest

import ozaru

FILES = Path(__file__).parent.parent / "crates" / "engine" / "tests" / "files" / "signatures"


def test_a_signature_says_who_signed_and_why():
    (signature,) = ozaru.signatures(FILES / "signed.pdf")

    assert signature.signer == "Ada Peña"
    assert signature.reason == "I agree"
    assert signature.location == "Bogotá"
    assert signature.format == "adbe.pkcs7.detached"
    assert signature.digest == "SHA-256"
    assert signature.covers_whole_file
    assert signature.date.tzinfo is not None
    assert signature.certification is None
    certificate = signature.certificate
    assert certificate.name == "Ada Peña"
    assert certificate.subject["O"] == "Example Corp"
    assert certificate.issuer_name == "Example Root CA"
    assert certificate.serial_number == "1234abcd"
    assert certificate.key == "RSA 2048"
    assert certificate.not_before < certificate.not_after
    assert certificate.der.startswith(b"\x30\x82")
    assert sorted(c.name for c in signature.certificates) == ["Ada Peña", "Example Root CA"]
    assert "Ada" in repr(signature) and "Ada" in repr(certificate)


def test_the_rest_of_what_a_signature_can_say():
    assert not ozaru.signatures(FILES / "changed-after.pdf")[0].covers_whole_file
    assert ozaru.signatures(FILES / "certified.pdf")[0].certification == "forms"
    stamped = ozaru.signatures(FILES / "timestamped.pdf")[0]
    assert stamped.timestamped
    assert stamped.timestamp == datetime(2026, 3, 4, 15, 6, 7, tzinfo=timezone.utc)
    assert ozaru.signatures(FILES / "unsigned-field.pdf") == []


def test_signatures_of_an_open_document_and_with_a_password():
    document = ozaru.open(FILES / "two-signatures.pdf")
    assert [s.field for s in document.signatures] == ["Signature1", "Signature2"]
    assert ozaru.signatures(FILES / "encrypted.pdf", password="user")[0].signer == "Ada Peña"
    with pytest.raises(ozaru.PasswordError):
        ozaru.signatures(FILES / "encrypted.pdf")


def test_the_command_line_lists_them():
    def run(*args):
        command = [sys.executable, "-X", "utf8", "-m", "ozaru", "signatures", *map(str, args)]
        return subprocess.run(command, capture_output=True, check=True, encoding="utf-8")

    done = run(FILES / "signed.pdf")
    assert "Ada Peña" in done.stdout and "covers the whole file" in done.stdout
    assert "Not verified" in done.stderr
    (found,) = json.loads(run(FILES / "signed.pdf", "--json").stdout)
    assert found["signer"] == "Ada Peña" and found["issuer"] == "Example Root CA"
    assert run(FILES / "unsigned-field.pdf").stdout == "No signatures.\n"
