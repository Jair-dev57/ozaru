# Read digital signatures

`ozaru.signatures` tells who signed a PDF, when, and whether it changed
afterwards:

```python
import ozaru

for signature in ozaru.signatures("contract.pdf"):
    print(signature.signer, signature.date)
    if not signature.covers_whole_file:
        print("The file changed after this signature.")
```

!!! warning "Nothing is verified yet"
    ozaru reads what the file says. It doesn't check that the signature matches
    the file, nor that the certificate is trustworthy: anyone can make a
    certificate with any name. Don't rely on this to accept a document.
    Verifying signatures comes in a later version.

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

## Keep signatures valid

Most of what ozaru saves writes the whole file again, which breaks its
signatures. `rotate`, `set_metadata` and `fill_form` take `incremental=True`, which adds the
change at the end and keeps what was signed byte for byte.

Next: [read page by page](read-page-by-page.md).
