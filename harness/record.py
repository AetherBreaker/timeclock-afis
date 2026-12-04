"""Run the Java recorder (SourceAFIS 3.18.1 on eclipse-temurin:21, in Docker) over the parity data.

Usage: uv run python harness/record.py MODE [MODE ...] [--data DIR] [--scans DIR] [--fixtures DIR] [--ids FILE]

Modes, run in the order given:
  templates          java/templates/<id>.cbor for every scan in scans/index.tsv
  feeds              java/feeds/<id>.zip, the full extractor feed for each id in --ids (default dev.txt, in DIR)
  scores             java/scores.tsv: every scan against pool.txt
  match-feeds        java/match-sample.txt and java/match-feeds/<probe>__<candidate>.zip
  read-check DIR     Java scores the templates in DIR (the port's) against the pool; any difference from scores.tsv fails
  tables, heap       tests/fixtures/tables.json, heap.json (production-free)
  synthetic          tests/fixtures/synthetic/: templates or Java's exception, scores, minutiae keys

--data defaults to <repo>/parity-data, --scans to <data>/scans, --fixtures to <repo>/tests/fixtures.
"""

# Standard library imports
import argparse
import os
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
IMAGE = "timeclock-afis-recorder"
MODES = {"templates", "feeds", "scores", "match-feeds", "read-check", "tables", "heap", "synthetic"}


def main() -> None:
  """Build the recorder image once, then run each mode in its own container."""
  parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
  parser.add_argument("steps", nargs="+", metavar="MODE")
  parser.add_argument("--data", type=Path, default=REPO / "parity-data")
  parser.add_argument("--scans", type=Path)
  parser.add_argument("--fixtures", type=Path, default=REPO / "tests" / "fixtures")
  parser.add_argument("--ids", default="dev.txt", help="id list for feeds, relative to --data")
  args = parser.parse_args()

  runs: list[tuple[str, Path | None]] = []
  steps = iter(args.steps)
  for mode in steps:
    if mode not in MODES:
      parser.error(f"unknown mode {mode!r}")
    check_dir = None
    if mode == "read-check":
      folder = next(steps, None)
      if folder is None or not Path(folder).is_dir():
        parser.error("read-check needs an existing folder")
      check_dir = Path(folder)
    runs.append((mode, check_dir))

  data: Path = args.data.resolve()
  scans: Path = (args.scans or data / "scans").resolve()
  fixtures: Path = args.fixtures.resolve()
  data.mkdir(parents=True, exist_ok=True)
  fixtures.mkdir(parents=True, exist_ok=True)

  # Git Bash rewrites /data-style arguments into Windows paths unless told not to.
  env = {**os.environ, "MSYS_NO_PATHCONV": "1"}
  subprocess.run(["docker", "build", "-t", IMAGE, str(REPO / "harness" / "java")], check=True, env=env)

  mounts = ["-v", f"{data}:/data", "-v", f"{fixtures}:/fixtures"]
  if scans.is_dir():
    mounts += ["-v", f"{scans}:/scans"]
  # On Linux the container would otherwise leave root-owned files in the bind mounts.
  user = [] if sys.platform == "win32" else ["--user", f"{os.getuid()}:{os.getgid()}"]
  for mode, check_dir in runs:
    command = ["docker", "run", "--rm", *user, *mounts]
    extra = ["--scans", "/scans", "--ids", args.ids]
    if check_dir is not None:
      command += ["-v", f"{check_dir.resolve()}:/check:ro"]
      extra = ["/check", *extra]
    result = subprocess.run([*command, IMAGE, mode, *extra], check=False, env=env)
    if result.returncode != 0:
      sys.exit(f"record.py: {mode} failed (exit {result.returncode})")


if __name__ == "__main__":
  main()
