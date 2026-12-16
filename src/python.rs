//! The `timeclock_afis._native` extension module. Every `Error`, and every int too large for its Rust type, is a
//! `ValueError`; work on pixels and templates runs with the GIL released.

use pyo3::exceptions::{PyOverflowError, PyValueError};
use pyo3::prelude::*;
use pyo3::pybacked::PyBackedBytes;

impl From<crate::Error> for PyErr {
    fn from(error: crate::Error) -> Self {
        PyValueError::new_err(error.to_string())
    }
}

/// A dpi from any real number. An int too large for `f64` becomes an infinity of its sign, which `from_image` rejects
/// with the range check, instead of pyo3's `OverflowError`.
struct Dpi(f64);

impl FromPyObject<'_, '_> for Dpi {
    type Error = PyErr;

    fn extract(dpi: Borrowed<'_, '_, PyAny>) -> PyResult<Self> {
        match dpi.extract::<f64>() {
            Err(error) if error.is_instance_of::<PyOverflowError>(dpi.py()) => {
                Ok(Self(if dpi.lt(0)? {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }))
            }
            result => result.map(Self),
        }
    }
}

#[pyclass(frozen, module = "timeclock_afis")]
struct Template(crate::Template);

#[pymethods]
impl Template {
    #[staticmethod]
    #[pyo3(signature = (pixels, width, height, dpi = Dpi(500.0)))]
    fn from_image(
        py: Python<'_>,
        pixels: PyBackedBytes,
        width: &Bound<'_, PyAny>,
        height: &Bound<'_, PyAny>,
        dpi: Dpi,
    ) -> PyResult<Self> {
        let side = |side: &Bound<'_, PyAny>| {
            side.extract::<u32>().map_err(|error| {
                if error.is_instance_of::<PyOverflowError>(py) {
                    crate::Error::ImageSize(format!("{} pixels for {width}x{height}", pixels.len()))
                        .into()
                } else {
                    error
                }
            })
        };
        let (width, height) = (side(width)?, side(height)?);
        // `PyBackedBytes` holds an immutable `bytes` (or its own copy of a `bytearray`), so reading it detached is safe.
        Ok(Self(py.detach(|| {
            crate::Template::from_image(&pixels, width, height, dpi.0)
        })?))
    }

    #[staticmethod]
    fn from_bytes(py: Python<'_>, data: PyBackedBytes) -> PyResult<Self> {
        Ok(Self(py.detach(|| crate::Template::from_bytes(&data))?))
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.0.to_bytes()
    }

    #[getter]
    fn width(&self) -> i32 {
        self.0.width()
    }

    #[getter]
    fn height(&self) -> i32 {
        self.0.height()
    }

    #[getter]
    fn minutiae(&self) -> Vec<(i32, i32, f32)> {
        self.0.minutiae().collect()
    }
}

// Both classes are `frozen` over `Sync` data, so the detached closures read them while other threads do too.
#[pyclass(frozen, module = "timeclock_afis")]
struct Matcher(crate::Matcher);

#[pymethods]
impl Matcher {
    #[new]
    fn new(py: Python<'_>, probe: &Template) -> Self {
        Self(py.detach(|| crate::Matcher::new(&probe.0)))
    }

    #[pyo3(name = "match")]
    fn score(&self, py: Python<'_>, candidate: &Template) -> f64 {
        py.detach(|| self.0.score(&candidate.0))
    }
}

#[pymodule]
fn _native(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_class::<Template>()?;
    module.add_class::<Matcher>()?;
    Ok(())
}
