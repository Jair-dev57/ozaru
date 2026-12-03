"""Compressing: saving a PDF smaller without changing what its pages show."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any


@dataclass(frozen=True)
class CompressReport:
    """What `compress` did."""

    size_before: int
    """Bytes of the PDF read."""
    size_after: int
    """Bytes of the PDF written."""
    streams_compressed: int
    """Streams that had no compression and were compressed."""
    streams_recompressed: int
    """Compressed streams that were compressed again, smaller."""
    objects_merged: int
    """Objects and streams left out because another one was the same."""

    @property
    def saved(self) -> int:
        """Bytes saved: negative if the file grew."""
        return self.size_before - self.size_after

    @property
    def ratio(self) -> float:
        """The size written divided by the size read (0.4 is 60 % smaller)."""
        return self.size_after / self.size_before if self.size_before else 1.0


def compress(
    path: Any,
    output: Any,
    *,
    object_streams: bool | None = True,
    deflate: bool = True,
    merge_duplicates: bool = True,
    password: str | None = None,
) -> CompressReport:
    """Save the PDF smaller to `output`, without loss: the pages show the same,
    and text, images, fonts, forms and bookmarks stay.

    - `object_streams` (on): the objects that aren't streams are packed together and
      compressed, with a compressed cross-reference stream (readers of PDF 1.5 and
      later, from 2003). `False` writes a classic table, `None` writes it as the
      original was.
    - `deflate` (on): streams without compression are compressed with Flate, and
      compressed ones are compressed again when that makes them
      smaller. JPEG, JPEG 2000, JBIG2 and fax images keep their data, without the
      other filters some files put around it. XMP metadata stays readable.
    - `merge_duplicates` (on): objects and streams that are the same, byte for byte
      (a font or picture embedded twice, the same drawing on every page), are kept
      once. Pages, annotations and form fields are never merged.

    Unused objects are always left out, and a damaged file is written repaired. An
    encrypted PDF is saved without its password. Images are kept at their resolution
    and quality.
    """
    from . import ozaru as native

    counts = native._compress(
        path,
        output,
        None if object_streams is None else bool(object_streams),
        bool(deflate),
        bool(merge_duplicates),
        password,
    )
    return CompressReport(*counts)
