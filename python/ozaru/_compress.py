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
    content_streams_cleaned: int = 0
    """Content of pages and forms written again, shorter."""
    operations_removed: int = 0
    """Drawing operations left out because they changed nothing."""
    resources_removed: int = 0
    """Fonts, images and other resources left out because nothing used them."""
    images_optimized: int = 0
    """Images written again, smaller."""
    images_downsampled: int = 0
    """Images given fewer pixels (with `max_dpi`)."""
    images_to_jpeg: int = 0
    """Images written as JPEG."""
    image_bytes_saved: int = 0
    """Bytes the images written again saved."""
    fonts_subset: int = 0
    """Embedded fonts written again with only the glyphs the document shows."""
    font_bytes_saved: int = 0
    """Bytes the fonts written again saved."""
    linearized: bool = False
    """The file was written linearized (with `linearize`)."""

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
    clean: bool = True,
    subset_fonts: bool = True,
    linearize: bool = False,
    max_dpi: float | None = None,
    jpeg_quality: int | None = None,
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
    - `clean` (on): the content of pages and of the forms they draw is written again,
      shorter, without the operations that change nothing (a color set to the color it
      already is, a state saved and restored with nothing drawn); the resources (fonts,
      images...) a page lists but doesn't use are left out. Content with errors is left
      as it is.
    - `subset_fonts` (on): embedded fonts keep only the glyphs the document shows (on
      its pages, in what they draw and in the appearances of annotations), and get the
      subset prefix in their names (`ABCDEF+`). Text that is there reads and copies the
      same; adding new text with one of these fonts later may lack letters. The fonts of
      a form (`/DR`), which filling a field may need whole, are left as they are.
    - `linearize` (off): the file is written for fast web view (linearized, ISO
      32000-2 Annex F): the first page comes first, with a table of where every page
      is, so a browser shows it before the rest has arrived. The objects aren't packed
      into object streams then, so the file comes out a little bigger. A file without
      pages is written as usual; `linearized` in the report says which. Saving the
      file again with other tools usually undoes it.

    Images are made smaller without loss with `deflate`: gray when every pixel is a
    gray, fewer bits when they hold every level used, and a PNG predictor. Two
    options lose detail, and are off unless asked for:

    - `max_dpi`: images shown at more dots per inch than this (at the largest size a
      page shows them) get fewer pixels, each the average of those it replaces; 150
      is good for reading on a screen, 300 for printing. Photographs that were JPEG
      are written as JPEG again, at `jpeg_quality` or 85.
    - `jpeg_quality` (1 to 100): JPEG images are compressed again at this quality, and
      images compressed without loss are written as JPEG when that is smaller, which
      blurs the edges of text and drawings in them a little.

    An image only changes if it gets smaller. Soft masks follow their images, never as
    JPEG; images with spot colors, CMYK, Lab, 16 bits, `/Decode` or color key masks,
    and JPEG 2000, JBIG2 and fax images are left as they are.

    Unused objects are always left out, and a damaged file is written repaired. An
    encrypted PDF is saved without its password.
    """
    from . import ozaru as native

    counts = native._compress(
        path,
        output,
        None if object_streams is None else bool(object_streams),
        bool(deflate),
        bool(merge_duplicates),
        bool(clean),
        bool(subset_fonts),
        bool(linearize),
        None if max_dpi is None else float(max_dpi),
        None if jpeg_quality is None else int(jpeg_quality),
        password,
    )
    *numbers, linearized = counts
    return CompressReport(*numbers, linearized=bool(linearized))
