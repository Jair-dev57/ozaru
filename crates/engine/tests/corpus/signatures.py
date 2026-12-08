"""Makes the signed PDFs of tests/files/signatures, with pyHanko and OpenSSL.

    python signatures.py ../files/signatures

Needs `pip install pyhanko` and the `openssl` command. The certificates are
made anew each time, with names of nobody, and their keys are thrown away.
"""

import datetime
import io
import subprocess
import sys
import tempfile
from pathlib import Path

from pyhanko.pdf_utils.incremental_writer import IncrementalPdfFileWriter
from pyhanko.pdf_utils.reader import PdfFileReader
from pyhanko.sign import fields, signers
from pyhanko.sign.timestamps.dummy_client import DummyTimeStamper
from pyhanko.keys import load_cert_from_pemder, load_private_key_from_pemder
from pyhanko_certvalidator.registry import SimpleCertificateStore

OUT = Path(sys.argv[1])
WORK = Path(tempfile.mkdtemp())


def openssl(*args):
    subprocess.run(["openssl", *args], check=True, capture_output=True, cwd=WORK)


def authority():
    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key", "-out", "ca.pem",
            "-days", "3650", "-subj", "/C=CO/O=Example Trust/CN=Example Root CA",
            "-addext", "keyUsage=critical,keyCertSign,cRLSign")


def certificate(name, subject, key=("rsa:2048",), usage="digitalSignature,nonRepudiation", extra=""):
    openssl("req", "-newkey", *key, "-nodes", "-keyout", f"{name}.key", "-out", f"{name}.csr",
            "-subj", subject, "-utf8")
    (WORK / f"{name}.ext").write_text(f"keyUsage=critical,{usage}\n{extra}")
    openssl("x509", "-req", "-in", f"{name}.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-set_serial", "0x1234ABCD", "-days", "1825", "-extfile", f"{name}.ext",
            "-out", f"{name}.pem")


def signer(name):
    return signers.SimpleSigner.load(
        str(WORK / f"{name}.key"), str(WORK / f"{name}.pem"), ca_chain_files=(str(WORK / "ca.pem"),)
    )


def document():
    """A page with a line of text, written by hand."""
    content = b"BT /F1 14 Tf 72 720 Td (A contract to sign) Tj ET"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R "
        b"/Resources << /Font << /F1 5 0 R >> >> >>",
        b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content), content),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    start = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    out += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R /ID [<00112233> <00112233>] >>\n" % (len(objects) + 1)
    out += b"startxref\n%d\n%%%%EOF\n" % start
    return bytes(out)


def sign(data, who, field, timestamper=None, password=None, **metadata):
    writer = IncrementalPdfFileWriter(io.BytesIO(data))
    if password:
        writer.encrypt(password)
    out = signers.sign_pdf(
        writer,
        signers.PdfSignatureMetadata(field_name=field, **metadata),
        signer=signer(who),
        timestamper=timestamper,
    )
    return out.getvalue()


def stamper():
    registry = SimpleCertificateStore()
    registry.register(load_cert_from_pemder(str(WORK / "ca.pem")))
    return DummyTimeStamper(
        tsa_cert=load_cert_from_pemder(str(WORK / "tsa.pem")),
        tsa_key=load_private_key_from_pemder(str(WORK / "tsa.key"), passphrase=None),
        certs_to_embed=registry,
        fixed_dt=datetime.datetime(2026, 3, 4, 15, 6, 7, tzinfo=datetime.timezone.utc),
    )


def by_hand(name):
    """Signed with `openssl cms -stream`, which writes lengths left open (BER),
    as some signing tools do."""
    room = 16000
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /SigFlags 3 >> >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>",
        b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (Open lengths) /V 5 0 R /P 3 0 R "
        b"/Rect [0 0 0 0] >>",
        b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached "
        b"/M (D:20260102030405-05'00') /ByteRange [0 0000000000 0000000000 0000000000] "
        b"/Contents <" + b"0" * room + b"> >>",
    ]
    out = bytearray(b"%PDF-1.7\n")
    offsets = []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    start = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    out += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\n" % (len(objects) + 1)
    out += b"startxref\n%d\n%%%%EOF\n" % start

    first = out.index(b"/Contents <") + len(b"/Contents ")
    second = first + room + 2
    ranges = b"[0 %010d %010d %010d]" % (first, second, len(out) - second)
    at = out.index(b"[0 0000000000")
    out[at : at + len(ranges)] = ranges
    (WORK / "signed.bin").write_bytes(bytes(out[:first] + out[second:]))
    openssl("cms", "-sign", "-binary", "-stream", "-in", "signed.bin", "-signer", f"{name}.pem",
            "-inkey", f"{name}.key", "-certfile", "ca.pem", "-outform", "DER", "-out", "signature.der")
    signature = (WORK / "signature.der").read_bytes().hex().encode()
    out[first + 1 : first + 1 + len(signature)] = signature
    return bytes(out)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    authority()
    certificate("ada", "/C=CO/O=Example Corp/OU=Legal/CN=Ada Peña/emailAddress=ada@example.com")
    certificate("bo", "/C=CO/O=Example Corp/CN=Bo Test", key=("ec", "-pkeyopt", "ec_paramgen_curve:P-256"))
    certificate("tsa", "/O=Example Trust/CN=Example Time Authority",
                usage="digitalSignature", extra="extendedKeyUsage=critical,timeStamping\n")

    signed = sign(document(), "ada", "Signature1", reason="I agree", location="Bogotá",
                  contact_info="ada@example.com", name="Ada Peña")
    (OUT / "signed.pdf").write_bytes(signed)

    # Changed after signing: an update that adds a title.
    writer = IncrementalPdfFileWriter(io.BytesIO(signed))
    info = writer.set_info
    from pyhanko.pdf_utils import generic

    info(writer.add_object(generic.DictionaryObject({generic.pdf_name("/Title"): generic.TextStringObject("Changed")})))
    out = io.BytesIO()
    writer.write(out)
    (OUT / "changed-after.pdf").write_bytes(out.getvalue())

    two = sign(signed, "bo", "Signature2", subfilter=fields.SigSeedSubFilter.PADES, reason="Seen")
    (OUT / "two-signatures.pdf").write_bytes(two)

    certified = sign(document(), "ada", "Certification", certify=True,
                     docmdp_permissions=fields.MDPPerm.FILL_FORMS)
    (OUT / "certified.pdf").write_bytes(certified)

    (OUT / "timestamped.pdf").write_bytes(sign(document(), "bo", "Signature1", timestamper=stamper()))
    (OUT / "encrypted.pdf").write_bytes(sign_encrypted())
    (OUT / "open-lengths.pdf").write_bytes(by_hand("ada"))

    writer = IncrementalPdfFileWriter(io.BytesIO(document()))
    fields.append_signature_field(writer, fields.SigFieldSpec("Empty", box=(72, 600, 272, 660)))
    out = io.BytesIO()
    writer.write(out)
    (OUT / "unsigned-field.pdf").write_bytes(out.getvalue())


def sign_encrypted():
    from pyhanko.pdf_utils.writer import copy_into_new_writer

    writer = copy_into_new_writer(PdfFileReader(io.BytesIO(document())))
    writer.encrypt("owner", "user")
    out = io.BytesIO()
    writer.write(out)
    writer = IncrementalPdfFileWriter(io.BytesIO(out.getvalue()))
    writer.encrypt("user")
    return signers.sign_pdf(
        writer,
        signers.PdfSignatureMetadata(field_name="Signature1", reason="Private"),
        signer=signer("ada"),
    ).getvalue()


main()
