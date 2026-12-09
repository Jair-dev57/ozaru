import shutil
import subprocess
import sys
from pathlib import Path

import pytest

import ozaru

ENGINE = Path(__file__).parent.parent / "crates" / "engine" / "tests" / "files"
KEYS = ENGINE / "signatures" / "keys"
PDF = ENGINE / "report-flate.pdf"
PASSWORD = "clave-secreta"
CA = KEYS / "ca.pem"


def drawn(path, box, annotations=True):
    return ozaru.render_page(path, 1, clip=box, format="pgm", gray=True, annotations=annotations)


def checked(path, count=1):
    checks = ozaru.verify_signatures(path, trusted=CA)
    assert len(checks) == count
    for check in checks:
        assert check.intact and check.trusted, check.problems
    assert checks[-1].ok
    return checks


@pytest.mark.parametrize(
    "key, password",
    [
        ("rsa.p12", PASSWORD),
        ("rsa-legacy.p12", PASSWORD),
        ("rsa-no-password.p12", None),
        ("p256.pfx", PASSWORD),
        ("p384-3des.p12", PASSWORD),
        ("p521-pbmac1.p12", PASSWORD),
        ("p384-with-chain.pem", None),
    ],
)
def test_every_kind_of_key_file_signs(tmp_path, key, password):
    out = tmp_path / "signed.pdf"
    ozaru.sign(PDF, out, key=KEYS / key, key_password=password, reason="Acuerdo", location="Bogotá")
    (check,) = checked(out)
    assert check.signature.reason == "Acuerdo"
    assert check.signature.location == "Bogotá"
    assert check.signature.field == "Signature1"
    assert out.read_bytes().startswith(PDF.read_bytes())


def test_a_key_and_its_certificate_in_separate_files(tmp_path):
    out = tmp_path / "signed.pdf"
    ozaru.sign(
        PDF, out, key=KEYS / "rsa-pkcs1-aes.pem", key_password=PASSWORD,
        certificate=KEYS / "rsa.pem", chain=[KEYS / "ca.pem"],
    )
    checked(out)
    # Without the authority in the file, it is still intact, and trusted when
    # the authority is the one trusted.
    ozaru.sign(PDF, out, key=(KEYS / "p256-sec1.pem").read_bytes(), certificate=KEYS / "p256.pem")
    (check,) = checked(out)
    assert len(check.signature.certificates) == 1


def test_a_visible_signature_and_a_certification(tmp_path):
    # The certifier leaves an empty field for the next signer.
    form = tmp_path / "form.pdf"
    ozaru.add_fields(PDF, form, [ozaru.SignatureField(1, "Approval", (300, 40, 520, 100))])
    first = tmp_path / "first.pdf"
    ozaru.open(form).sign(
        first, key=KEYS / "p256.pfx", key_password=PASSWORD, rect=(40, 40, 260, 100),
        certify="forms", pades=True, hash="sha384", name="Ada Peña",
    )
    (check,) = checked(first)
    assert check.signature.certification == "forms"
    assert check.signature.format == "ETSI.CAdES.detached"
    assert check.signature.page == 1
    assert check.signature.digest == "SHA-384"
    fields = {field.name: field for field in ozaru.form_fields(first)}
    assert fields["Signature1"].kind == "signature" and fields["Signature1"].page == 1
    assert [round(v) for v in fields["Signature1"].rect] == [40, 40, 260, 100]
    assert drawn(first, (40, 40, 260, 100)) != drawn(first, (40, 40, 260, 100), annotations=False)

    # A new box would change the certified page; the empty field can be signed.
    with pytest.raises(ValueError, match="certified"):
        ozaru.sign(first, tmp_path / "x.pdf", key=KEYS / "rsa.p12", key_password=PASSWORD, rect=(0, 0, 50, 50))
    second = tmp_path / "second.pdf"
    ozaru.sign(first, second, key=KEYS / "rsa.p12", key_password=PASSWORD, field="Approval",
               text="Approved\nby the board")
    checks = checked(second, 2)
    assert [c.signature.field for c in checks] == ["Signature1", "Approval"]
    assert not checks[0].covers_whole_file
    assert drawn(second, (300, 40, 520, 100)) != drawn(first, (300, 40, 520, 100))
    with pytest.raises(ValueError, match="first signature"):
        ozaru.sign(second, tmp_path / "x.pdf", key=KEYS / "rsa.p12", key_password=PASSWORD, certify="forms")
    with pytest.raises(ValueError, match="already signed"):
        ozaru.sign(second, tmp_path / "x.pdf", key=KEYS / "rsa.p12", key_password=PASSWORD, field="Approval")
    # An invisible signature changes nothing that shows.
    third = tmp_path / "third.pdf"
    ozaru.sign(second, third, key=KEYS / "p256.pfx", key_password=PASSWORD)
    checked(third, 3)


def test_a_function_can_sign_for_a_key_kept_elsewhere(tmp_path):
    cryptography = pytest.importorskip("cryptography")
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import padding

    key = serialization.load_pem_private_key((KEYS / "rsa-pkcs1.pem").read_bytes(), None)
    seen = []

    def signer(data):
        seen.append(data)
        return key.sign(data, padding.PKCS1v15(), hashes.SHA256())

    out = tmp_path / "signed.pdf"
    ozaru.sign(PDF, out, signer=signer, certificate=KEYS / "rsa.pem", chain=CA)
    checked(out)
    assert len(seen) == 1 and isinstance(seen[0], bytes)
    assert cryptography


def test_what_a_signer_function_does_wrong_is_told(tmp_path):
    class TokenRemoved(Exception):
        pass

    def removed(data):
        raise TokenRemoved("the token was removed")

    with pytest.raises(TokenRemoved):
        ozaru.sign(PDF, tmp_path / "x.pdf", signer=removed, certificate=KEYS / "rsa.pem")
    assert not (tmp_path / "x.pdf").exists()
    out = tmp_path / "bad.pdf"
    ozaru.sign(PDF, out, signer=lambda data: b"\x01" * 256, certificate=KEYS / "rsa.pem")
    (check,) = ozaru.verify_signatures(out, trusted=CA)
    assert not check.intact
    with pytest.raises(TypeError):
        ozaru.sign(PDF, out, signer="not a function", certificate=KEYS / "rsa.pem")
    with pytest.raises(ValueError, match="certificate"):
        ozaru.sign(PDF, out, signer=lambda data: b"")


def test_bad_requests_are_refused(tmp_path):
    out = tmp_path / "x.pdf"
    with pytest.raises(ozaru.PasswordError, match="key_password"):
        ozaru.sign(PDF, out, key=KEYS / "rsa.p12")
    with pytest.raises(ozaru.PasswordError, match="incorrect"):
        ozaru.sign(PDF, out, key=KEYS / "rsa.p12", key_password="no")
    with pytest.raises(ValueError, match="isn't the one"):
        ozaru.sign(PDF, out, key=KEYS / "p256-sec1.pem", certificate=KEYS / "rsa.pem")
    with pytest.raises(ValueError, match="no certificate"):
        ozaru.sign(PDF, out, key=KEYS / "p256-sec1.pem")
    with pytest.raises(ValueError, match="no private key"):
        ozaru.sign(PDF, out, key=KEYS / "rsa.pem")
    with pytest.raises(ValueError, match="either"):
        ozaru.sign(PDF, out, key=KEYS / "rsa.p12", signer=lambda d: d)
    with pytest.raises(ValueError, match="key to sign"):
        ozaru.sign(PDF, out)
    with pytest.raises(ValueError, match="sha256"):
        ozaru.sign(PDF, out, key=KEYS / "rsa.p12", key_password=PASSWORD, hash="sha1")
    with pytest.raises(ValueError, match="certify"):
        ozaru.sign(PDF, out, key=KEYS / "rsa.p12", key_password=PASSWORD, certify="all")
    with pytest.raises(ValueError, match="counted from 1"):
        ozaru.sign(PDF, out, key=KEYS / "rsa.p12", key_password=PASSWORD, page=0)
    with pytest.raises(IndexError):
        ozaru.sign(PDF, out, key=KEYS / "rsa.p12", key_password=PASSWORD, page=9, rect=(0, 0, 10, 10))
    with pytest.raises(ValueError, match="protected"):
        ozaru.sign(ENGINE / "report-rc4-128.pdf", out, key=KEYS / "rsa.p12", key_password=PASSWORD)
    assert not out.exists()


def test_the_command_line_signs(tmp_path):
    out = tmp_path / "signed.pdf"
    run = subprocess.run(
        [sys.executable, "-m", "ozaru", "sign", str(PDF), "-o", str(out), "--key", str(KEYS / "rsa.p12"),
         "--reason", "Visto bueno", "--rect", "40", "40", "200", "90", "--pades"],
        capture_output=True, text=True, env={**__import__("os").environ, "OZARU_KEY_PASSWORD": PASSWORD},
    )
    assert run.returncode == 0, run.stderr
    (check,) = checked(out)
    assert check.signature.reason == "Visto bueno"
    run = subprocess.run(
        [sys.executable, "-m", "ozaru", "verify", str(out), "--trust", str(CA)], capture_output=True, text=True
    )
    assert run.returncode == 0, run.stdout + run.stderr


def test_other_programs_accept_the_signatures(tmp_path):
    out = tmp_path / "signed.pdf"
    form = tmp_path / "form.pdf"
    ozaru.add_fields(PDF, form, [ozaru.SignatureField(1, "Second", (40, 40, 200, 90))])
    ozaru.sign(form, out, key=KEYS / "p521-pbmac1.p12", key_password=PASSWORD, pades=True, certify="forms")
    twice = tmp_path / "twice.pdf"
    ozaru.sign(out, twice, key=KEYS / "rsa-legacy.p12", key_password=PASSWORD, field="Second")
    tried = False
    if shutil.which("pdfsig"):
        tried = True
        run = subprocess.run(["pdfsig", "-nocert", str(twice)], capture_output=True, text=True)
        assert run.stdout.count("Signature is Valid") == 2, run.stdout
    try:
        from pyhanko.keys import load_cert_from_pemder
        from pyhanko.pdf_utils.reader import PdfFileReader
        from pyhanko.sign.validation import validate_pdf_signature
        from pyhanko_certvalidator import ValidationContext
    except ImportError:
        pass
    else:
        tried = True
        with open(twice, "rb") as file:
            for signature in PdfFileReader(file).embedded_signatures:
                context = ValidationContext(trust_roots=[load_cert_from_pemder(str(CA))])
                status = validate_pdf_signature(signature, context)
                assert status.intact and status.valid and status.trusted and status.docmdp_ok
    if not tried:
        pytest.skip("neither pdfsig nor pyHanko is installed")
