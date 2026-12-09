"""Makes the key files of tests/files/signatures/keys, with OpenSSL.

    python keys.py ../files/signatures/keys

Needs the `openssl` command, 3.4 or later. The keys are for the tests only:
anyone can read them, so nothing they sign means anything. The password of
every protected file is `clave-secreta`. ca.pem is the authority to trust.
"""

import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

OUT = Path(sys.argv[1])
WORK = Path(tempfile.mkdtemp())
PASSWORD = "pass:clave-secreta"
VALID = ("-not_before", "20250101000000Z", "-not_after", "20350101000000Z")


def openssl(*args):
    subprocess.run(["openssl", *args], check=True, capture_output=True, cwd=WORK)


def keep(name, as_name=None):
    shutil.copy(WORK / name, OUT / (as_name or name))


openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key", "-out", "ca.pem",
        *VALID, "-subj", "/C=CO/O=Example Trust/CN=Example Signing CA",
        "-addext", "keyUsage=critical,keyCertSign,cRLSign")
keep("ca.pem")

for serial, (name, key) in enumerate([("rsa", "rsa:2048"), ("p256", "ec:-pkeyopt ec_paramgen_curve:P-256"),
                  ("p384", "ec"), ("p521", "ec"), ("rsa4096", "rsa:4096")], 0x5150):
    if name in ("p384", "p521"):
        curve = {"p384": "secp384r1", "p521": "secp521r1"}[name]
        openssl("ecparam", "-name", curve, "-genkey", "-noout", "-out", f"{name}.sec1")
        openssl("pkcs8", "-topk8", "-nocrypt", "-in", f"{name}.sec1", "-out", f"{name}.key")
        new_key = ["-key", f"{name}.key"]
    elif name == "p256":
        new_key = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-keyout", f"{name}.key"]
    else:
        new_key = ["-newkey", key, "-keyout", f"{name}.key"]
    openssl("req", "-new", *new_key, "-nodes", "-out", f"{name}.csr",
            "-subj", f"/C=CO/O=Example Office/CN=Example Signer {name.upper()}")
    (WORK / "signer.ext").write_text("keyUsage=critical,digitalSignature,nonRepudiation\n")
    openssl("x509", "-req", "-in", f"{name}.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-set_serial", str(serial), *VALID, "-extfile", "signer.ext", "-out", f"{name}.pem")

# PKCS #12, as programs write it today and as old ones did.
p12 = ("pkcs12", "-export", "-certfile", "ca.pem", "-passout", PASSWORD)
openssl(*p12, "-inkey", "rsa.key", "-in", "rsa.pem", "-out", "rsa.p12")
openssl(*p12, "-inkey", "rsa.key", "-in", "rsa.pem", "-legacy", "-out", "rsa-legacy.p12")
openssl(*p12, "-inkey", "p256.key", "-in", "p256.pem", "-out", "p256.p12")
openssl(*p12, "-inkey", "p384.key", "-in", "p384.pem", "-keypbe", "PBE-SHA1-3DES",
        "-certpbe", "PBE-SHA1-3DES", "-macalg", "sha1", "-out", "p384-3des.p12")
openssl(*p12, "-inkey", "p521.key", "-in", "p521.pem", "-pbmac1_pbkdf2", "-out", "p521-pbmac1.p12")
openssl("pkcs12", "-export", "-inkey", "rsa.key", "-in", "rsa.pem", "-passout", "pass:",
        "-out", "rsa-no-password.p12")
for name in ("rsa.p12", "rsa-legacy.p12", "p256.p12", "p384-3des.p12", "p521-pbmac1.p12",
             "rsa-no-password.p12"):
    keep(name, name.replace(".p12", ".pfx") if name == "p256.p12" else name)

# PEM and DER, plain and encrypted.
openssl("pkcs8", "-topk8", "-in", "rsa.key", "-passout", PASSWORD, "-out", "rsa-pkcs8-aes.pem")
openssl("pkcs8", "-topk8", "-in", "p256.key", "-passout", PASSWORD, "-v2", "des3",
        "-out", "p256-pkcs8-3des.pem")
openssl("pkey", "-in", "rsa.key", "-traditional", "-out", "rsa-pkcs1.pem")
openssl("rsa", "-in", "rsa.key", "-traditional", "-aes256", "-passout", PASSWORD,
        "-out", "rsa-pkcs1-aes.pem")
openssl("ec", "-in", "p256.key", "-out", "p256-sec1.pem")
openssl("ec", "-in", "p256.key", "-des3", "-passout", PASSWORD, "-out", "p256-sec1-3des.pem")
openssl("pkey", "-in", "rsa4096.key", "-outform", "DER", "-out", "rsa4096-pkcs8.der")
openssl("x509", "-in", "rsa4096.pem", "-outform", "DER", "-out", "rsa4096.der")
(WORK / "p384-with-chain.pem").write_text(
    (WORK / "p384.key").read_text() + (WORK / "p384.pem").read_text() + (WORK / "ca.pem").read_text()
)
for name in ("rsa-pkcs8-aes.pem", "p256-pkcs8-3des.pem", "rsa-pkcs1.pem", "rsa-pkcs1-aes.pem",
             "p256-sec1.pem", "p256-sec1-3des.pem", "rsa4096-pkcs8.der", "rsa4096.der",
             "p384-with-chain.pem", "rsa.pem", "p256.pem"):
    keep(name)
