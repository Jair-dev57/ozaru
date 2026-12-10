"""Makes the key files of tests/files/signatures/keys, with OpenSSL.

    python keys.py ../files/signatures/keys

Needs the `openssl` command, 3.4 or later. The keys are for the tests only:
anyone can read them, so nothing they sign means anything. The password of
every protected file is `clave-secreta`. ca.pem is the authority to trust.

The signers' certificates say where to ask whether they were revoked, at
127.0.0.1:47321, where the Python tests serve the answers made here: ca.crl
and the OCSP responses *.ocsp, valid for ten years, signed by ocsp.pem. The
certificate of revoked.p12 is revoked in both. tsa.pem and tsa.key stamp time.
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
    run = subprocess.run(["openssl", *args], capture_output=True, cwd=WORK)
    if run.returncode:
        raise SystemExit(f"openssl {' '.join(args)}\n{run.stderr.decode()}")


def keep(name, as_name=None):
    shutil.copy(WORK / name, OUT / (as_name or name))


openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key", "-out", "ca.pem",
        *VALID, "-subj", "/C=CO/O=Example Trust/CN=Example Signing CA",
        "-addext", "keyUsage=critical,keyCertSign,cRLSign")
keep("ca.pem")

SERVER = "http://127.0.0.1:47321"
SIGNER_EXTENSIONS = (
    "keyUsage=critical,digitalSignature,nonRepudiation\n"
    f"authorityInfoAccess=OCSP;URI:{SERVER}/ocsp\n"
    f"crlDistributionPoints=URI:{SERVER}/ca.crl\n"
)

for serial, (name, key) in enumerate([("rsa", "rsa:2048"), ("p256", "ec:-pkeyopt ec_paramgen_curve:P-256"),
                  ("p384", "ec"), ("p521", "ec"), ("rsa4096", "rsa:4096"), ("revoked", "rsa:2048"),
                  ("tsa", "rsa:2048"), ("ocsp", "rsa:2048")], 0x5150):
    if name in ("p384", "p521"):
        curve = {"p384": "secp384r1", "p521": "secp521r1"}[name]
        openssl("ecparam", "-name", curve, "-genkey", "-noout", "-out", f"{name}.sec1")
        openssl("pkcs8", "-topk8", "-nocrypt", "-in", f"{name}.sec1", "-out", f"{name}.key")
        new_key = ["-key", f"{name}.key"]
    elif name == "p256":
        new_key = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-keyout", f"{name}.key"]
    else:
        new_key = ["-newkey", key, "-keyout", f"{name}.key"]
    title = {"tsa": "Example Time Stamps", "ocsp": "Example OCSP Responder"}.get(name, f"Example Signer {name.upper()}")
    openssl("req", "-new", *new_key, "-nodes", "-out", f"{name}.csr",
            "-subj", f"/C=CO/O=Example Office/CN={title}")
    (WORK / "signer.ext").write_text({
        "tsa": "keyUsage=critical,digitalSignature\nextendedKeyUsage=critical,timeStamping\n",
        "ocsp": "keyUsage=critical,digitalSignature\nextendedKeyUsage=OCSPSigning\n",
    }.get(name, SIGNER_EXTENSIONS))
    openssl("x509", "-req", "-in", f"{name}.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-set_serial", str(serial), *VALID, "-extfile", "signer.ext", "-out", f"{name}.pem")

# PKCS #12, as programs write it today and as old ones did.
p12 = ("pkcs12", "-export", "-certfile", "ca.pem", "-passout", PASSWORD)
openssl(*p12, "-inkey", "rsa.key", "-in", "rsa.pem", "-out", "rsa.p12")
openssl(*p12, "-inkey", "rsa.key", "-in", "rsa.pem", "-legacy", "-out", "rsa-legacy.p12")
openssl(*p12, "-inkey", "revoked.key", "-in", "revoked.pem", "-out", "revoked.p12")
openssl(*p12, "-inkey", "p256.key", "-in", "p256.pem", "-out", "p256.p12")
openssl(*p12, "-inkey", "p384.key", "-in", "p384.pem", "-keypbe", "PBE-SHA1-3DES",
        "-certpbe", "PBE-SHA1-3DES", "-macalg", "sha1", "-out", "p384-3des.p12")
openssl(*p12, "-inkey", "p521.key", "-in", "p521.pem", "-pbmac1_pbkdf2", "-out", "p521-pbmac1.p12")
openssl("pkcs12", "-export", "-inkey", "rsa.key", "-in", "rsa.pem", "-passout", "pass:",
        "-out", "rsa-no-password.p12")
for name in ("revoked.p12", "rsa.p12", "rsa-legacy.p12", "p256.p12", "p384-3des.p12", "p521-pbmac1.p12",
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

# Revocation: OpenSSL's list of what the authority issued, a CRL and OCSP
# responses. The serial numbers are those given above.
issued = []
for serial, name in enumerate(["rsa", "p256", "p384", "p521", "rsa4096", "revoked", "tsa", "ocsp"], 0x5150):
    subject = f"/C=CO/O=Example Office/CN=Example Signer {name.upper()}"
    if name == "revoked":
        issued.append(f"R\t350101000000Z\t260101000000Z,keyCompromise\t{serial:X}\tunknown\t{subject}")
    else:
        issued.append(f"V\t350101000000Z\t\t{serial:X}\tunknown\t{subject}")
(WORK / "index.txt").write_text("\n".join(issued) + "\n")
(WORK / "crlnumber").write_text("01\n")
(WORK / "ca.cnf").write_text(
    "[ca]\ndefault_ca = here\n[here]\ndatabase = index.txt\ncrlnumber = crlnumber\n"
    "default_md = sha256\ndefault_crl_days = 3650\n"
)
openssl("ca", "-gencrl", "-config", "ca.cnf", "-keyfile", "ca.key", "-cert", "ca.pem", "-out", "ca-crl.pem")
openssl("crl", "-in", "ca-crl.pem", "-outform", "DER", "-out", "ca.crl")
for name in ("rsa", "revoked"):
    openssl("ocsp", "-index", "index.txt", "-CA", "ca.pem", "-rsigner", "ocsp.pem", "-rkey", "ocsp.key",
            "-issuer", "ca.pem", "-cert", f"{name}.pem", "-ndays", "3650", "-respout", f"{name}.ocsp")
openssl("ocsp", "-issuer", "ca.pem", "-cert", "rsa.pem", "-no_nonce", "-reqout", "rsa.ocsp-request")
for name in ("rsa.ocsp-request", "ca.crl", "rsa.ocsp", "revoked.ocsp", "tsa.pem", "tsa.key", "ocsp.pem", "revoked.pem"):
    keep(name)
