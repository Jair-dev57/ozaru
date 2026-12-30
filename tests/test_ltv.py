"""Time stamps, validation data and revocation, with a local authority.

The certificates of tests/files/signatures/keys name http://127.0.0.1:47321 for
OCSP and CRLs; the server here answers there with the answers made by
crates/engine/tests/corpus/keys.py. It stamps time with `openssl ts`, so the
tests that need a time stamp authority are skipped without OpenSSL.
"""

import shutil
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest

import ozaru

ENGINE = Path(__file__).parent.parent / "crates" / "engine" / "tests" / "files"
KEYS = ENGINE / "signatures" / "keys"
PDF = ENGINE / "report-flate.pdf"
PASSWORD = "clave-secreta"
CA = KEYS / "ca.pem"
PORT = 47321
TSA = f"http://127.0.0.1:{PORT}/tsa"

# The serial numbers of the certificates of rsa.p12 and revoked.p12, as DER.
RSA_SERIAL = b"\x02\x02\x51\x50"
REVOKED_SERIAL = b"\x02\x02\x51\x55"

needs_openssl = pytest.mark.skipif(shutil.which("openssl") is None, reason="needs openssl")


def openssl_tsa(request: bytes) -> bytes:
    with tempfile.TemporaryDirectory() as folder:
        folder = Path(folder)
        (folder / "request.tsq").write_bytes(request)
        (folder / "serial").write_text("01\n")
        # OpenSSL reads `\` in its configuration as an escape: Windows paths go
        # with `/`, which it takes too.
        (folder / "tsa.cnf").write_text(
            "[tsa]\ndefault_tsa = here\n[here]\n"
            f"serial = {(folder / 'serial').as_posix()}\n"
            f"signer_cert = {(KEYS / 'tsa.pem').as_posix()}\n"
            f"signer_key = {(KEYS / 'tsa.key').as_posix()}\n"
            f"certs = {(KEYS / 'tsa.pem').as_posix()}\n"
            "signer_digest = sha256\ndefault_policy = 1.2.3.4.1\n"
            "digests = sha256, sha384, sha512\nordering = yes\ness_cert_id_alg = sha256\n"
        )
        subprocess.run(
            ["openssl", "ts", "-reply", "-config", folder / "tsa.cnf", "-queryfile", folder / "request.tsq",
             "-out", folder / "response.tsr", "-passin", "pass:"],
            check=True, capture_output=True,
        )
        return (folder / "response.tsr").read_bytes()


class Authority(BaseHTTPRequestHandler):
    asked: list[str] = []
    down = False

    def log_message(self, *args):
        pass

    def answer(self, data, kind):
        if Authority.down or data is None:
            self.send_error(503 if Authority.down else 404)
            return
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        Authority.asked.append(f"GET {self.path}")
        self.answer((KEYS / "ca.crl").read_bytes() if self.path == "/ca.crl" else None, "application/pkix-crl")

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        Authority.asked.append(f"POST {self.path}")
        if self.path == "/tsa":
            self.answer(openssl_tsa(body), "application/timestamp-reply")
        elif self.path == "/ocsp" and RSA_SERIAL in body:
            self.answer((KEYS / "rsa.ocsp").read_bytes(), "application/ocsp-response")
        elif self.path == "/ocsp" and REVOKED_SERIAL in body:
            self.answer((KEYS / "revoked.ocsp").read_bytes(), "application/ocsp-response")
        else:
            self.answer(None, "")


@pytest.fixture(scope="module")
def server():
    httpd = ThreadingHTTPServer(("127.0.0.1", PORT), Authority)
    thread = threading.Thread(target=httpd.serve_forever, daemon=True)
    thread.start()
    yield Authority
    httpd.shutdown()
    httpd.server_close()


@pytest.fixture(autouse=True)
def fresh(server):
    server.asked.clear()
    server.down = False


def sign(out, key="rsa.p12", **options):
    ozaru.sign(PDF, out, key=KEYS / key, key_password=PASSWORD, **options)


def test_ltv_keeps_what_shows_the_signer_wasnt_revoked(tmp_path, server):
    out = tmp_path / "ltv.pdf"
    sign(out, ltv=True, pades=True)
    assert server.asked == ["POST /ocsp"]
    (check,) = ozaru.verify_signatures(out, trusted=CA, revocation=True)
    assert check.revocation_checked and not check.revoked, check.problems
    assert not check.covers_whole_file and not check.changed_after
    assert check.signature.only_validation_after
    assert check.ok
    # Asking again finds it all in the file.
    server.asked.clear()
    (check,) = ozaru.verify_signatures(out, trusted=CA, revocation=True, online=True)
    assert check.ok and server.asked == []


def test_without_validation_data_revocation_isnt_known(tmp_path, server):
    out = tmp_path / "signed.pdf"
    sign(out)
    (check,) = ozaru.verify_signatures(out, trusted=CA)
    assert check.ok and not check.revocation_checked
    (check,) = ozaru.verify_signatures(out, trusted=CA, revocation=True)
    assert check.trusted and not check.revocation_checked and not check.ok
    assert any("revocation" in problem for problem in check.problems)
    # Online, the server answers.
    (check,) = ozaru.verify_signatures(out, trusted=CA, revocation=True, online=True)
    assert check.ok and check.revocation_checked
    assert server.asked == ["POST /ocsp"]


def test_a_revoked_certificate(tmp_path, server):
    out = tmp_path / "revoked.pdf"
    sign(out, key="revoked.p12", ltv=True)
    (check,) = ozaru.verify_signatures(out, trusted=CA, revocation=True)
    assert check.revoked and not check.trusted and not check.ok
    assert any("revoked" in problem for problem in check.problems)


def test_a_crl_when_ocsp_fails(tmp_path, server):
    out = tmp_path / "signed.pdf"
    sign(out)
    original = Authority.do_POST
    Authority.do_POST = lambda self: (self.rfile.read(int(self.headers["Content-Length"])), self.answer(None, ""))
    try:
        ozaru.add_validation_data(out, tmp_path / "crl.pdf")
    finally:
        Authority.do_POST = original
    assert server.asked == ["GET /ca.crl"]
    (check,) = ozaru.verify_signatures(tmp_path / "crl.pdf", trusted=CA, revocation=True)
    assert check.ok, check.problems


def test_servers_down(tmp_path, server):
    out = tmp_path / "signed.pdf"
    sign(out)
    server.down = True
    with pytest.raises(ValueError, match="No server said whether the certificate of"):
        ozaru.add_validation_data(out, tmp_path / "ltv.pdf")
    with pytest.raises(ValueError, match="No server said"):
        sign(tmp_path / "ltv.pdf", ltv=True)
    # Verifying online only misses the answer.
    (check,) = ozaru.verify_signatures(out, trusted=CA, revocation=True, online=True)
    assert check.trusted and not check.revocation_checked
    with pytest.raises(ValueError, match="needs revocation"):
        ozaru.verify_signatures(out, trusted=CA, online=True)


def test_validation_data_given_offline(tmp_path, server):
    out = tmp_path / "signed.pdf"
    sign(out)
    ozaru.add_validation_data(
        out, tmp_path / "ltv.pdf", certificates=CA, ocsps=[KEYS / "rsa.ocsp"], crls=(KEYS / "ca.crl").read_bytes(),
        online=False,
    )
    assert server.asked == []
    doc = ozaru.open(tmp_path / "ltv.pdf")
    (check,) = doc.verify_signatures(trusted=CA, revocation=True)
    assert check.ok
    # Another change after it is one.
    doc.rotate(tmp_path / "rotated.pdf", 90, incremental=True)
    (check,) = ozaru.verify_signatures(tmp_path / "rotated.pdf", trusted=CA, revocation=True)
    assert check.intact and check.changed_after and not check.ok


@needs_openssl
def test_a_signature_with_a_time_stamp(tmp_path, server):
    out = tmp_path / "stamped.pdf"
    sign(out, timestamp=TSA, pades=True)
    assert server.asked == ["POST /tsa"]
    (check,) = ozaru.verify_signatures(out, trusted=CA)
    assert check.ok and check.timestamp_trusted, check.problems
    assert check.signature.timestamped and check.signature.timestamp is not None
    # A function can be the authority.
    asked = []

    def authority(request):
        asked.append(request)
        return openssl_tsa(request)

    sign(tmp_path / "function.pdf", timestamp=authority)
    assert len(asked) == 1
    (check,) = ozaru.verify_signatures(tmp_path / "function.pdf", trusted=CA)
    assert check.timestamp_trusted


@needs_openssl
def test_a_wrong_time_stamp_is_refused(tmp_path, server):
    answers = []
    sign(tmp_path / "first.pdf", timestamp=lambda request: answers.append(openssl_tsa(request)) or answers[-1])
    # An answer to another request.
    with pytest.raises(ValueError, match="time stamp"):
        sign(tmp_path / "bad.pdf", timestamp=lambda request: answers[0])

    def failing(request):
        raise ConnectionError("the authority is away")

    with pytest.raises(ConnectionError, match="away"):
        sign(tmp_path / "bad.pdf", timestamp=failing)
    with pytest.raises(ValueError, match="http or https"):
        sign(tmp_path / "bad.pdf", timestamp="file:///etc/passwd")
    with pytest.raises(TypeError):
        sign(tmp_path / "bad.pdf", timestamp=42)
    assert not (tmp_path / "bad.pdf").exists()


@needs_openssl
def test_the_whole_long_term_chain(tmp_path, server):
    """B-LTA: a stamped signature, its validation data, and a document time
    stamp over all of it."""
    sign(tmp_path / "lt.pdf", timestamp=TSA, ltv=True, pades=True)
    ozaru.timestamp(tmp_path / "lt.pdf", tmp_path / "lta.pdf", TSA)
    checks = ozaru.verify_signatures(tmp_path / "lta.pdf", trusted=CA, revocation=True)
    assert [c.signature.is_document_timestamp for c in checks] == [False, True]
    signature, stamp = checks
    assert signature.ok and signature.revocation_checked and signature.timestamp_trusted, signature.problems
    assert not signature.covers_whole_file and not signature.changed_after
    assert stamp.intact and stamp.trusted and stamp.covers_whole_file
    assert stamp.signature.field == "Timestamp1"


def test_the_command_line(tmp_path, server, capsys):
    from ozaru._cli import main

    out = tmp_path / "signed.pdf"
    sign(out)
    main(["ltv", str(out), "-o", str(tmp_path / "ltv.pdf")])
    main(["verify", str(tmp_path / "ltv.pdf"), "--trust", str(CA), "--revocation"])
    printed = capsys.readouterr().out
    assert "only validation data added after" in printed and "not revoked" in printed
    with pytest.raises(SystemExit):
        main(["verify", str(out), "--trust", str(CA), "--revocation"])


@needs_openssl
def test_document_and_cli_timestamp_validation_data(tmp_path, server):
    from ozaru._cli import main

    signed, validated = tmp_path / "signed.pdf", tmp_path / "validated.pdf"
    sign(signed)
    main(["ltv", str(signed), "-o", str(validated)])
    first, second = tmp_path / "document.pdf", tmp_path / "cli.pdf"
    ozaru.open(validated).timestamp(first, TSA)
    main(["timestamp", str(validated), TSA, "-o", str(second)])
    for path in (first, second):
        signature, stamp = ozaru.verify_signatures(path, trusted=CA, revocation=True)
        assert signature.intact and signature.revocation_checked
        assert stamp.intact and stamp.trusted and stamp.covers_whole_file
