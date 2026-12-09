"""Makes signatures with the `cryptography` package (OpenSSL), for the tests of
the engine's own checking of them.

    python vectors.py ../files/signatures/vectors.txt [how many of each]

One case a line, in hexadecimal:
    rsa  <hash> <modulus> <exponent> <message> <signature>
    pss  <hash> <modulus> <exponent> <message> <signature> <salt length>
    ecdsa <hash> <curve> <point> <message> <r> <s>
"""

import os
import sys

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec, padding, rsa, utils

HASHES = {"sha1": hashes.SHA1, "sha256": hashes.SHA256, "sha384": hashes.SHA384, "sha512": hashes.SHA512}
CURVES = {"p256": ec.SECP256R1, "p384": ec.SECP384R1, "p521": ec.SECP521R1}


def number(value):
    return value.to_bytes((value.bit_length() + 7) // 8, "big").hex()


def main():
    count = int(sys.argv[2]) if len(sys.argv) > 2 else 2
    lines = []
    for bits, exponent in ((1024, 3), (2048, 65537), (2050, 65537), (3072, 65537), (4096, 65537)):
        key = rsa.generate_private_key(public_exponent=exponent, key_size=bits)
        public = key.public_key().public_numbers()
        for name, algorithm in HASHES.items():
            for i in range(count):
                message = os.urandom(i % 200 + 1)
                signature = key.sign(message, padding.PKCS1v15(), algorithm())
                lines.append(f"rsa {name} {number(public.n)} {number(public.e)} {message.hex()} {signature.hex()}")
                salt = (0, algorithm().digest_size, 20)[i % 3]
                if bits // 8 < algorithm().digest_size + salt + 2:
                    continue
                pss = padding.PSS(mgf=padding.MGF1(algorithm()), salt_length=salt)
                signature = key.sign(message, pss, algorithm())
                lines.append(f"pss {name} {number(public.n)} {number(public.e)} {message.hex()} {signature.hex()} {salt}")
    for curve_name, curve in CURVES.items():
        for name, algorithm in HASHES.items():
            for i in range(count):
                key = ec.generate_private_key(curve())
                point = key.public_key().public_bytes(
                    serialization.Encoding.X962, serialization.PublicFormat.UncompressedPoint
                )
                message = os.urandom(i % 200 + 1)
                r, s = utils.decode_dss_signature(key.sign(message, ec.ECDSA(algorithm())))
                lines.append(f"ecdsa {name} {curve_name} {point.hex()} {message.hex()} {number(r)} {number(s)}")
    with open(sys.argv[1], "w") as out:
        out.write("\n".join(lines) + "\n")
    print(len(lines), "cases")


main()
