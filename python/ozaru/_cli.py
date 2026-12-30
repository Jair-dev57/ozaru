"""The `ozaru` command: the functions of the library from the terminal.

    uvx ozaru text report.pdf
    uvx ozaru info https://example.com/report.pdf
    cat report.pdf | uvx ozaru words -
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from datetime import datetime
from pathlib import Path
from typing import TYPE_CHECKING, Any, Iterator, Sequence

from . import ozaru as _native
from ._redact import redact_sensitive, redact_text
from ._fetch import fetch
from ._annotate import Link, Note, delete_annotations, highlight

if TYPE_CHECKING:
    from ._conformance import ConformanceReport


def _source(text: str) -> Any:
    """The PDF a command line argument names: a path, a URL, or `-` for stdin."""
    if text == "-":
        return sys.stdin.buffer.read()
    # Typed on the command line, a URL is asked for: this downloads it.
    if text.lower().startswith(("http://", "https://")):
        return fetch(text)
    return text


def _pages(spec: str) -> list[int]:
    """Page numbers from `1,3-5`, counted from 1."""
    pages: list[int] = []
    for part in spec.split(","):
        first, dash, last = part.strip().partition("-")
        try:
            low = int(first)
            high = int(last) if dash else low
        except ValueError:
            raise argparse.ArgumentTypeError(f"not a list of pages: {spec!r}") from None
        if low < 1 or high < low:
            raise argparse.ArgumentTypeError(f"not a list of pages: {spec!r}")
        pages.extend(range(low, high + 1))
    return pages


def _json_default(value: object) -> object:
    if isinstance(value, datetime):
        return value.isoformat()
    if isinstance(value, bytes):
        return None
    fields = getattr(value, "fields", None)
    if callable(fields):
        return {name: field for name, field in fields()}
    raise TypeError(f"{type(value).__name__} is not JSON serializable")


def _print_json(value: object) -> None:
    print(json.dumps(value, indent=2, ensure_ascii=False, default=_json_default))


def _record(item: object, names: Sequence[str]) -> dict[str, object]:
    return {name: getattr(item, name) for name in names}


WORD = ("page", "block", "line", "text", "x0", "y0", "x1", "y1")
BLOCK = ("page", "number", "text", "x0", "y0", "x1", "y1")
IMAGE = ("page", "number", "x0", "y0", "x1", "y1", "width", "height", "format")
TEXT_LINE = ("page", "block", "font", "size", "bold", "italic", "text", "x0", "y0", "x1", "y1")
HEADING = ("page", "level", "size", "text", "x0", "y0", "x1", "y1")
REGION = ("page", "kind", "level", "text", "x0", "y0", "x1", "y1")
SPAN = ("page", "block", "line", "font", "size", "bold", "italic", "text", "x0", "y0", "x1", "y1")
ANNOTATION = ("page", "subtype", "rect", "contents", "name", "author", "uri", "target_page")
FIELD = ("name", "kind", "value", "default_value", "read_only", "required", "page", "rect")


def _text(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    if args.pages:
        pages = [pdf[number - 1].text for number in args.pages]
        sys.stdout.write("\x0c".join(pages))
    else:
        sys.stdout.write(pdf.text)
    sys.stdout.write("\n")


def _count(args: argparse.Namespace) -> None:
    print(_native.page_count(_source(args.file), password=args.password))


def _info(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    metadata = pdf.metadata
    _print_json(
        {
            "pages": len(pdf),
            "permissions": pdf.permissions,
            "metadata": {
                name: getattr(metadata, name)
                for name in (
                    "title",
                    "author",
                    "subject",
                    "keywords",
                    "creator",
                    "producer",
                    "creation_date",
                    "modification_date",
                )
            },
            "page_sizes": [
                {"number": p.number, "width": p.width, "height": p.height, "rotation": p.rotation}
                for p in pdf.page_info
            ],
        }
    )


def _listing(names: Sequence[str], getter: str):  # noqa: ANN202
    def run(args: argparse.Namespace) -> None:
        pdf = _native.open(_source(args.file), password=args.password)
        items = getattr(pdf, getter)
        if args.json:
            _print_json([_record(item, names) for item in items])
            return
        for item in items:
            row = [str(getattr(item, name)).replace("\t", " ").replace("\n", " ") for name in names]
            print("\t".join(row))

    return run


def _bookmarks(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    items = pdf.bookmarks
    if args.json:
        _print_json([_record(item, ("title", "level", "page", "uri", "open")) for item in items])
        return
    for item in items:
        where = f"page {item.page}" if item.page else item.uri or ""
        print(f"{'  ' * (item.level - 1)}{item.title}\t{where}".rstrip())


def _labels(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    for page, label in enumerate(pdf.page_labels, start=1):
        print(f"{page}\t{label}")


def _layers(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    if args.show or args.hide:
        if not args.output:
            raise SystemExit("ozaru: --show and --hide need -o OUT")
        pdf.set_layers(args.output, show=args.show or None, hide=args.hide or None)
        print(args.output)
        return
    found = pdf.layers
    if args.json:
        _print_json([_record(layer, ("name", "visible", "locked", "intents")) for layer in found])
    elif not found:
        print("No layers.")
    else:
        for layer in found:
            print(f"{'shown' if layer.visible else 'hidden'}\t{_printable(layer.name)}")


TAG = ("kind", "tag", "title", "alt", "language", "actual_text", "expansion", "pages", "text")


def _tag_record(tag: "_native.Tag") -> dict[str, object]:
    return {**_record(tag, TAG), "children": [_tag_record(child) for child in tag.children]}


def _walk_tags(roots: "list[_native.Tag]") -> "Iterator[tuple[_native.Tag, int]]":
    """Every tag under `roots`, with its depth, in reading order; iterative, so a
    deep tree can't overflow Python's stack."""
    pending = [(root, 0) for root in reversed(roots)]
    while pending:
        tag, depth = pending.pop()
        yield tag, depth
        pending.extend((child, depth + 1) for child in reversed(tag.children))


def _tags(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    roots = pdf.tags
    if args.alt or args.language:
        if not args.output:
            raise SystemExit("ozaru: --alt and --language need -o OUT")
        figures = [tag for tag, _ in _walk_tags(roots) if tag.kind == "Figure"]
        changes = {}
        for given in args.alt or []:
            number, _, text = given.partition("=")
            if not number.isdigit() or not 1 <= int(number) <= len(figures):
                raise SystemExit(f"ozaru: --alt {given!r}: give N=TEXT, N a figure from 1 to {len(figures)}")
            changes[figures[int(number) - 1]] = {"alt": text}
        pdf.set_tags(args.output, changes, language=args.language)
        print(args.output)
        return
    if args.json:
        _print_json([_tag_record(root) for root in roots])
        return
    if not roots:
        print("No tags.")
        return
    figures = 0
    for tag, depth in _walk_tags(roots):
        name = tag.kind if tag.kind == tag.tag else f"{tag.kind} ({tag.tag})"
        if tag.kind == "Figure":
            # Numbered, for --alt.
            figures += 1
            name += f" #{figures}"
        # Text only on the leaves: a parent's is its children's.
        line = "" if tag.children else " ".join(tag.text.split())
        if len(line) > 60:
            line = line[:57] + "..."
        if tag.alt is not None:
            line = f"[alt: {tag.alt}] {line}".rstrip()
        print(f"{'  ' * depth}{_printable(name)}\t{_printable(line)}".rstrip())


def _signatures(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    found = pdf.signatures
    if args.json:
        names = ("field", "page", "signer", "reason", "location", "contact", "date", "timestamped",
                 "timestamp", "certification", "covers_whole_file", "format", "digest")
        _print_json(
            [
                {
                    **_record(signature, names),
                    "issuer": signature.certificate and signature.certificate.issuer_name,
                }
                for signature in found
            ]
        )
        return
    if not found:
        print("No signatures.")
        return
    for signature in found:
        parts = [
            _printable(signature.field),
            _printable(signature.signer or "unknown signer"),
            signature.date.isoformat() if signature.date else "",
            "covers the whole file" if signature.covers_whole_file else "the file changed after signing",
        ]
        print("\t".join(parts))
    print("Not verified: this is what the file says.", file=sys.stderr)


def _verify(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    checks = pdf.verify_signatures(
        trusted=args.trust or None, revocation=args.revocation or args.online, online=args.online
    )
    if args.json:
        _print_json(
            [
                {
                    "field": check.signature.field,
                    "signer": check.signature.signer,
                    **_record(check, ("ok", "intact", "trusted", "covers_whole_file", "changed_after",
                                      "timestamp_trusted", "revocation_checked", "revoked", "problems")),
                }
                for check in checks
            ]
        )
    elif not checks:
        print("No signatures.")
    else:
        for check in checks:
            state = [
                "intact" if check.intact else "NOT INTACT",
                "trusted" if check.trusted else "NOT TRUSTED",
                "covers the whole file" if check.covers_whole_file
                else "only validation data added after" if not check.changed_after
                else "THE FILE CHANGED AFTER SIGNING",
            ]
            if check.revoked:
                state.append("REVOKED")
            elif check.revocation_checked:
                state.append("not revoked")
            name = check.signature.signer or "unknown signer"
            print("\t".join([_printable(check.signature.field), _printable(name), ", ".join(state)]))
            for problem in check.problems:
                print(f"\t{_printable(problem)}")
        if not (args.revocation or args.online):
            print("Revocation of certificates wasn't checked: add --revocation.", file=sys.stderr)
    # 1 unless every signature is good, as a check in a script expects.
    if not checks or not all(check.ok for check in checks):
        raise SystemExit(1)


def _attachments(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    folder = Path(args.output) if args.output else None
    if folder:
        folder.mkdir(parents=True, exist_ok=True)
    for attachment in pdf.attachments:
        if folder is None:
            print(f"{_printable(attachment.name)}\t{attachment.size if attachment.size is not None else ''}")
            continue
        if attachment.data is None:
            print(f"ozaru: {_printable(attachment.name)}: the contents can't be read", file=sys.stderr)
            continue
        path = _free_path(folder, attachment.safe_name)
        attachment.save(path)
        print(path)


def _printable(text: str) -> str:
    """`text` from a PDF without what a terminal would obey."""
    return "".join(c if c.isprintable() else "?" for c in text)


def _free_path(folder: Path, name: str) -> Path:
    """Where to save `name` in `folder` without replacing anything there, nor
    following a link: `name`, or `name-2`, `name-3`..."""
    path = folder / name
    number = 1
    while os.path.lexists(path):
        number += 1
        path = folder / f"{Path(name).stem}-{number}{Path(name).suffix}"
    return path


def _set_metadata(args: argparse.Namespace) -> None:
    values: dict[str, Any] = {}
    for name in ("title", "author", "subject", "keywords", "creator", "producer"):
        value = getattr(args, name)
        if value is not None:
            values[name] = value
    for name in args.remove:
        values[name] = None
    if not values:
        raise SystemExit("ozaru: nothing to change: give --title, --author... or --remove")
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.set_metadata(args.output, values)
    print(args.output)


def _delete_pages(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.delete_pages(args.output, args.pages)
    print(args.output)


def _crop(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.crop(args.output, tuple(args.box), pages=args.pages)
    print(args.output)


def _blank_page(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.add_blank_page(args.output, position=args.position, width=args.width, height=args.height)
    print(args.output)


def _attach(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.add_attachment(
        args.output,
        args.name or Path(args.attachment).name,
        Path(args.attachment),
        description=args.description,
    )
    print(args.output)


def _sensitive(args: argparse.Namespace) -> None:
    found = _native.find_sensitive(
        _source(args.file), patterns=args.pattern, pages=args.pages, password=args.password, hidden=not args.visible_only
    )
    if args.json:
        _print_json([{"page": m.page, "kind": m.kind, "boxes": m.boxes} for m in found])
    else:
        for match in found:
            print(f"{match.page}\t{match.kind}\t{match.boxes}")


def _search(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    found = pdf.search(args.text, case_sensitive=args.case_sensitive, pages=args.pages)
    if args.json:
        _print_json([{"page": m.page, "text": m.text, "boxes": m.boxes} for m in found])
    else:
        for match in found:
            x0, y0, x1, y1 = match.bbox
            print(f"{match.page}\t{x0:.1f}\t{y0:.1f}\t{x1:.1f}\t{y1:.1f}\t{match.text}")
    if not found:
        raise SystemExit(1)


def _tables(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    found = pdf.find_tables(strategy=args.strategy)
    if args.json:
        _print_json([{"page": t.page, "bbox": t.bbox, "ruled": t.ruled, "rows": t.rows} for t in found])
        return
    for number, table in enumerate(found, start=1):
        print(f"<!-- table {number}, page {table.page} -->")
        print(table.markdown)
        print()


def _markdown(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    text = pdf.to_markdown(page_markers=args.page_markers, strategy=args.strategy)
    sys.stdout.write(text)
    sys.stdout.write("\n")


def _watermark(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.add_watermark(
        args.output,
        args.text,
        pages=args.pages,
        font=args.font,
        size=args.size,
        color=args.color,
        opacity=args.opacity,
        rotation=args.rotation,
    )
    print(args.output)


def _highlight(args: argparse.Namespace) -> None:
    count = highlight(
        _source(args.file),
        args.output,
        args.text,
        kind=args.kind,
        case_sensitive=args.case_sensitive,
        pages=args.pages,
        color=args.color,
        opacity=args.opacity,
        note=args.note,
        author=args.author,
        password=args.password,
    )
    print(f"{args.output}: {count} marked")


def _redaction_report(args: argparse.Namespace) -> None:
    from ._redaction_report import redaction_report

    report = redaction_report(
        _source(args.file), pdf=args.pdf, json_output=args.json_output,
        patterns=args.pattern, password=args.password,
    )
    if args.pdf or args.json_output:
        print(report["status"])
    else:
        _print_json(report)
    if report["status"] != "verified":
        raise SystemExit(3 if report["status"] == "inconclusive" else 1)


def _audit_redactions(args: argparse.Namespace) -> None:
    audit = _native.audit_redactions(_source(args.file), pages=args.pages, password=args.password)
    if args.json:
        _print_json({
            "status": audit.status,
            "incomplete_pages": audit.incomplete_pages,
            "image_pages": audit.image_pages,
            "overlays": [
                {"page": o.page, "bbox": o.bbox, "glyphs": o.glyphs, "unmapped": o.unmapped, "color": o.color}
                for o in audit.overlays
            ],
        })
    else:
        print(audit.status)
        for item in audit.overlays:
            print(f"Page {item.page}: {item.glyphs} mapped, {item.unmapped} unmapped at {item.bbox}")
        if audit.incomplete_pages:
            print(f"Incomplete pages: {audit.incomplete_pages}")
        if audit.image_pages:
            print(f"Pages with images: {audit.image_pages}")
    if audit.status == "suspicious":
        raise SystemExit(1)
    if audit.status == "inconclusive":
        raise SystemExit(3)


def _verify_redaction(args: argparse.Namespace) -> None:
    from dataclasses import asdict

    from ._verify_redaction import verify_redaction

    result = verify_redaction(_source(args.file), patterns=args.pattern, password=args.password)
    if args.json:
        _print_json({"status": result.status, **asdict(result)})
    else:
        print(f"{result.status}: {len(result.findings)} findings")
        for gap in result.gaps:
            print(f"Not checked: {gap}")
    if not result.ok:
        raise SystemExit(1 if result.findings else 3)


def _redact_sensitive(args: argparse.Namespace) -> None:
    from dataclasses import asdict

    result = redact_sensitive(
        _source(args.file), args.output, patterns=args.pattern, pages=args.pages,
        fill=None if args.fill == "none" else args.fill, password=args.password,
    )
    if args.json:
        _print_json({"matches": result.matches, **asdict(result)})
    else:
        print(f"{result.matches} matches, {result.areas} areas, {result.removed.glyphs} glyphs removed")


def _redact(args: argparse.Namespace) -> None:
    count = redact_text(
        _source(args.file),
        args.output,
        args.text,
        case_sensitive=args.case_sensitive,
        pages=args.pages,
        fill=None if args.fill == "none" else args.fill,
        images=args.images,
        graphics=args.graphics,
        password=args.password,
    )
    print(f"{args.output}: {count} redacted")


def _flatten(args: argparse.Namespace) -> None:
    from . import ozaru as native

    pdf = native.open(_source(args.file), password=args.password)
    if args.annotations:
        count = pdf.flatten_annotations(args.output, pages=args.pages, subtypes=args.subtype)
    else:
        count = pdf.flatten_form(args.output, fields=args.field, pages=args.pages)
    print(f"{args.output}: {count} flattened")


def _compare(args: argparse.Namespace) -> None:
    from ._compare import compare

    if len(args.files) != 2:
        raise SystemExit("compare needs two PDFs: the old one and the new one")
    old, new = (_source(file) for file in args.files)
    result = compare(old, new, visual=args.visual, password_a=args.password, password_b=args.password)
    if args.highlight and args.report:
        result._check_outputs(args.report, f"{args.highlight}-old.pdf", f"{args.highlight}-new.pdf")
    if args.json:
        import dataclasses

        data = dataclasses.asdict(
            result, dict_factory=lambda items: {k: v for k, v in items if not k.startswith("_")}
        )
        print(json.dumps(data, ensure_ascii=False, indent=2))
    else:
        print(result.summary())
    if args.report:
        result.report(args.report, number_index=not args.no_number_index)
    if args.highlight:
        prefix = args.highlight
        result.highlight(f"{prefix}-old.pdf", f"{prefix}-new.pdf")
        if not args.json:
            print(f"{prefix}-old.pdf, {prefix}-new.pdf")
    # Like diff: 1 if they differ.
    if not result.identical:
        raise SystemExit(1)


def _sanitize(args: argparse.Namespace) -> None:
    from ._sanitize import sanitize

    report = sanitize(
        _source(args.file),
        args.output,
        metadata=not args.keep_metadata,
        keep_info=args.keep_info or (),
        scripts=not args.keep_scripts,
        attachments=not args.keep_attachments,
        bookmarks=args.bookmarks,
        comments=args.comments,
        form_values=args.form_values,
        structure=args.structure,
        everything=args.everything,
        password=args.password,
    )
    print(f"{args.output}: " + ("nothing to take out" if report.empty else "sanitized"))


def _compress(args: argparse.Namespace) -> None:
    from ._compress import compress

    report = compress(
        _source(args.file),
        args.output,
        object_streams=None if args.keep_layout else True,
        deflate=not args.no_deflate,
        merge_duplicates=not args.keep_duplicates,
        clean=not args.no_clean,
        subset_fonts=not args.no_subset,
        linearize=args.linearize,
        max_dpi=args.max_dpi,
        jpeg_quality=args.jpeg_quality,
        password=args.password,
    )
    print(
        f"{args.output}: {report.size_before:,} -> {report.size_after:,} bytes "
        f"({(1 - report.ratio) * 100:.1f} % smaller)"
    )


def _validate(args: argparse.Namespace) -> None:
    from ._validate import validate

    report = validate(_source(args.file), password=args.password)
    if args.json:
        import dataclasses

        _print_json({**dataclasses.asdict(report), "ok": report.ok})
    else:
        print(report.summary())
    # 1 if there are errors, as a check in a script expects.
    if not report.ok:
        raise SystemExit(1)


def _pdfa(args: argparse.Namespace) -> None:
    from ._conformance import check_pdfa

    _print_conformance(check_pdfa(_source(args.file), args.level, password=args.password), args.json)


def _pdfua(args: argparse.Namespace) -> None:
    from ._conformance import check_pdfua

    _print_conformance(check_pdfua(_source(args.file), password=args.password), args.json)


def _to_pdfa(args: argparse.Namespace) -> None:
    from ._conformance import convert_to_pdfa

    conversion = convert_to_pdfa(_source(args.file), args.output, args.level, password=args.password)
    if args.json:
        import dataclasses

        _print_json({**dataclasses.asdict(conversion), "compliant": conversion.compliant})
    else:
        print(args.output)
        print(conversion.summary())
    # 1 if what was written still doesn't comply.
    if not conversion.compliant:
        raise SystemExit(1)


def _print_conformance(report: ConformanceReport, as_json: bool) -> None:
    if as_json:
        import dataclasses

        _print_json({**dataclasses.asdict(report), "compliant": report.compliant})
    else:
        print(report.summary())
    # 1 if it doesn't comply, as a check in a script expects.
    if not report.compliant:
        raise SystemExit(1)


def _add_note(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.annotate(args.output, [Note(args.page, args.x, args.y, args.text, author=args.author, open=args.open)])
    print(args.output)


def _add_link(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    link = Link(
        args.page, (args.x0, args.y0, args.x1, args.y1), uri=args.uri, to_page=args.to_page, border=args.border
    )
    pdf.annotate(args.output, [link])
    print(args.output)


def _delete_annotations(args: argparse.Namespace) -> None:
    count = delete_annotations(
        _source(args.file),
        args.output,
        pages=args.pages,
        subtypes=args.subtype,
        author=args.author,
        contains=args.contains,
        password=args.password,
    )
    print(f"{args.output}: {count} removed")


def _add_image(args: argparse.Namespace) -> None:
    from ._draw import Picture

    pdf = _native.open(_source(args.file), password=args.password)
    item = Picture(
        args.page,
        args.x,
        args.y,
        args.image,
        width=args.width,
        height=args.height,
        opacity=args.opacity,
        rotation=args.rotation,
    )
    pdf.draw(args.output, [item])
    print(args.output)


def _add_text(args: argparse.Namespace) -> None:
    from ._draw import Text

    pdf = _native.open(_source(args.file), password=args.password)
    item = Text(
        args.page,
        args.x,
        args.y,
        args.text,
        font=args.font,
        size=args.size,
        color=args.color,
        opacity=args.opacity,
        rotation=args.rotation,
    )
    pdf.draw(args.output, [item])
    print(args.output)


def _images(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    folder = Path(args.output)
    folder.mkdir(parents=True, exist_ok=True)
    saved = 0
    for image in pdf.images:
        if image.data is None:
            print(f"ozaru: page {image.page}, image {image.number}: {image.missing}", file=sys.stderr)
            continue
        path = folder / f"page{image.page}-image{image.number}.{image.format}"
        image.save(path)
        print(path)
        saved += 1
    if not saved:
        print("ozaru: no images saved", file=sys.stderr)


_FORMATS = {".png": "png", ".jpg": "jpeg", ".jpeg": "jpeg", ".bmp": "bmp", ".ppm": "pnm", ".pgm": "pnm", ".pnm": "pnm", ".tif": "tiff", ".tiff": "tiff"}


def _drawing(args: argparse.Namespace) -> dict[str, Any]:
    """The arguments of drawing pages the commands share."""
    return {
        "scale": args.scale,
        "dpi": args.dpi,
        "quality": args.quality,
        "gray": args.gray,
        "alpha": args.alpha,
        "annotations": not args.no_annotations,
    }


def _render(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    # The format is the one asked for, or the one the name of the file says.
    format = args.format or _FORMATS.get(Path(args.output).suffix.lower(), "png")
    clip = tuple(args.clip) if args.clip else None
    picture = pdf.render(args.page, format=format, clip=clip, **_drawing(args))
    if args.output == "-":
        sys.stdout.buffer.write(picture)
    else:
        Path(args.output).write_bytes(picture)
        print(args.output)


def _render_pages(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    paths = pdf.render_pages(args.output, pages=args.pages, format=args.format or "png", prefix=args.prefix, **_drawing(args))
    for path in paths:
        print(path)


def _rotate(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.rotate(args.output, args.degrees, pages=args.pages)
    print(args.output)


def _extract_pages(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.extract_pages(args.output, args.pages)
    print(args.output)


def _split(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    for path in pdf.split(args.output, pages_per_file=args.pages_per_file):
        print(path)


def _merge(args: argparse.Namespace) -> None:
    _native.merge([_source(file) for file in args.files], args.output, password=args.password)
    print(args.output)


def _images_to_pdf(args: argparse.Namespace) -> None:
    size: Any = args.page_size
    if "x" in size.lower() and size.lower()[0].isdigit():
        width, _, height = size.lower().partition("x")
        size = (float(width), float(height))
    _native.images_to_pdf(
        [_source(file) for file in args.files],
        args.output,
        page_size=size,
        margin=args.margin,
        dpi=args.dpi,
        orientation=args.orientation,
    )
    print(args.output)


def _insert(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.insert_pages(args.output, _source(args.source), at=args.at, pages=args.source_pages)
    print(args.output)


def _replace(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.replace_pages(
        args.output, _source(args.source), at=args.at, count=args.count, pages=args.source_pages
    )
    print(args.output)


def _move(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.move_pages(args.output, args.pages, to=args.to)
    print(args.output)


def _encrypt(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.encrypt(
        args.output,
        user_password=args.user_password,
        owner_password=args.owner_password,
        algorithm=args.algorithm,
    )
    print(args.output)


def _sign(args: argparse.Namespace) -> None:
    import getpass
    import os

    password = args.key_password if args.key_password is not None else os.environ.get("OZARU_KEY_PASSWORD")
    options = {
        "key": args.key,
        "certificate": args.certificate,
        "chain": args.chain,
        "field": args.field,
        "page": args.page,
        "rect": tuple(args.rect) if args.rect else None,
        "reason": args.reason,
        "location": args.location,
        "contact": args.contact,
        "name": args.name,
        "certify": args.certify,
        "pades": args.pades,
        "hash": args.hash,
        "timestamp": args.timestamp,
        "ltv": args.ltv,
    }
    pdf = _native.open(_source(args.file), password=args.password)
    try:
        pdf.sign(args.output, key_password=password, **options)
    except _native.PasswordError:
        # Asked for, when it can be, rather than written where others see it.
        if password is not None or not sys.stdin.isatty():
            raise
        pdf.sign(args.output, key_password=getpass.getpass("Password of the key: "), **options)
    print(args.output)


def _timestamp(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.timestamp(args.output, args.authority, field=args.field, hash=args.hash)
    print(args.output)


def _add_validation_data(args: argparse.Namespace) -> None:
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.add_validation_data(
        args.output,
        certificates=args.certificate or None,
        ocsps=args.ocsp or None,
        crls=args.crl or None,
        online=not args.offline,
    )
    print(args.output)


def _fill(args: argparse.Namespace) -> None:
    values: dict[str, Any] = {}
    for item in args.values:
        name, equals, value = item.partition("=")
        if not equals:
            raise SystemExit(f"ozaru: {item!r} is not name=value")
        values[name] = {"true": True, "false": False}.get(value.lower(), value)
    pdf = _native.open(_source(args.file), password=args.password)
    pdf.fill_form(args.output, values)
    print(args.output)


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="ozaru",
        description="Read, edit and protect PDF files. FILE is a path, a URL, or - for stdin.",
    )
    parser.add_argument("--version", action="version", version="ozaru " + _version())
    commands = parser.add_subparsers(dest="command", required=True, metavar="command")

    def command(name: str, help: str, run, *, many: bool = False) -> argparse.ArgumentParser:  # noqa: ANN001
        sub = commands.add_parser(name, help=help, description=help)
        if many:
            sub.add_argument("files", nargs="+", metavar="FILE")
        else:
            sub.add_argument("file", metavar="FILE")
        sub.add_argument("-p", "--password", help="password of the PDF")
        sub.set_defaults(run=run)
        return sub

    sub = command("text", "print the text", _text)
    sub.add_argument("--pages", type=_pages, help="only these pages, such as 1,3-5")
    command("count", "print the number of pages", _count)
    command("info", "print the metadata and the size of each page, as JSON", _info)
    for name, help, names, getter in (
        ("words", "print every word with its box", WORD, "words"),
        ("blocks", "print every block of text with its box", BLOCK, "blocks"),
        ("lines", "print every line of text with its font and size", TEXT_LINE, "lines"),
        ("headings", "print the headings with their level", HEADING, "headings"),
        ("regions", "print the headings, paragraphs, lists, tables and images", REGION, "regions"),
        ("annotations", "print the annotations", ANNOTATION, "annotations"),
        ("fields", "print the fields of the form", FIELD, "form_fields"),
    ):
        sub = command(name, help, _listing(names, getter))
        sub.add_argument("--json", action="store_true", help="JSON instead of tab-separated")
    sub = command("sensitive", "locate sensitive text without printing its values", _sensitive)
    sub.add_argument("--pattern", action="append", help="email, phone, credit_card, ip or name=mask (repeatable)")
    sub.add_argument("--pages", type=_pages)
    sub.add_argument("--visible-only", action="store_true", help="skip text in hidden layers")
    sub.add_argument("--json", action="store_true")
    sub = command("search", "find text and print where it is (exit 1 if it isn't there)", _search)
    sub.add_argument("text", metavar="TEXT")
    sub.add_argument("--case-sensitive", action="store_true")
    sub.add_argument("--pages", type=_pages, help="only these pages, such as 1,3-5")
    sub.add_argument("--json", action="store_true", help="JSON instead of tab-separated")
    sub = command("spans", "print the pieces of text with one font, size and color", _listing(SPAN, "spans"))
    sub.add_argument("--json", action="store_true", help="JSON instead of tab-separated")
    sub = command("tables", "print the tables as Markdown", _tables)
    sub.add_argument("--strategy", choices=["lines", "text", "both"], default="both")
    sub.add_argument("--json", action="store_true", help="JSON instead of Markdown")
    sub = command("markdown", "print the document as Markdown", _markdown)
    sub.add_argument("--page-markers", action="store_true", help="a comment before each page")
    sub.add_argument("--strategy", choices=["lines", "text", "both"], default="both", help="how to find tables")
    sub = command("bookmarks", "print the bookmarks, indented by level", _bookmarks)
    sub.add_argument("--json", action="store_true", help="JSON instead of an outline")
    command("labels", "print the label of each page (i, ii, 1, A-1...)", _labels)
    sub = command("layers", "list the layers, or show and hide them with -o", _layers)
    sub.add_argument("--show", action="append", metavar="NAME", help="a layer to show")
    sub.add_argument("--hide", action="append", metavar="NAME", help="a layer to hide")
    sub.add_argument("-o", "--output", help="where to save the PDF with the layers changed")
    sub.add_argument("--json", action="store_true")
    sub = command("tags", "print the tags (structure tree), indented, with each element's text", _tags)
    sub.add_argument("--json", action="store_true", help="the whole tree as JSON")
    sub.add_argument("--alt", action="append", metavar="N=TEXT", help="the description of figure N (#N in the tree)")
    sub.add_argument("--language", metavar="LANG", help="the language of the document, such as es-CO")
    sub.add_argument("-o", "--output", help="where to save the PDF with the tags changed")
    sub = command("signatures", "list the digital signatures, without verifying them", _signatures)
    sub.add_argument("--json", action="store_true", help="everything read, as JSON")
    sub = command("verify", "check the digital signatures", _verify)
    sub.add_argument("--trust", action="append", metavar="CERT", help="a certificate you trust, PEM or DER")
    sub.add_argument("--revocation", action="store_true", help="check that no certificate was revoked")
    sub.add_argument("--online", action="store_true", help="ask the authorities' servers for what the file lacks")
    sub.add_argument("--json", action="store_true")
    sub = command("attachments", "list the attached files, or save them with -o", _attachments)
    sub.add_argument("-o", "--output", help="folder to save them into")
    sub = command("images", "save the images to a folder", _images)
    sub.add_argument("-o", "--output", default="images", help="folder (default: images)")
    def drawing_arguments(sub: argparse.ArgumentParser) -> None:
        sub.add_argument("--format", choices=["png", "jpeg", "bmp", "pnm", "tiff"], help="the kind of picture")
        sub.add_argument("--scale", type=float, default=1.0, help="pixels per point (default: 1)")
        sub.add_argument("--dpi", type=float, help="dots per inch, instead of --scale")
        sub.add_argument("--quality", type=int, default=85, help="of a JPEG, from 1 to 100 (default: 85)")
        sub.add_argument("--gray", action="store_true", help="in shades of gray")
        sub.add_argument("--alpha", action="store_true", help="transparent paper (PNG and TIFF)")
        sub.add_argument("--no-annotations", action="store_true", help="don't draw annotations")

    sub = command("render", "draw a page as a picture (PNG, JPEG, BMP, PNM or TIFF)", _render)
    sub.add_argument("page", type=int, help="page number, from 1")
    sub.add_argument("-o", "--output", required=True, help="picture file (its extension gives the format), or - for stdout")
    sub.add_argument("--clip", type=float, nargs=4, metavar=("X0", "Y0", "X1", "Y1"), help="only this box, in points from the top left")
    drawing_arguments(sub)
    sub = command("render-pages", "draw pages as picture files in a folder, several at once", _render_pages)
    sub.add_argument("-o", "--output", required=True, help="folder")
    sub.add_argument("--pages", type=_pages, help="only these pages, such as 1,3-5")
    sub.add_argument("--prefix", default="page", help="start of the file names (default: page)")
    drawing_arguments(sub)
    sub = command("rotate", "turn pages clockwise", _rotate)
    sub.add_argument("degrees", type=int, help="a multiple of 90")
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--pages", type=_pages, help="only these pages (default: all)")
    sub = command("extract-pages", "save some pages to a new file", _extract_pages)
    sub.add_argument("pages", type=_pages, help="pages in the order wanted, such as 3,1,5-7")
    sub.add_argument("-o", "--output", required=True)
    sub = command("split", "save each page, or group of pages, as a file in a folder", _split)
    sub.add_argument("-o", "--output", required=True, help="folder")
    sub.add_argument("--pages-per-file", type=int, default=1)
    sub = command("merge", "join PDFs, in order, into one", _merge, many=True)
    sub.add_argument("-o", "--output", required=True)
    sub = commands.add_parser(
        "images-to-pdf",
        help="make a PDF with a page for each picture (JPEG, PNG, BMP, GIF, TIFF, JPEG 2000)",
        description="make a PDF with a page for each picture (JPEG, PNG, BMP, GIF, TIFF, JPEG 2000)",
    )
    sub.add_argument("files", nargs="+", metavar="IMAGE")
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--page-size", default="image", help='"image" (default), a paper such as a4 or letter, or WIDTHxHEIGHT in points')
    sub.add_argument("--margin", type=float, default=0.0, help="points around the picture")
    sub.add_argument("--dpi", type=float, default=72.0, help="pixels per inch when the page is as big as the picture")
    sub.add_argument("--orientation", choices=["auto", "portrait", "landscape"], default="auto")
    sub.set_defaults(run=_images_to_pdf)
    sub = command("insert", "put pages of another PDF into a PDF", _insert)
    sub.add_argument("source", metavar="SOURCE", help="the PDF the pages come from")
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--at", type=int, help="the page they go before (default: the end)")
    sub.add_argument("--source-pages", type=_pages, help="pages of SOURCE, such as 1,3-4 (default: all)")
    sub = command("replace", "replace pages of a PDF with pages of another", _replace)
    sub.add_argument("source", metavar="SOURCE", help="the PDF the pages come from")
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--at", type=int, required=True, help="the first page replaced")
    sub.add_argument("--count", type=int, help="how many pages are replaced (default: as many as are put in)")
    sub.add_argument("--source-pages", type=_pages, help="pages of SOURCE, such as 1,3-4 (default: all)")
    sub = command("move", "move pages of a PDF to another place", _move)
    sub.add_argument("pages", type=_pages, help="the pages to move, such as 5 or 2,3")
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--to", type=int, help="the page they go before (default: the end)")
    sub = command("set-metadata", "change the title, author and other information", _set_metadata)
    for name in ("title", "author", "subject", "keywords", "creator", "producer"):
        sub.add_argument(f"--{name}")
    sub.add_argument("--remove", action="append", default=[], metavar="NAME", help="remove a value, such as author")
    sub.add_argument("-o", "--output", required=True)
    sub = command("delete-pages", "remove pages", _delete_pages)
    sub.add_argument("pages", type=_pages, help="pages to remove, such as 2,5-7")
    sub.add_argument("-o", "--output", required=True)
    sub = command("crop", "crop pages to a box measured from the top left", _crop)
    sub.add_argument("box", type=float, nargs=4, metavar=("X0", "Y0", "X1", "Y1"))
    sub.add_argument("--pages", type=_pages, help="only these pages (default: all)")
    sub.add_argument("-o", "--output", required=True)
    sub = command("blank-page", "add an empty page", _blank_page)
    sub.add_argument("--position", type=int, help="page number it goes before (default: the end)")
    sub.add_argument("--width", type=float)
    sub.add_argument("--height", type=float)
    sub.add_argument("-o", "--output", required=True)
    sub = command("attach", "attach a file", _attach)
    sub.add_argument("attachment", metavar="ATTACHMENT", help="the file to attach")
    sub.add_argument("--name", help="its name in the PDF (default: its file name)")
    sub.add_argument("--description")
    sub.add_argument("-o", "--output", required=True)
    sub = command("watermark", "write a text across the middle of the pages", _watermark)
    sub.add_argument("text", metavar="TEXT")
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--pages", type=_pages, help="only these pages (default: all)")
    sub.add_argument("--font", default="Helvetica-Bold", help="a standard font or the path of a .ttf file")
    sub.add_argument("--size", type=float, help="in points (default: 70%% of the diagonal)")
    sub.add_argument("--color", default="gray", help="a name, #rrggbb (default: gray)")
    sub.add_argument("--opacity", type=float, default=0.3)
    sub.add_argument("--rotation", type=float, default=45.0, help="degrees counterclockwise")
    sub = command("highlight", "mark every place a text is found (highlight, underline, strike out)", _highlight)
    sub.add_argument("text", metavar="TEXT")
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--kind", choices=["highlight", "underline", "strikeout", "squiggly"], default="highlight")
    sub.add_argument("--case-sensitive", action="store_true")
    sub.add_argument("--pages", type=_pages, help="only these pages (default: all)")
    sub.add_argument("--color", help="a name or #rrggbb (default: yellow for highlights, red for the rest)")
    sub.add_argument("--opacity", type=float, default=1.0)
    sub.add_argument("--note", help="a comment that goes with each mark")
    sub.add_argument("--author")
    sub = command("redaction-report", "report text matches and suspicious overlays", _redaction_report)
    sub.add_argument("--pattern", action="append", help="email, phone, credit_card, ip or name=mask (repeatable)")
    sub.add_argument("--pdf", metavar="FILE")
    sub.add_argument("--json", dest="json_output", metavar="FILE")
    sub = command("audit-redactions", "locate rectangles painted over text without printing the text", _audit_redactions)
    sub.add_argument("--pages", type=_pages)
    sub.add_argument("--json", action="store_true")
    sub = command("verify-redaction", "check saved PDF text for residual matches", _verify_redaction)
    sub.add_argument("--pattern", action="append", help="email, phone, credit_card, ip or name=mask (repeatable)")
    sub.add_argument("--json", action="store_true")
    sub = command("redact-sensitive", "remove sensitive page text including hidden layers", _redact_sensitive)
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--pattern", action="append", help="email, phone, credit_card, ip or name=mask (repeatable)")
    sub.add_argument("--pages", type=_pages)
    sub.add_argument("--fill", default="black", help="box color or none")
    sub.add_argument("--json", action="store_true")
    sub = command("redact", "remove a text from the PDF for good, and draw a box where it was", _redact)
    sub.add_argument("text", metavar="TEXT")
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--case-sensitive", action="store_true")
    sub.add_argument("--pages", type=_pages, help="only these pages (default: all)")
    sub.add_argument("--fill", default="black", help="color of the box, or none (default: black)")
    sub.add_argument("--images", choices=["pixels", "remove", "keep"], default="pixels")
    sub.add_argument("--graphics", choices=["covered", "touched", "keep"], default="covered")
    sub = command("flatten", "make the form fields (or the annotations) part of the page", _flatten)
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--pages", type=_pages, help="only these pages (default: all)")
    sub.add_argument("--field", action="append", help="only this field (repeat for several; default: all)")
    sub.add_argument("--annotations", action="store_true", help="flatten annotations, not form fields")
    sub.add_argument("--subtype", action="append", help="with --annotations: only these, such as Highlight")
    sub = command("compare", "tell what changed between two PDFs (exit status 1 if they differ)", _compare, many=True)
    sub.add_argument("--visual", action="store_true", help="also draw the pages and compare them as pictures")
    sub.add_argument("--json", action="store_true", help="print the result as JSON")
    sub.add_argument("--no-number-index", action="store_true", help="omit the index of changes containing digits")
    sub.add_argument("--report", metavar="PDF", help="save a single side-by-side PDF report")
    sub.add_argument("--highlight", metavar="PREFIX", help="save PREFIX-old.pdf and PREFIX-new.pdf with the differences marked")
    sub = command("sanitize", "take metadata, scripts and attachments (and more) out of a PDF", _sanitize)
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--keep-metadata", action="store_true", help="leave the metadata")
    sub.add_argument("--keep-info", action="append", metavar="NAME", help="keep this entry of the information, such as Title")
    sub.add_argument("--keep-scripts", action="store_true", help="leave scripts and actions")
    sub.add_argument("--keep-attachments", action="store_true", help="leave attached files")
    sub.add_argument("--bookmarks", action="store_true", help="also remove the bookmarks")
    sub.add_argument("--comments", action="store_true", help="also remove comments (notes, highlights...)")
    sub.add_argument("--form-values", action="store_true", help="also empty the form fields")
    sub.add_argument("--structure", action="store_true", help="also remove the tags of tagged files")
    sub.add_argument("--everything", action="store_true", help="all of the above")
    sub = command("compress", "save a PDF smaller, without changing what its pages show", _compress)
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--no-deflate", action="store_true", help="don't compress the streams again")
    sub.add_argument("--keep-duplicates", action="store_true", help="don't merge objects that are the same")
    sub.add_argument("--no-clean", action="store_true", help="don't write the content of the pages again")
    sub.add_argument("--no-subset", action="store_true", help="keep every glyph of the embedded fonts")
    sub.add_argument("--linearize", action="store_true", help="write it for fast web view: the first page first")
    sub.add_argument("--max-dpi", type=float, help="give images shown at more dots per inch fewer pixels (loses detail)")
    sub.add_argument("--jpeg-quality", type=int, help="compress photographs as JPEG at this quality, 1 to 100 (loses detail)")
    sub.add_argument("--keep-layout", action="store_true", help="write the objects as the original did (no object streams if it had none)")
    sub = command("validate", "read all of a PDF and report what is wrong with it", _validate)
    sub.add_argument("--json", action="store_true", help="print the report as JSON")
    sub = command("pdfa", "check a PDF against PDF/A, for files kept for the long term", _pdfa)
    sub.add_argument("--level", help="1a, 1b, 2a, 2b, 2u, 3a, 3b or 3u (default: the one the PDF claims, or 2b)")
    sub.add_argument("--json", action="store_true", help="print the report as JSON")
    sub = command("pdfua", "check a PDF against PDF/UA-1, for files everyone can read, with a screen reader too", _pdfua)
    sub.add_argument("--json", action="store_true", help="print the report as JSON")
    sub = command("to-pdfa", "convert a PDF to PDF/A, for files kept for the long term", _to_pdfa)
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--level", default="2b", help="1a, 1b, 2a, 2b, 2u, 3a, 3b or 3u (default: 2b)")
    sub.add_argument("--json", action="store_true", help="print what was done and the check as JSON")
    sub = command("add-note", "put a sticky note on a page, its top left corner at a position", _add_note)
    sub.add_argument("page", type=int, help="page number, from 1")
    sub.add_argument("x", type=float)
    sub.add_argument("y", type=float)
    sub.add_argument("text", metavar="TEXT")
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--author")
    sub.add_argument("--open", action="store_true", help="show the note open")
    sub = command("add-link", "make an area of a page a link to a web address or a page", _add_link)
    sub.add_argument("page", type=int, help="page number, from 1")
    for corner in ("x0", "y0", "x1", "y1"):
        sub.add_argument(corner, type=float)
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--uri", help="a web address")
    sub.add_argument("--to-page", type=int, help="a page of this document, from 1")
    sub.add_argument("--border", type=float, default=0.0, help="width of a blue frame (default: none)")
    sub = command("delete-annotations", "remove annotations (all, or those that match)", _delete_annotations)
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--pages", type=_pages, help="only these pages (default: all)")
    sub.add_argument("--subtype", action="append", help="such as Highlight or Link (repeat for several)")
    sub.add_argument("--author")
    sub.add_argument("--contains", help="text the comment has")
    sub = command("add-image", "put a picture (JPEG, PNG, BMP, GIF, TIFF, JPEG 2000) on a page, its top left corner at a position", _add_image)
    sub.add_argument("page", type=int, help="page number, from 1")
    sub.add_argument("x", type=float)
    sub.add_argument("y", type=float)
    sub.add_argument("image", metavar="IMAGE", help="a .jpg or .png file")
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--width", type=float, help="in points (the height keeps the shape)")
    sub.add_argument("--height", type=float, help="in points")
    sub.add_argument("--opacity", type=float, default=1.0)
    sub.add_argument("--rotation", type=float, default=0.0, help="degrees counterclockwise")
    sub = command("add-text", "write a text at a position, from the top left of the page", _add_text)
    sub.add_argument("page", type=int, help="page number, from 1")
    sub.add_argument("x", type=float)
    sub.add_argument("y", type=float)
    sub.add_argument("text", metavar="TEXT")
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--font", default="Helvetica", help="a standard font or the path of a .ttf file")
    sub.add_argument("--size", type=float, default=12.0)
    sub.add_argument("--color", default="black")
    sub.add_argument("--opacity", type=float, default=1.0)
    sub.add_argument("--rotation", type=float, default=0.0)
    sub = command("encrypt", "protect a PDF with a password", _encrypt)
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--user-password", default="", help="password to open it")
    sub.add_argument("--owner-password", help="password to change it (default: the user's)")
    sub.add_argument(
        "--algorithm",
        choices=("aes-256", "aes-128", "rc4-128"),
        default="aes-256",
        help="aes-128 and rc4-128 are for old readers; rc4-128 is broken",
    )
    sub = command("sign", "sign with a certificate", _sign)
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--key", required=True, help="a .p12 or .pfx file, or a PEM or DER key")
    sub.add_argument(
        "--key-password",
        help="its password; safer in the OZARU_KEY_PASSWORD variable, or asked for if neither is given",
    )
    sub.add_argument("--certificate", help="the signer's certificate, if the key file doesn't have it")
    sub.add_argument("--chain", action="append", metavar="CERT", help="a certificate between it and the authority")
    sub.add_argument("--field", help="the signature field: an empty one, or a new one")
    sub.add_argument("--page", type=int, default=1, help="the page of a visible signature (default: 1)")
    sub.add_argument(
        "--rect", type=float, nargs=4, metavar=("X0", "Y0", "X1", "Y1"),
        help="its box, in points from the top left corner; invisible without it",
    )
    sub.add_argument("--reason")
    sub.add_argument("--location")
    sub.add_argument("--contact")
    sub.add_argument("--name")
    sub.add_argument("--certify", choices=("no_changes", "forms", "annotations"), help="what may change afterwards")
    sub.add_argument("--pades", action="store_true", help="a PAdES signature (ETSI.CAdES.detached)")
    sub.add_argument("--hash", choices=("sha256", "sha384", "sha512"), default="sha256")
    sub.add_argument("--timestamp", metavar="URL", help="a time stamp authority to stamp the signature")
    sub.add_argument("--ltv", action="store_true", help="keep revocation data from the servers, for long-term checks")
    sub = command("timestamp", "add a document time stamp from an authority", _timestamp)
    sub.add_argument("authority", metavar="URL", help="the time stamp authority's server")
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--field", help="the name of the new field")
    sub.add_argument("--hash", choices=("sha256", "sha384", "sha512"), default="sha256")
    sub = command("ltv", "keep certificates and revocation data in the file, for long-term checks", _add_validation_data)
    sub.add_argument("-o", "--output", required=True)
    sub.add_argument("--certificate", action="append", metavar="CERT", help="a certificate to add")
    sub.add_argument("--ocsp", action="append", metavar="FILE", help="an OCSP response to add, DER")
    sub.add_argument("--crl", action="append", metavar="FILE", help="a certificate revocation list to add, DER")
    sub.add_argument("--offline", action="store_true", help="add only what is given, asking no server")
    sub = command("fill", "fill form fields: name=value, and true or false for check boxes", _fill)
    sub.add_argument("values", nargs="+", metavar="name=value")
    sub.add_argument("-o", "--output", required=True)
    return parser


def _version() -> str:
    from importlib.metadata import PackageNotFoundError, version

    try:
        return version("ozaru")
    except PackageNotFoundError:
        return "unknown"


def _utf8_output() -> None:
    """Text comes out as UTF-8 with `\\n` line ends on every system, not in the
    code page of the Windows console, which can't write most scripts."""
    for stream in (sys.stdout, sys.stderr):
        try:
            stream.reconfigure(encoding="utf-8", newline="\n")  # type: ignore[union-attr]
        except (AttributeError, ValueError):
            pass


def main(argv: Sequence[str] | None = None) -> int:
    _utf8_output()
    args = _parser().parse_args(argv)
    # `fill` takes its PDF before the values: the first positional is the file.
    if args.command == "fill" and not hasattr(args, "file"):
        raise SystemExit("ozaru: fill needs a file")
    try:
        args.run(args)
    except BrokenPipeError:
        # `ozaru text file.pdf | head`: the reader left, which is fine.
        sys.stderr.close()
        return 0
    except (OSError, ValueError, TypeError) as error:
        print(f"ozaru: {error}", file=sys.stderr)
        return 1
    return 0
