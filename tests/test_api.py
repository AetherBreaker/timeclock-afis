# Standard library imports
import gzip
import json
import math
import struct
import threading
from functools import cache
from importlib.metadata import version
from pathlib import Path

# Third party imports
import pytest

# First party imports
from timeclock_afis import Cancel, Cancelled, Matcher, Template

SYNTHETIC = Path(__file__).parent / "fixtures" / "synthetic"
MAX_POSITION = 10_000
DEFAULT_DPI = 500.0


def cbor_text(text: str) -> bytes:
  return bytes([0x60 | len(text)]) + text.encode()


# The version is the map's first value, right after the 0xbf head and the "version" key.
VERSION_AT = 1 + len(cbor_text("version"))
OUR_VERSION = cbor_text(f"{version('timeclock-afis')}-timeclock-afis")
JAVA_VERSION = cbor_text("3.18.1-java")


@cache
def synthetic() -> list[tuple[str, bytes, int, int, float]]:
  manifest = json.loads((SYNTHETIC / "manifest.json").read_text())
  return [
    (
      image.get("name", image["file"].removesuffix(".raw.gz")),
      gzip.decompress((SYNTHETIC / image["file"]).read_bytes()),
      image["width"],
      image["height"],
      float(image["dpi"]),
    )
    for image in manifest["images"]
  ]


@cache
def templates() -> dict[str, Template]:
  return {
    name: Template.from_image(pixels, width, height, dpi)
    for name, pixels, width, height, dpi in synthetic()
    if not (SYNTHETIC / "templates" / f"{name}.error").exists()
  }


def java_template(name: str) -> bytes:
  return (SYNTHETIC / "templates" / f"{name}.cbor").read_bytes()


def ridges() -> list[Template]:
  return [template for name, template in templates().items() if name.startswith("ridges-") and name[-1] in "ab"]


def test_round_trip() -> None:
  loaded, unloadable = 0, 0
  for name, _, width, height, _ in synthetic():
    if name not in templates():
      continue
    data = templates()[name].to_bytes()
    java = java_template(name)
    # Differs from Java's bytes only in the version.
    assert data[VERSION_AT : VERSION_AT + len(OUR_VERSION)] == OUR_VERSION, name
    assert data[:VERSION_AT] + JAVA_VERSION + data[VERSION_AT + len(OUR_VERSION) :] == java, name
    try:
      reloaded = Template.from_bytes(data)
    except ValueError as error:
      # Java's loader rejects minutia positions past MAX_POSITION, so a template extracted from a longer side may not
      # read back, in Java or here.
      assert max(width, height) > MAX_POSITION, f"{name}: {error}"
      assert "minutia position out of range" in str(error), name
      with pytest.raises(ValueError, match="minutia position out of range"):
        Template.from_bytes(java)
      unloadable += 1
      continue
    assert reloaded.to_bytes() == data, name
    assert Template.from_bytes(java).to_bytes() == data, name
    loaded += 1
  assert loaded > 0
  assert unloadable > 0
  probe, candidate = templates()["ridges-0a"], templates()["ridges-0b"]
  score = Matcher(probe).match(candidate)
  assert score > 0
  assert Matcher(Template.from_bytes(probe.to_bytes())).match(Template.from_bytes(candidate.to_bytes())) == score


def test_blank_image_matches_nothing() -> None:
  blank = Template.from_image(b"\xff" * (384 * 290), 384, 290, 512.0)
  synthetic_template = templates()["ridges-0a"]
  assert Matcher(blank).match(blank) == 0.0
  assert Matcher(blank).match(synthetic_template) == 0.0
  assert Matcher(synthetic_template).match(blank) == 0.0


def test_default_dpi_is_500() -> None:
  name, pixels, width, height, dpi = synthetic()[0]
  assert dpi == DEFAULT_DPI
  assert Template.from_image(pixels, width, height).to_bytes() == templates()[name].to_bytes()


@pytest.mark.parametrize("dpi", [19.9, 20000.1, -500.0, 0.0, math.nan, math.inf, -math.inf, 10**400, -(10**400)])
def test_rejects_bad_dpi(dpi: float) -> None:
  with pytest.raises(ValueError, match="dpi"):
    Template.from_image(b"\x80" * 64, 8, 8, dpi)


@pytest.mark.parametrize(
  ("length", "width", "height"),
  [
    (63, 8, 8),
    (65, 8, 8),
    (0, 0, 0),
    (0, 0, 8),
    (8, -1, -8),
    (8, 8, -1),
    (0, 2**32, 0),
    (8, 2**32 + 8, 1),
    (8, 1, 2**64 + 8),
    (8, -(2**70), 8),
  ],
)
def test_rejects_bad_size(length: int, width: int, height: int) -> None:
  with pytest.raises(ValueError, match="image size"):
    Template.from_image(b"\x80" * length, width, height)


def test_rejects_wrong_argument_types() -> None:
  with pytest.raises(TypeError):
    Template.from_image(b"\x80" * 64, 8.0, 8)  # pyright: ignore[reportArgumentType]
  with pytest.raises(TypeError):
    Template.from_image("x" * 64, 8, 8)  # pyright: ignore[reportArgumentType]
  with pytest.raises(TypeError):
    Matcher(b"")  # pyright: ignore[reportArgumentType]


def test_from_bytes_rejects_garbage() -> None:
  valid = templates()["ridges-0a"].to_bytes()
  for data in [b"", b"FP3\x00", b"\x00" * 64, valid[: len(valid) // 2], valid[:-1]]:
    with pytest.raises(ValueError, match="not a valid SourceAFIS template"):
      Template.from_bytes(data)


def test_threads_match_serial() -> None:
  pool = ridges()
  # Self pairs, then partners and strangers: offsets 0 to 4 through the pool.
  pairs = [(pool[i % len(pool)], pool[(i + i // len(pool)) % len(pool)]) for i in range(50)]
  matchers = {id(probe): Matcher(probe) for probe in pool}
  serial = [matchers[id(probe)].match(candidate) for probe, candidate in pairs]
  assert any(score > 0 for score in serial)
  barrier = threading.Barrier(8)
  results: list[list[float] | None] = [None] * 8

  def run(index: int) -> None:
    barrier.wait()
    results[index] = [matchers[id(probe)].match(candidate) for probe, candidate in pairs]

  threads = [threading.Thread(target=run, args=(index,)) for index in range(8)]
  for thread in threads:
    thread.start()
  for thread in threads:
    thread.join()
  assert all(result == serial for result in results)


def test_matches_java() -> None:
  for name, pixels, width, height, dpi in synthetic():
    if (SYNTHETIC / "templates" / f"{name}.error").exists():
      with pytest.raises(ValueError, match=r"dpi|image size"):
        Template.from_image(pixels, width, height, dpi)
  rows = json.loads((SYNTHETIC / "scores.json").read_text())["scores"]
  assert len(rows) == len(templates()) ** 2
  matchers: dict[str, Matcher] = {}
  for row in rows:
    probe, candidate = row["probe"], row["candidate"]
    if probe not in matchers:
      matchers[probe] = Matcher(templates()[probe])
    score = matchers[probe].match(templates()[candidate])
    assert struct.pack(">d", score).hex() == row["score"], f"{probe} vs {candidate}"


def test_size_is_the_templates_own() -> None:
  assert (templates()["ridges-0a"].width, templates()["ridges-0a"].height) == (384, 290)  # 500 dpi: unscaled
  pixels = next(p for name, p, *_ in synthetic() if name == "ridges-0a")
  scaled = Template.from_image(pixels, 384, 290, 512.0)
  assert (scaled.width, scaled.height) == (375, 283)


def test_minutiae_lie_inside_the_template() -> None:
  for t in ridges():
    assert t.minutiae
    assert all(0 <= x < t.width and 0 <= y < t.height and 0 <= d < 2 * math.pi for x, y, d in t.minutiae)


def test_shape_survives_a_round_trip() -> None:
  for t in templates().values():
    if not (0 < t.width <= MAX_POSITION and 0 < t.height <= MAX_POSITION):  # A 16-bit-narrowed size is unloadable
      continue
    back = Template.from_bytes(t.to_bytes())
    assert (back.width, back.height, back.minutiae) == (t.width, t.height, t.minutiae)


def test_blank_template_has_no_minutiae() -> None:
  assert Template.from_image(b"\xff" * (384 * 290), 384, 290, 512.0).minutiae == []


def test_cancel_flag_starts_clear_and_stays_set() -> None:
  cancel = Cancel()
  assert not cancel.cancelled
  cancel.cancel()
  cancel.cancel()
  assert cancel.cancelled
  with pytest.raises(AttributeError):
    cancel.cancelled = False  # pyright: ignore[reportAttributeAccessIssue]


def test_an_unset_cancel_changes_nothing() -> None:
  names = {"spiral-lattice", "thick-disc", *(name for name in templates() if name.startswith("ridges-"))}
  for name, pixels, width, height, dpi in synthetic():
    if name in names:
      assert Template.from_image(pixels, width, height, dpi, cancel=Cancel()).to_bytes() == templates()[name].to_bytes(), name
  pool = [templates()[name] for name in sorted(names)]
  for probe in pool:
    plain, flagged = Matcher(probe), Matcher(probe, cancel=Cancel())
    assert [flagged.match(candidate, cancel=Cancel()) for candidate in pool] == [plain.match(candidate) for candidate in pool]


def test_a_set_cancel_stops_each_call() -> None:
  cancel = Cancel()
  cancel.cancel()
  name, pixels, width, height, dpi = synthetic()[0]
  template = templates()[name]
  with pytest.raises(Cancelled, match="the call was cancelled"):
    Template.from_image(pixels, width, height, dpi, cancel=cancel)
  with pytest.raises(Cancelled):
    Matcher(template, cancel=cancel)
  with pytest.raises(Cancelled):
    Matcher(template).match(template, cancel=cancel)


def test_a_cancel_from_another_thread_stops_the_work() -> None:
  # Proves a cancel from another thread stops the work, not where: a set flag also refuses the next call up front.
  # Stopping inside a call is `each_call_stops_at_a_check` in src/cancel.rs.
  template, cancel = templates()["spiral-lattice"], Cancel()
  stopped = threading.Event()

  def run() -> None:
    try:
      while True:
        Matcher(template, cancel=cancel).match(template, cancel=cancel)
    except Cancelled:
      stopped.set()

  worker = threading.Thread(target=run, daemon=True)
  worker.start()
  threading.Timer(0.1, cancel.cancel).start()
  worker.join(5)
  assert not worker.is_alive()
  assert stopped.is_set()
