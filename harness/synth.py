"""Generate the synthetic regression images: invented ridge patterns and edge cases, never biometric data.

Usage: uv run python harness/synth.py [--out DIR]   (DIR defaults to <repo>/tests/fixtures/synthetic)

Writes <name>.raw.gz (8-bit grey, row-major, gzip with mtime 0) and manifest.json (each entry's file, size and dpi;
`name` where one file is extracted at several dpis). Seeded throughout: a re-run with the numpy pinned in the dev group
(the one that made the committed images) rewrites identical pixels; the `.gz` bytes also depend on the zlib build.
`record.py synthetic` then records Java's outputs for every manifest entry.
"""

# Standard library imports
import argparse
import gzip
import json
from pathlib import Path

# Third party imports
import numpy as np

REPO = Path(__file__).resolve().parent.parent
SEED = 20261204
# Ridge period in pixels at 500 dpi, about a fingertip's ridge spacing.
PERIOD = 9.0
# The longest side whose block-map bounds (side * ceil(side / 15)) fit Java's int; 179,476 to 179,480 wrap only the
# last bound, 179,481 wraps the one before it too.
BLOCK_BOUND_LIMIT = 179_475


def ridge_field(rng: np.random.Generator, spirals: list[tuple[float, float, int]], period: float) -> dict:
  """A finger-coordinate ridge phase: a bent plane wave plus one phase spiral (charge +-1) per point."""
  return {
    "k": 2 * np.pi / period,
    "theta": rng.uniform(0, np.pi),
    "bends": [(rng.uniform(-0.02, 0.02), rng.uniform(-0.02, 0.02), rng.uniform(0, 2 * np.pi), rng.uniform(2, 5)) for _ in range(3)],
    "spirals": spirals,
  }


def render(  # noqa: PLR0917
  rng: np.random.Generator,
  field: dict,
  width: int,
  height: int,
  angle: float = 0.0,
  shift: tuple[float, float] = (0.0, 0.0),
  noise: float = 6.0,
  ellipse: tuple[float, float] = (0.42, 0.45),
) -> np.ndarray:
  """One view of `field`: rotated by `angle` about the image centre and shifted, faded to white outside an ellipse.

  The noise is drawn per 4x4 cell, not per pixel: per-pixel noise would multiply the committed (gzipped) size.
  """
  y, x = np.mgrid[0:height, 0:width].astype(np.float64)
  cx, cy = width / 2, height / 2
  cos, sin = np.cos(angle), np.sin(angle)
  u = cos * (x - cx) - sin * (y - cy) + cx + shift[0]
  v = sin * (x - cx) + cos * (y - cy) + cy + shift[1]
  phase = field["k"] * (u * np.cos(field["theta"]) + v * np.sin(field["theta"]))
  for fu, fv, offset, amplitude in field["bends"]:
    phase += amplitude * np.sin(fu * u + fv * v + offset)
  for sx, sy, charge in field["spirals"]:
    phase += charge * np.arctan2(v - sy, u - sx)
  darkness = 0.5 + 0.5 * np.cos(phase)
  radius = np.hypot((x - cx) / (ellipse[0] * width), (y - cy) / (ellipse[1] * height))
  fade = np.clip((1 - radius) / 0.15, 0, 1)
  cells = rng.normal(0, noise, (height // 4 + 1, width // 4 + 1))
  pixels = 245 - 190 * darkness * fade + cells.repeat(4, 0).repeat(4, 1)[:height, :width]
  return np.clip(np.rint(pixels), 0, 255).astype(np.uint8)


def spread_spirals(rng: np.random.Generator, count: int, width: int, height: int, gap: float) -> list[tuple[float, float, int]]:
  """`count` spirals of alternating charge inside the central part of the image, at least `gap` pixels apart."""
  points: list[tuple[float, float, int]] = []
  while len(points) < count:
    x, y = rng.uniform(0.3, 0.7) * width, rng.uniform(0.3, 0.7) * height
    if all(np.hypot(x - px, y - py) >= gap for px, py, _ in points):
      points.append((x, y, 1 if len(points) % 2 == 0 else -1))
  return points


def images(rng: np.random.Generator) -> list[tuple[str, np.ndarray, list[float]]]:
  """Every image as (file stem, pixels, dpis it is extracted at)."""
  out: list[tuple[str, np.ndarray, list[float]]] = []
  # Six fingers, two views each: the second rotated and shifted, so pairs score as mated, the rest as non-mated.
  for finger in range(6):
    field = ridge_field(rng, spread_spirals(rng, int(rng.integers(2, 7)), 384, 290, 35), PERIOD)
    out.append((f"ridges-{finger}a", render(rng, field, 384, 290), [500]))
    angle, shift = rng.uniform(-0.25, 0.25), (rng.uniform(-25, 25), rng.uniform(-25, 25))
    out.append((f"ridges-{finger}b", render(rng, field, 384, 290, angle, shift), [500]))

  out.extend(
    (
      ("white", np.full((290, 384), 255, np.uint8), [500]),
      ("black", np.zeros((290, 384), np.uint8), [500]),
      ("grey-1x1", np.full((1, 1), 128, np.uint8), [500]),
      ("grey-8x8", np.full((8, 8), 128, np.uint8), [500]),
      ("noise-8x8", rng.integers(0, 256, (8, 8), dtype=np.uint8), [500, 20_000]),
      # Upscaled 25-fold at 20 dpi, to a single pixel at 20,000.
      ("noise-40x31", rng.integers(0, 256, (31, 40), dtype=np.uint8), [20, 500, 20_000]),
      # At 20,000 dpi a side scales by 0.025: 19 rounds to 0 (Java fails), 20 and 25 round to 1.
      ("noise-19x40", rng.integers(0, 256, (40, 19), dtype=np.uint8), [20_000]),
      ("noise-20x20", rng.integers(0, 256, (20, 20), dtype=np.uint8), [20_000]),
      ("noise-25x25", rng.integers(0, 256, (25, 25), dtype=np.uint8), [20_000]),
      # Outside Java's accepted dpi range.
      ("grey-8x8-low-dpi", np.full((8, 8), 128, np.uint8), [19.5]),
    )
  )

  # Ridges coarse enough for 1000 dpi, extracted at 500, 1000 and 20,000 (15x15).
  field = ridge_field(rng, spread_spirals(rng, 4, 600, 600, 60), 2 * PERIOD)
  out.append(("ridges-600", render(rng, field, 600, 600), [500, 1000, 20_000]))

  # A black disc inside the ridges: the mask's vote fills it in and its equalised interior is exactly flat, so it
  # binarises solid, too thick to thin within Java's 26 passes.
  field = ridge_field(rng, spread_spirals(rng, 3, 360, 360, 60), PERIOD)
  disc = render(rng, field, 360, 360, ellipse=(0.47, 0.47))
  y, x = np.mgrid[0:360, 0:360]
  radius = 75
  disc[np.hypot(x - 180, y - 180) < radius] = 0
  out.append(("thick-disc", disc, [500]))

  # A lattice of alternating spirals, each giving a ridge ending and a valley fork: far more minutiae than the
  # 100 Java keeps, spaced beyond the cloud filter's reach, with lattice-equal neighbour distances that tie.
  gap, count = 30, 14
  lattice = [(gap * (i + 0.5), gap * (j + 0.5), 1 if (i + j) % 2 == 0 else -1) for i in range(count) for j in range(count)]
  field = {"k": 2 * np.pi / PERIOD, "theta": 0.3, "bends": [], "spirals": lattice}
  out.append(("spiral-lattice", render(rng, field, gap * count, gap * count, ellipse=(0.48, 0.48)), [500]))

  # Strips either side of Java's block-map int limit, one pixel across so each file stays tiny: the first and last
  # sides where only the last bound wraps, and the first where an earlier one does.
  stripe = (128 + 100 * np.cos(np.arange(BLOCK_BOUND_LIMIT + 6) * 2 * np.pi / PERIOD)).astype(np.uint8)
  for extra in (0, 1, 5, 6):
    side = BLOCK_BOUND_LIMIT + extra
    out.append((f"strip-{side}x1", stripe[np.newaxis, :side], [500]))
  out.append((f"strip-1x{BLOCK_BOUND_LIMIT + 3}", stripe[: BLOCK_BOUND_LIMIT + 3, np.newaxis], [500]))
  # White strips 64 pixels across, wrapping only the last bound, with ridges and spirals in the last 360 pixels: the
  # empty last block sits beside masked blocks, and minutiae survive the inner mask.
  side, across, patch = BLOCK_BOUND_LIMIT + 3, 64, 360
  spirals = [(patch - 40, 32, 1), (patch - 95, 30, -1), (patch - 160, 33, 1), (patch - 230, 31, -1)]
  field = {"k": 2 * np.pi / PERIOD, "theta": 0.0, "bends": [], "spirals": spirals}
  strip = np.full((across, side), 245, np.uint8)
  strip[:, side - patch :] = render(rng, field, patch, across, ellipse=(50, 50))
  out.extend(((f"strip-{side}x{across}", strip, [500]), (f"strip-{across}x{side}", strip.T, [500])))
  return out


def main() -> None:
  """Write every image and the manifest."""
  parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
  parser.add_argument("--out", type=Path, default=REPO / "tests" / "fixtures" / "synthetic")
  out: Path = parser.parse_args().out
  out.mkdir(parents=True, exist_ok=True)

  entries = []
  for stem, pixels, dpis in images(np.random.default_rng(SEED)):
    file = f"{stem}.raw.gz"
    # mtime 0 and no file name in the header, so the bytes depend on the pixels alone.
    with (out / file).open("wb") as raw, gzip.GzipFile(filename="", mode="wb", compresslevel=9, fileobj=raw, mtime=0) as packed:
      packed.write(np.ascontiguousarray(pixels).tobytes())
    height, width = pixels.shape
    for dpi in dpis:
      entry = {"file": file, "width": width, "height": height, "dpi": dpi}
      if len(dpis) > 1:
        entry["name"] = f"{stem}-{dpi:g}dpi"
      entries.append(entry)
  (out / "manifest.json").write_text(json.dumps({"images": entries}, indent=2) + "\n", encoding="utf-8", newline="\n")
  print(f"synth: {len(entries)} manifest entries")


if __name__ == "__main__":
  main()
