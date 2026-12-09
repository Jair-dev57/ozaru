# Sign a PDF

`ozaru.sign` signs a PDF with your certificate, the way Adobe Acrobat and other
readers check it:

```python
import ozaru

ozaru.sign(
    "contract.pdf",
    "signed.pdf",
    key="me.p12",
    key_password="my password",
    reason="I agree",
    location="Bogotá",
)
```

The signature is added at the end of the file: the original bytes, and any
signature they already have, stay as they were.

## Your key and certificate

`key` is the file that your certification authority, your company or your
country's digital ID gave you, as a path or as `bytes`:

| File | What it is |
|---|---|
| `.p12` or `.pfx` | The key and its certificates in one file, protected by a password. Old files with Triple DES and RC2 open too. |
| `.pem` or `.der` | The key alone (PKCS #8, PKCS #1 or SEC 1), with a password or not. A PEM file may also hold the certificates. |

If the key file doesn't have the certificate, pass it with `certificate`, and the
certificates between it and the authority with `chain`, as paths or `bytes`, in
PEM or DER. RSA keys and ECDSA keys on P-256, P-384 and P-521 can sign.

!!! tip "The password"
    Don't write the password in your code. Read it from an environment variable
    or ask for it with `getpass`. From the command line, `ozaru sign` asks for it.

## A signature that shows

Without `rect`, the signature is invisible: readers list it in their signature
panel. With `rect`, a box on `page` (counted from 1) shows who signed, when, and
the reason and location:

```python
import ozaru

ozaru.sign(
    "contract.pdf",
    "signed.pdf",
    key="me.p12",
    key_password="my password",
    page=2,
    rect=(350, 700, 560, 760),
    text="Signed by Ada Peña\nLegal department",
)
```

The box is `(x0, y0, x1, y1)` in points from the top left corner of the page, as
with [form fields](create-and-flatten-forms.md). `text` replaces what the box
says.

A document that leaves a place to sign, an empty signature field, is signed there
with `field="its name"`. You can add such places with
[`SignatureField`](create-and-flatten-forms.md).

## Certify a document

The author can certify a document, saying what others may still do with it:

```python
import ozaru

ozaru.sign("form.pdf", "certified.pdf", key="author.p12", key_password="...",
           certify="forms")
```

| `certify` | What may change afterwards |
|---|---|
| `"no_changes"` | Nothing: not even another signature. |
| `"forms"` | Filling in the form, and signing. |
| `"annotations"` | That, and adding comments. |

Only the first signature can certify. After a certification, a new signature
must go in an empty signature field, or be invisible: a new box would change the
page, which readers take for a change the certification doesn't allow. So leave
empty fields for the people who sign after the author.

## PAdES

With `pades=True` the signature is a PAdES signature (`ETSI.CAdES.detached`), the
format that the European rules for electronic signatures (eIDAS) and many
governments ask for. It is a "baseline B" signature: time stamps, which make
"baseline T", come in a later version.

## A key you can't copy

A key on a hardware token, a smart card or a cloud key service never leaves it.
Pass a function as `signer` instead of `key`: ozaru gives it the bytes to sign,
and it returns their signature, made with the `hash` you chose (SHA-256 by
default). RSA signatures are PKCS #1 v1.5, and ECDSA signatures are in DER:

```python
import ozaru
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import padding


def sign_with_token(data: bytes) -> bytes:
    # Here the token or the service signs: this example uses a key in memory.
    return key.sign(data, padding.PKCS1v15(), hashes.SHA256())


ozaru.sign("contract.pdf", "signed.pdf", signer=sign_with_token,
           certificate="me.pem", chain=["authority.pem"])
```

If the function raises an exception, `sign` raises it, and nothing is written.

!!! warning "Where ozaru's own signing is safe"
    With `key`, ozaru signs with its own code, which hides its work from timing
    with random numbers but isn't hardened as libraries made only for keys are.
    That is fine on your computer. A server that signs for others with a valuable
    key should keep it in a token or a key service, and use `signer`.

## From the command line

```console
$ ozaru sign contract.pdf -o signed.pdf --key me.p12 --reason "I agree"
Password of the key:
signed.pdf
```

The password can also come in the `OZARU_KEY_PASSWORD` environment variable.
`--rect X0 Y0 X1 Y1` and `--page` make it show, `--field` signs an empty field,
`--certify` and `--pades` work as above.

## Check the result

```python
import ozaru

for check in ozaru.verify_signatures("signed.pdf", trusted="authority.pem"):
    print(check.signature.signer, check.ok)
```

See [Read and verify signatures](read-signatures.md). ozaru's signatures are
checked in its tests by pyHanko, OpenSSL and Poppler, besides ozaru itself.

Next: [read and verify signatures](read-signatures.md).
