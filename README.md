# timeclock-afis

Fingerprint template extraction and matching for the timeclock, as a Rust library with Python bindings. It reproduces
SourceAFIS for Java 3.18.1 exactly: the same template bytes (apart from the version field) and bit-identical scores.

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

## Rust API

`Template::from_image(pixels, width, height, dpi)`, `Template::from_bytes(bytes)` and `Template::to_bytes()` build and
serialise templates. `Matcher::new(&probe)` prepares a probe and `Matcher::score(&candidate)` returns an `f64`.
Fallible calls return `Error` (`Template`, `ImageSize` or `Dpi`).

## Credit

Implements the fingerprint extraction and matching method of SourceAFIS (<https://sourceafis.machinezoo.com/>) by
Robert Važan, version 3.18.1. Not affiliated with or endorsed by SourceAFIS.
