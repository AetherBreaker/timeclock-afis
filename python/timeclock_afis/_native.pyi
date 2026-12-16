"""The compiled extension; import `Template` and `Matcher` from `timeclock_afis`."""

# The extension has no Python source, so these stubs are where editors find its documentation.
# ruff: noqa: PYI021

# Standard library imports
from typing import Self, SupportsFloat, SupportsIndex, final

@final
class Template:
  """A fingerprint template, ready to match. Immutable, and safe to share across threads."""

  @property
  def width(self) -> int:
    """The template's width in its own 500-dpi pixels, after any rescaling; narrowed to 16 bits as Java stores it."""

  @property
  def height(self) -> int:
    """The template's height in its own 500-dpi pixels, after any rescaling; narrowed to 16 bits as Java stores it."""

  @property
  def minutiae(self) -> list[tuple[int, int, float]]:
    """The detail points as `(x, y, direction)`, in stored order.

    Positions are in the template's own pixels, directions in radians in `[0, 2π)`. Empty for a template with no usable
    ridges.
    """

  @staticmethod
  def from_image(pixels: bytes, width: SupportsIndex, height: SupportsIndex, dpi: SupportsFloat = 500.0) -> Template:
    """Extracts a template from a grey-scale scan, as SourceAFIS for Java does, with the GIL released.

    An image with no usable ridges (blank, or too small to hold a ridge) gives a template with no minutiae, which
    matches nothing.

    Args:
      pixels: 8-bit grey pixels, row-major, one byte each: what libfprint returns.
      width: Image width in pixels.
      height: Image height in pixels.
      dpi: The scanner's resolution, 20 to 20,000.

    Returns:
      The template.

    Raises:
      ValueError: A dpi outside 20 to 20,000, a pixel count other than `width * height`, or a size Java cannot extract
        from.
    """

  @staticmethod
  def from_bytes(data: bytes) -> Template:
    """Reads template bytes, Java's or this package's, ready to match.

    Args:
      data: A serialized template, as `to_bytes` or SourceAFIS for Java writes it.

    Returns:
      The template.

    Raises:
      ValueError: The bytes are not a valid SourceAFIS template.
    """

  def to_bytes(self) -> bytes:
    """Serializes the template in SourceAFIS for Java's layout, which Java reads too.

    Returns:
      The template bytes.
    """

@final
class Matcher:
  """A probe template prepared to score candidates against. Safe to share across threads."""

  def __new__(cls, probe: Template) -> Self:
    """Prepares `probe` for matching.

    Args:
      probe: The template to score candidates against.
    """

  def match(self, candidate: Template) -> float:
    """Scores `candidate` against the probe as SourceAFIS for Java does, with the GIL released.

    Args:
      candidate: The template to score.

    Returns:
      The similarity score: 0 for templates that don't match at all. The caller applies its own threshold.
    """
