"""Makes the signed PDFs of tests/files/signatures, with pyHanko and OpenSSL.

    python signatures.py ../files/signatures

Needs `pip install pyhanko` and the `openssl` command, 3.4 or later. The
certificates are made anew each time, with names of nobody, valid from 2025 to
2035, and their keys are thrown away. ca.der is the authority to trust.
"""

import datetime
import io
import subprocess
import sys
import tempfile
from pathlib import Path

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import padding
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


VALID = ("-not_before", "20250101000000Z", "-not_after", "20350101000000Z")


def authority():
    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key", "-out", "ca.pem",
            *VALID, "-subj", "/C=CO/O=Example Trust/CN=Example Root CA",
            "-addext", "keyUsage=critical,keyCertSign,cRLSign")
    openssl("x509", "-in", "ca.pem", "-outform", "DER", "-out", "ca.der")


def certificate(name, subject, key=("rsa:2048",), usage="digitalSignature,nonRepudiation", extra="",
                issuer="ca", dates=VALID):
    openssl("req", "-newkey", *key, "-nodes", "-keyout", f"{name}.key", "-out", f"{name}.csr",
            "-subj", subject, "-utf8")
    (WORK / f"{name}.ext").write_text(f"keyUsage=critical,{usage}\n{extra}")
    openssl("x509", "-req", "-in", f"{name}.csr", "-CA", f"{issuer}.pem", "-CAkey", f"{issuer}.key",
            "-set_serial", "0x1234ABCD", *dates, "-extfile", f"{name}.ext", "-out", f"{name}.pem")


def signer(name, *above, **options):
    chain = tuple(str(WORK / f"{one}.pem") for one in (*above, "ca"))
    return signers.SimpleSigner.load(
        str(WORK / f"{name}.key"), str(WORK / f"{name}.pem"), ca_chain_files=chain, **options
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


def sign(data, who, field, timestamper=None, password=None, above=(), pss=False, **metadata):
    writer = IncrementalPdfFileWriter(io.BytesIO(data))
    if password:
        writer.encrypt(password)
    out = signers.sign_pdf(
        writer,
        signers.PdfSignatureMetadata(field_name=field, **metadata),
        signer=signer(who, *above, prefer_pss=pss),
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


def by_hand(name, subfilter=b"adbe.pkcs7.detached"):
    """Signed with `openssl cms -stream`, which writes lengths left open (BER),
    as some signing tools do."""
    room = 16000
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /SigFlags 3 >> >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R] >>",
        b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (Open lengths) /V 5 0 R /P 3 0 R "
        b"/Rect [0 0 0 0] >>",
        b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /" + subfilter + b" "
        + certificate_entry(name, subfilter)
        + b"/M (D:20260102030405-05'00') /ByteRange [0 0000000000 0000000000 0000000000] "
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
    cms = ["cms", "-sign", "-binary", "-signer", f"{name}.pem", "-inkey", f"{name}.key",
           "-certfile", "ca.pem", "-outform", "DER", "-out", "signature.der"]
    if subfilter == b"adbe.pkcs7.detached":
        openssl(*cms, "-stream", "-in", "signed.bin")
    elif subfilter == b"adbe.pkcs7.sha1":
        # The SHA-1 of the file is what is signed, kept inside.
        openssl("dgst", "-sha1", "-binary", "-out", "digest.bin", "signed.bin")
        openssl(*cms, "-nodetach", "-in", "digest.bin")
    else:
        # A bare RSA signature, as an octet string.
        # Some systems forbid the openssl command to sign with SHA-1.
        key = serialization.load_pem_private_key((WORK / f"{name}.key").read_bytes(), None)
        raw = key.sign((WORK / "signed.bin").read_bytes(), padding.PKCS1v15(), hashes.SHA1())
        (WORK / "signature.der").write_bytes(b"\x04\x82" + len(raw).to_bytes(2, "big") + raw)
    signature = (WORK / "signature.der").read_bytes().hex().encode()
    out[first + 1 : first + 1 + len(signature)] = signature
    return bytes(out)


def certificate_entry(name, subfilter):
    if subfilter != b"adbe.x509.rsa_sha1":
        return b""
    openssl("x509", "-in", f"{name}.pem", "-outform", "DER", "-out", "cert.der")
    return b"/Cert <" + (WORK / "cert.der").read_bytes().hex().encode() + b"> "


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    authority()
    (OUT / "ca.der").write_bytes((WORK / "ca.der").read_bytes())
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

    certificate("middle", "/O=Example Trust/CN=Example Issuing CA", usage="keyCertSign",
                extra="basicConstraints=critical,CA:TRUE,pathlen:0\n")
    certificate("cy", "/O=Example Corp/CN=Cy Test", issuer="middle")
    (OUT / "chain.pdf").write_bytes(sign(document(), "cy", "Signature1", above=("middle",)))
    # Ada's certificate is not an authority, so what it issues is worth nothing.
    certificate("mallory", "/O=Example Corp/CN=Mallory Test", issuer="ada")
    (OUT / "forged-chain.pdf").write_bytes(sign(document(), "mallory", "Signature1", above=("ada",)))
    expired = ("-not_before", "20250101000000Z", "-not_after", "20260601000000Z")
    certificate("old", "/O=Example Corp/CN=Old Test", dates=expired)
    (OUT / "expired.pdf").write_bytes(sign(document(), "old", "Signature1"))
    # The stamp, of March 2026, is from before it expired.
    (OUT / "expired-timestamped.pdf").write_bytes(
        sign(document(), "old", "Signature1", timestamper=stamper()))
    (OUT / "pss.pdf").write_bytes(sign(document(), "ada", "Signature1", pss=True,
                                       md_algorithm="sha384"))
    writer = IncrementalPdfFileWriter(io.BytesIO(document()))
    stamped = signers.PdfTimeStamper(stamper()).timestamp_pdf(writer, "sha256")
    (OUT / "document-timestamp.pdf").write_bytes(stamped.getvalue())
    (OUT / "pkcs7-sha1.pdf").write_bytes(by_hand("ada", b"adbe.pkcs7.sha1"))
    (OUT / "x509-rsa-sha1.pdf").write_bytes(by_hand("ada", b"adbe.x509.rsa_sha1"))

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
