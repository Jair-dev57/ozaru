# Read and verify signatures

`ozaru.signatures` tells who signed a PDF, when, and whether it changed
afterwards:

```python
import ozaru

for signature in ozaru.signatures("contract.pdf"):
    print(signature.signer, signature.date)
    if not signature.covers_whole_file:
        print("The file changed after this signature.")
```

!!! warning "Reading is not verifying"
    `signatures` gives what the file says: anyone can write a signature with any
    name. To accept a document, [verify its signatures](#verify-them).

A PDF with several signatures gives them in the order they were made. A field
still waiting to be signed isn't listed; see it with `form_fields`.

## What a signature says

| Attribute | What it is |
|---|---|
| `signer` | The name in the certificate, or else the one the signing program wrote. |
| `date` | When the signer's computer says it was signed. A computer's clock can be wrong. |
| `reason`, `location`, `contact` | What the signer wrote, if anything. |
| `timestamped`, `timestamp` | Whether a time stamping authority saw it, and when. |
| `certification` | For the author's certification, what may still change: `no_changes`, `forms` (filling and signing) or `annotations`. |
| `covers_whole_file` | `False` if the file has changes made after signing, which may be another signature. |
| `only_validation_after` | `True` if what was added after signing, if anything, is only validation data and document time stamps. |
| `certificate`, `certificates` | The signer's certificate, and all the ones that come with the signature. |

```python
import ozaru

signature = ozaru.signatures("contract.pdf")[0]
certificate = signature.certificate
if certificate:
    print(certificate.name, "issued by", certificate.issuer_name)
    print("valid from", certificate.not_before, "to", certificate.not_after)
```

From the command line:

```console
$ ozaru signatures contract.pdf
Signature1	Ada Peña	2026-03-04T10:06:07-05:00	covers the whole file
```

## Verify them

`ozaru.verify_signatures` checks the mathematics and the certificates. You say
which authorities you trust, with their certificates in PEM or DER:

```python
import ozaru

for check in ozaru.verify_signatures("contract.pdf", trusted=["root.pem"]):
    print(check.signature.signer, check.ok)
    for problem in check.problems:
        print(" ", problem)
```

| Attribute | True when |
|---|---|
| `intact` | What was signed hasn't changed, and the holder of the certificate's key signed it. |
| `trusted` | The certificate leads to one in `trusted`, and every certificate on the way is valid. |
| `covers_whole_file` | Nothing was added to the file after signing. |
| `changed_after` | Something was added after signing that isn't validation data or a document time stamp. |
| `ok` | Intact, trusted and not `changed_after`; with `revocation`, also `revocation_checked`. |
| `timestamp_trusted` | The time stamp is correct and from an authority you trust. |
| `revocation_checked` | With `revocation=True`, every certificate on the way was found not revoked. |
| `revoked` | A certificate on the way was revoked. The signature isn't `trusted` then. |

ozaru brings **no list of authorities**: without `trusted`, no signature is
trusted. Get the root certificate from whoever you expect to sign, or from your
country's or organization's list of certification authorities. You can also trust
a person's own certificate directly.

Certificates are checked at the time of a trusted time stamp, or else **now**: a
signature without a stamp stops being trusted when its certificate expires.

### Revocation

An authority can revoke a certificate, for instance because its key was stolen.
By default this isn't checked. With `revocation=True` it is, with the answers of
the authorities' servers that the file keeps (see
[LTV](sign.md#valid-for-years-ltv)); with `online=True` too, ozaru asks the servers
that the certificates name for what the file lacks:

```python
import ozaru

for check in ozaru.verify_signatures("contract.pdf", trusted="root.pem", revocation=True, online=True):
    print(check.signature.signer, check.ok, check.revoked)
```

When it was asked for, a signature whose revocation couldn't be checked isn't
`ok`, and `problems` says why.

Adding validation data (DSS) may also update the modification date. A reference to the same
information dictionary in a cross-reference stream has the same effect as in a traditional
trailer. For such a validation-only update, `covers_whole_file` is false, `only_validation_after`
is true and `changed_after` is false. A title change still counts as a document change.
A self-signed test certificate still needs explicit trust for `ok` to be true.

!!! warning "What changed after signing"
    `changed_after` tells validation data and document time stamps, which change
    nothing that was signed, from every other change, but doesn't say whether
    another change is harmless. In a file signed several times, the earlier
    signatures don't cover the later ones, so their `ok` is `False`.

ozaru checks RSA (PKCS #1 v1.5 and PSS, 1024 to 8192 bits) and ECDSA on P-256,
P-384 and P-521, with SHA-1 and SHA-2. Other kinds are reported as problems.

```console
$ ozaru verify contract.pdf --trust root.pem --revocation
Signature1	Ada Peña	intact, trusted, covers the whole file, not revoked
```

`--online` also asks the servers.

The command ends with status 1 unless every signature is `ok`.

## Keep signatures valid

Most of what ozaru saves writes the whole file again, which breaks its
signatures. `rotate`, `set_metadata` and `fill_form` take `incremental=True`, which adds the
change at the end and keeps what was signed byte for byte.

To sign a PDF yourself, see [Sign a PDF](sign.md).

Next: [sign a PDF](sign.md).
