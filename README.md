# timeclock-afis

Fingerprint template extraction and matching for the timeclock, as a Rust library with Python bindings. It reproduces
SourceAFIS for Java 3.18.1's results: in the parity checks, the same template bytes (apart from the version field) and
bit-identical scores. Two of Java's numeric forms are simplified: sin, cos and pow come from `libm` rather than
HotSpot's intrinsics, and the relative contrast average is a plain sum rather than Java's compensated one. Neither
changed a template or score in those checks; 0.1.0 is the build that is Java-exact by construction.

## Install

Published to a private package index, not PyPI: `uv add` finds it only in a project that configures that index as a
`[[tool.uv.index]]` named `SFTPyPI` (with a `[tool.uv.sources]` entry for `timeclock-afis` if the index is `explicit`).

```sh
uv add timeclock-afis   # Python >=3.14
```

## Python API

```python
from timeclock_afis import Matcher, Template

template = Template.from_image(pixels, width, height, dpi=512.0)  # pixels: bytes, row-major, 1 byte per pixel
data = template.to_bytes()
template = Template.from_bytes(data)  # Java- or port-written; ValueError if invalid
score = Matcher(probe).match(candidate)  # float; the caller applies its own threshold
```

- `pixels` is the raw 8-bit grayscale image. A length other than `width * height` raises `ValueError`, as does a dpi
  outside 20 to 20,000 (`dpi` defaults to 500.0).
- A blank image gives a template with no minutiae, which scores 0 against everything.
- Extraction and matching release the GIL. `Template` is immutable and safe to share across threads.
- A loaded template is ready to match.

### Stopping a call

Python can't stop a thread running inside the extension, so each long call takes a keyword-only `cancel`, a stop flag
any thread can set:

```python
import threading

from timeclock_afis import Cancel, Cancelled

cancel = Cancel()
threading.Timer(2.0, cancel.cancel).start()  # e.g. a time limit
try:
  score = Matcher(probe, cancel=cancel).match(candidate, cancel=cancel)
except Cancelled:
  ...  # stopped; the call's partial work is dropped
```

`Template.from_image`, `Matcher(...)` and `Matcher.match` stop soon after the flag is set, and at once if it already
is. Use one `Cancel` per time limit: a set flag stays set, so it can't be reused once it fires. Without `cancel` a call
runs as before.

## Rust API

`Template::from_image(pixels, width, height, dpi)`, `Template::from_bytes(bytes)` and `Template::to_bytes()` build and
serialise templates. `Matcher::new(&probe)` prepares a probe and `Matcher::score(&candidate)` returns an `f64`.
Fallible calls return `Error` (`Template`, `ImageSize` or `Dpi`).

`with_cancel(&cancel, || ...)` runs any of them under a `Cancel` (`Cancel::new()`, `cancel()`, `is_cancelled()`;
clones share the flag) and returns `Err(Cancelled)` if the flag stops it. The loops check the flag and unwind out of
the work, so the crate needs `panic = "unwind"`; it refuses to build with `abort`.

## Credit

Implements the fingerprint extraction and matching method of SourceAFIS (<https://sourceafis.machinezoo.com/>) by
Robert Važan, version 3.18.1. Not affiliated with or endorsed by SourceAFIS.
