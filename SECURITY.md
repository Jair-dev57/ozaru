# Security policy

ozaru reads files that come from anywhere, so a PDF that crashes it, makes it
take too long or fills the memory is a security problem, and so is a PDF it
draws or decrypts wrongly.

## Reporting a vulnerability

Please **don't open a public issue**. Use GitHub's private reporting:
<https://github.com/Jair-dev57/ozaru/security/advisories/new>.

Say which version of ozaru you use (`pip show ozaru` or `uv pip show ozaru`)
and, if you can, attach the PDF or a script that reproduces it. You will get an
answer within a few days, and the fix comes with a new release and a note in the
[changelog](docs/changelog.md).

## Supported versions

Only the latest release gets fixes: ozaru is in `0.x`, and the API still changes.

## How the engine defends itself

OZARU ENGINE is written in Rust with `#![forbid(unsafe_code)]`, applies limits
to depth, lengths, decoded sizes, pixels and the work of each page, and is
fuzzed in CI with one target for each part (parsers, filters, fonts, drawing,
forms, encryption). See [crates/engine/README.md](crates/engine/README.md).

## Reading files from strangers

What ozaru does with a hostile PDF, from 0.15.0:

- **Nothing is downloaded** unless you call `ozaru.fetch`. A string is the path
  of a file, so passing on what a user typed doesn't make ozaru request an
  address. (It does read that path: don't pass a user's string as one.)
- **Memory**: an image has at most 150 million pixels, a stream decodes to at
  most 256 MiB, and data made to grow has a budget of 1 GiB for each document.
- **Time**: `ozaru.set_limits(timeout=...)` stops a call with `TimeoutError`.
- **Files**: what ozaru writes is named by you, never by the PDF.
  `Attachment.name` and `filename` come from the PDF; save with `safe_name`.

A server would set stricter limits than the defaults:

```python
ozaru.set_limits(timeout=10, max_image_pixels=30_000_000,
                 max_stream_bytes=64 << 20, max_expansion=256 << 20, max_pages=2000)
```

What it **doesn't** do, and you have to:

- **Cap the memory of the process.** The limits are on each piece: a file within
  all of them can still take about a gigabyte with the defaults. Use a
  container's limit or `ulimit`, and don't read files in the process that must
  stay up.
- **Stop in the middle of a step.** The time is looked at between steps, so one
  large stream or image is decoded to its end, a few seconds at worst.
- **Run in a sandbox.** For files of unknown origin, a separate process with no
  network and no secrets is still the right place.
- **Make the text safe to show.** Text, names, links and metadata come from the
  PDF: escape them in HTML, a terminal, a query or a prompt.
- **Check where `fetch` goes.** It requests the address it is given, also one in
  your network.
