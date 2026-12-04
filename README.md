# timeclock-afis

Fingerprint template extraction and matching for the timeclock, as a Rust library with Python bindings. It reproduces
SourceAFIS for Java 3.18.1 exactly: the same template bytes (apart from the version field) and bit-identical scores.

## Credit

Implements the fingerprint extraction and matching method of SourceAFIS (<https://sourceafis.machinezoo.com/>) by
Robert Važan, version 3.18.1. Not affiliated with or endorsed by SourceAFIS.
