"""Export every saved production scan for the parity harness, and draw the dev and pool samples.

Usage: uv run python harness/export.py [--data DIR]   (DIR defaults to <repo>/parity-data, which is gitignored)

Writes scans/index.tsv (id, width, height per line), scans/<id>.raw (8-bit grayscale, row-major), dev.txt and
pool.txt. Biometric data: it stays in the gitignored folder and prints nothing but a count.
"""

# Standard library imports
import argparse
import base64
import csv
import io
import random
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SERVER = "Coolify_Server"
QUERY = r"""COPY (SELECT id, image_width, image_height, translate(encode(image, 'base64'), E'\n', '') FROM fingerprint_scans
      WHERE image IS NOT NULL ORDER BY at) TO STDOUT WITH (FORMAT csv)
"""
SEED = 20261204
DEV_SIZE = 100
POOL_SIZE = 500


def main() -> None:
  """Stream the scans out of the production database's container and write them under the data folder."""
  parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
  parser.add_argument("--data", type=Path, default=REPO / "parity-data")
  data: Path = parser.parse_args().data

  names = subprocess.run(["ssh", SERVER, "docker ps --format '{{.Names}}'"], capture_output=True, text=True, check=True).stdout.split()
  containers = [name for name in names if name.startswith("timeclock-postgres-")]
  if len(containers) != 1:
    sys.exit(f"expected one timeclock-postgres-* container on {SERVER}, found {containers}")
  psql = f"docker exec -i {containers[0]} psql -X -q -v ON_ERROR_STOP=1 -U postgres -d timeclock"

  scans = data / "scans"
  scans.mkdir(parents=True, exist_ok=True)
  # Scans are kept 28 days, so an earlier export can hold ids this one no longer has.
  for stale in scans.glob("*.raw"):
    stale.unlink()

  # One base64 scan (~150 KB at 384x290) exceeds csv's default 128 KiB field limit; sys.maxsize overflows a C long on Windows.
  csv.field_size_limit(2**31 - 1)
  index: list[str] = []
  with subprocess.Popen(["ssh", SERVER, psql], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
    assert proc.stdin is not None
    assert proc.stdout is not None
    proc.stdin.write(QUERY.encode())
    proc.stdin.close()
    for scan_id, width, height, encoded in csv.reader(io.TextIOWrapper(proc.stdout, encoding="ascii", newline="")):
      pixels = base64.b64decode(encoded)
      if len(pixels) != int(width) * int(height):
        sys.exit(f"scan {scan_id}: {len(pixels)} bytes for {width}x{height}")
      (scans / f"{scan_id}.raw").write_bytes(pixels)
      index.append(f"{scan_id}\t{width}\t{height}")
  if proc.returncode != 0:
    sys.exit(f"export failed: psql over ssh exited {proc.returncode}")

  (scans / "index.tsv").write_text("".join(f"{row}\n" for row in index), encoding="utf-8", newline="\n")
  ids = [row.split("\t")[0] for row in index]
  rng = random.Random(SEED)
  for name, size in (("dev.txt", DEV_SIZE), ("pool.txt", POOL_SIZE)):
    sample = rng.sample(ids, min(size, len(ids)))
    (data / name).write_text("".join(f"{scan_id}\n" for scan_id in sample), encoding="utf-8", newline="\n")
  print(f"exported {len(ids)} scans")


if __name__ == "__main__":
  main()
