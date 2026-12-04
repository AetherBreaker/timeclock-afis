"""Full stage-by-stage parity check over every exported scan, and the port's template writer for the cross-read.

Usage: uv run python harness/full_check.py check [--start N]
       uv run python harness/full_check.py write-templates

check: per batch of 200 scans (index.tsv order), Java records the extractor feeds into parity-data/batch/, the
  parity_extract tests compare every stage against them, and the feeds are deleted. Stops at the first failing batch
  with a non-zero exit. --start N resumes at batch N (1-based).
write-templates: writes parity-data/rust-templates/<id>.cbor from timeclock_afis.Template (the Python wheel path);
  then run `record.py read-check parity-data/rust-templates`.
"""

# Standard library imports
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
DATA = REPO / "parity-data"
SCANS = DATA / "scans"
BATCH = DATA / "batch"
BATCH_SIZE = 200
SCAN_DPI = 512.0  # every production scan is extracted at 512 dpi


def scan_index() -> list[tuple[str, int, int]]:
  """Every scan in index.tsv order as (id, width, height)."""
  rows = []
  for line in (SCANS / "index.tsv").read_text().splitlines():
    if line:
      scan_id, width, height = line.split("\t")
      rows.append((scan_id, int(width), int(height)))
  return rows


def check(start: int) -> None:
  """Run the batch loop from batch `start`, exiting non-zero on the first failure."""
  ids = [scan_id for scan_id, _, _ in scan_index()]
  batches = [ids[i : i + BATCH_SIZE] for i in range(0, len(ids), BATCH_SIZE)]
  shutil.rmtree(BATCH, ignore_errors=True)  # leftover from an interrupted run
  env = {**os.environ, "TIMECLOCK_AFIS_DATA": str(BATCH), "TIMECLOCK_AFIS_SCANS": str(SCANS)}
  for number, batch in enumerate(batches, start=1):
    if number < start:
      continue
    BATCH.mkdir(parents=True, exist_ok=True)
    (BATCH / "dev.txt").write_text("".join(f"{scan_id}\n" for scan_id in batch))
    record = [sys.executable, str(REPO / "harness" / "record.py"), "feeds", "--data", str(BATCH), "--scans", str(SCANS)]
    cargo = ["cargo", "test", "--profile", "parity", "--features", "stages", "--test", "parity_extract"]
    passed = (
      subprocess.run(record, check=False).returncode == 0 and subprocess.run(cargo, check=False, env=env, cwd=REPO).returncode == 0
    )
    shutil.rmtree(BATCH / "java" / "feeds", ignore_errors=True)
    print(f"batch {number}/{len(batches)} ({len(batch)} scans): {'pass' if passed else 'FAIL'}", flush=True)
    if not passed:
      sys.exit(1)
  shutil.rmtree(BATCH, ignore_errors=True)


def write_templates() -> None:
  """Write every scan's template through the Python bindings."""
  # First party imports
  from timeclock_afis import Template

  out = DATA / "rust-templates"
  out.mkdir(parents=True, exist_ok=True)
  scans = scan_index()
  for scan_id, width, height in scans:
    pixels = (SCANS / f"{scan_id}.raw").read_bytes()
    (out / f"{scan_id}.cbor").write_bytes(Template.from_image(pixels, width, height, SCAN_DPI).to_bytes())
  print(f"wrote {len(scans)} templates")


def main() -> None:
  """Dispatch the chosen action."""
  parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
  sub = parser.add_subparsers(dest="action", required=True)
  check_parser = sub.add_parser("check")
  check_parser.add_argument("--start", type=int, default=1, help="batch number to resume from")
  sub.add_parser("write-templates")
  args = parser.parse_args()
  if args.action == "check":
    check(args.start)
  else:
    write_templates()


if __name__ == "__main__":
  main()
