"""The compiled extension; import its classes from `timeclock_afis`."""

# The extension has no Python source, so these stubs are where editors find its documentation.
# ruff: noqa: PYI021

# Standard library imports
from typing import Self, SupportsFloat, SupportsIndex, final

@final
class Cancel:
  """A stop flag for `Template.from_image`, `Matcher` and `Matcher.match`. Safe to share across threads.

  A call given one checks it as it runs and raises `Cancelled` soon after it is set, dropping its partial work. A call
  started with it already set raises at once. Use one per time limit: it stays set, so it can't be reused once it fires.
  """

  def __new__(cls) -> Self:
    """A flag, not yet set."""

  def cancel(self) -> None:
    """Sets the flag, from any thread; setting it again does nothing."""

  @property
  def cancelled(self) -> bool:
    """Whether the flag is set."""

class Cancelled(Exception):  # noqa: N818
  """A call stopped by its `Cancel`."""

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
  def from_image(
    pixels: bytes, width: SupportsIndex, height: SupportsIndex, dpi: SupportsFloat = 500.0, *, cancel: Cancel | None = None
  ) -> Template:
    """Extracts a template from a grey-scale scan, as SourceAFIS for Java does, with the GIL released.

    An image with no usable ridges (blank, or too small to hold a ridge) gives a template with no minutiae, which
    matches nothing.

    Args:
      pixels: 8-bit grey pixels, row-major, one byte each: what libfprint returns.
      width: Image width in pixels.
      height: Image height in pixels.
      dpi: The scanner's resolution, 20 to 20,000.
      cancel: Stops the extraction once set, from any thread.

    Returns:
      The template.

    Raises:
      ValueError: A dpi outside 20 to 20,000, a pixel count other than `width * height`, or a size Java cannot extract
        from.
      Cancelled: `cancel` was set before or during the extraction.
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

  def __new__(cls, probe: Template, *, cancel: Cancel | None = None) -> Self:
    """Prepares `probe` for matching, with the GIL released.

    Args:
      probe: The template to score candidates against.
      cancel: Stops the preparation once set, from any thread.

    Raises:
      Cancelled: `cancel` was set before or during the preparation.
    """

  def match(self, candidate: Template, *, cancel: Cancel | None = None) -> float:
    """Scores `candidate` against the probe as SourceAFIS for Java does, with the GIL released.

    Args:
      candidate: The template to score.
      cancel: Stops the scoring once set, from any thread.

    Returns:
      The similarity score: 0 for templates that don't match at all. The caller applies its own threshold.

    Raises:
      Cancelled: `cancel` was set before or during the scoring.
    """
