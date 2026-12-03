//! Python bindings for `dawn/`: generated from the signatures in `port.rs` by rust-anything.
//! Regenerate with `rust-anything refresh` after changing them.

#![allow(clippy::too_many_arguments)]
// Without the module (a front door links the crate as a plain library) nothing calls these.
#![cfg_attr(not(feature = "python-module"), allow(dead_code, unused_imports))]

use pyo3::prelude::*;

pub mod js;
pub mod port;
pub mod pyconv;
pub mod pynum;

#[allow(unused_imports)]
use pynum::Num;

fn error(message: String) -> PyErr {
    use pyo3::exceptions as e;
    const ORIGINAL_PACKAGES: &[&str] = &["dawn"];
    /// The subclass that prints the message, made once per original class and kept, so every raise
    /// of the class gives the same type. It pickles through `_unpickled_error`, since pickle looks the
    /// name up and finds the original.
    fn printing<'py>(
        py: Python<'py>,
        class: &Bound<'py, pyo3::types::PyType>,
        base_str: &Bound<'py, PyAny>,
    ) -> Option<Bound<'py, pyo3::types::PyType>> {
        static MADE: pyo3::sync::PyOnceLock<Py<pyo3::types::PyDict>> =
            pyo3::sync::PyOnceLock::new();
        let made = MADE
            .get_or_init(py, || pyo3::types::PyDict::new(py).unbind())
            .bind(py);
        if let Ok(Some(found)) = made.get_item(class) {
            return found.cast_into().ok();
        }
        let attrs = pyo3::types::PyDict::new(py);
        attrs.set_item("__str__", base_str).ok()?;
        for key in ["__module__", "__qualname__", "__doc__"] {
            attrs.set_item(key, class.getattr(key).ok()?).ok()?;
        }
        static REDUCE: pyo3::sync::PyOnceLock<Option<Py<PyAny>>> = pyo3::sync::PyOnceLock::new();
        let reduce = REDUCE.get_or_init(py, || {
            let rebuild = NATIVE.get(py)?.bind(py).getattr("_unpickled_error").ok()?;
            let globals = pyo3::types::PyDict::new(py);
            py.run(
                cr"
def make(rebuild):
    def __reduce__(self):
        kind = f'{type(self).__module__}.{type(self).__name__}'
        state = getattr(self, '__dict__', None)
        return (rebuild, (kind, str(self)), state) if state else (rebuild, (kind, str(self)))
    return __reduce__
",
                Some(&globals),
                None,
            )
            .ok()?;
            Some(
                globals
                    .get_item("make")
                    .ok()??
                    .call1((rebuild,))
                    .ok()?
                    .unbind(),
            )
        });
        if let Some(reduce) = reduce {
            attrs.set_item("__reduce__", reduce.bind(py)).ok()?;
        }
        let built = py
            .import("builtins")
            .ok()?
            .getattr("type")
            .ok()?
            .call1((class.name().ok()?, (class,), attrs))
            .ok()?;
        let kept = made
            .call_method1("setdefault", (class, &built))
            .unwrap_or(built);
        kept.cast_into().ok()
    }
    /// The class made without running its `__init__`, for a constructor that takes other arguments
    /// than the message (or none): `__new__` keeps the message as the exception's `args`. A class
    /// whose own `__str__` reads what its `__init__` would have set is raised through a subclass of
    /// the same name and module that prints the message, so `except` on the class still catches it.
    fn without_init<'py>(
        py: Python<'py>,
        class: &Bound<'py, pyo3::types::PyType>,
        text: &str,
    ) -> Option<Bound<'py, PyAny>> {
        let builtins = py.import("builtins").ok()?;
        let base_str = builtins
            .getattr("BaseException")
            .ok()?
            .getattr("__str__")
            .ok()?;
        let target = if class.getattr("__str__").ok()?.is(&base_str) {
            class.clone()
        } else {
            printing(py, class, &base_str)?
        };
        let value = target.call_method1("__new__", (&target, text)).ok()?;
        // A `__new__` of the class's own may hand back another object: leave that one alone.
        if !value.is_instance(class).ok()? {
            return None;
        }
        // It may also drop its arguments: the message goes in `args` either way, through
        // `BaseException.args` itself, since the class may override `__setattr__`.
        builtins
            .getattr("BaseException")
            .ok()?
            .getattr("args")
            .ok()?
            .call_method1("__set__", (&value, (text,)))
            .ok()?;
        Some(value)
    }
    /// `Err("Kind: text")` for a `Kind` the match below does not know: a built-in exception's name or
    /// `package.module.Class`, called with the text, or made without its `__init__` when that takes
    /// other arguments. None when it names no `Exception` subclass or no instance can be made.
    fn named_error(kind: &str, text: &str) -> Option<PyErr> {
        Python::attach(|py| {
            // Each dotted part must be a Python identifier, by Python's own rules (`str.isidentifier`).
            let identifier = |part: &str| {
                pyo3::types::PyString::new(py, part)
                    .call_method0("isidentifier")
                    .and_then(|ok| ok.extract::<bool>())
                    .unwrap_or(false)
            };
            if !kind.split('.').all(identifier) {
                return None;
            }
            let (module, name) = kind.rsplit_once('.').unwrap_or(("builtins", kind));
            let target_mod = if module == "builtins" {
                py.import("builtins").ok()?.into_any()
            } else {
                let sys_modules = py.import("sys").ok()?.getattr("modules").ok()?;
                let top = module.split('.').next().unwrap_or(module);
                match sys_modules.get_item(module) {
                    Ok(loaded) => loaded,
                    Err(_) if ORIGINAL_PACKAGES.contains(&top) => {
                        py.import(module).ok()?.into_any()
                    }
                    Err(_) => return None,
                }
            };
            let class = target_mod.getattr(name).ok()?;
            let class = class.cast_into::<pyo3::types::PyType>().ok()?;
            if !class
                .is_subclass_of::<pyo3::exceptions::PyException>()
                .ok()?
            {
                return None;
            }
            let value = match class.call1((text,)) {
                Ok(value) if value.is_instance(&class).ok()? => value,
                _ => without_init(py, &class, text)?,
            };
            Some(PyErr::from_value(value))
        })
    }
    let (kind, text) = message.split_once(": ").unwrap_or(("", message.as_str()));
    let text = text.to_string();
    match kind {
        "TypeError" => e::PyTypeError::new_err(text),
        "KeyError" => e::PyKeyError::new_err(text),
        "IndexError" => e::PyIndexError::new_err(text),
        "OverflowError" => e::PyOverflowError::new_err(text),
        "ZeroDivisionError" => e::PyZeroDivisionError::new_err(text),
        "AttributeError" => e::PyAttributeError::new_err(text),
        "RuntimeError" => e::PyRuntimeError::new_err(text),
        "NotImplementedError" => e::PyNotImplementedError::new_err(text),
        "LookupError" => e::PyLookupError::new_err(text),
        "ArithmeticError" => e::PyArithmeticError::new_err(text),
        "UnicodeError" => e::PyUnicodeError::new_err(text),
        "ValueError" => e::PyValueError::new_err(text),
        _ => named_error(kind, &text).unwrap_or_else(|| e::PyValueError::new_err(message)),
    }
}

/// The native module, kept so `error()` can name `_unpickled_error` for pickle.
static NATIVE: pyo3::sync::PyOnceLock<Py<PyModule>> = pyo3::sync::PyOnceLock::new();

/// What unpickling (or copying) an error of an original class calls: the error `error()` raises
/// for `kind: text`.
#[pyfunction]
#[pyo3(name = "_unpickled_error")]
fn unpickled_error(py: Python<'_>, kind: &str, text: &str) -> Py<PyAny> {
    error(format!("{kind}: {text}"))
        .value(py)
        .clone()
        .into_any()
        .unbind()
}

mod py_str {
    use pyo3::prelude::*;
    use pyo3::types::PyString;

    fn lone(obj: &Bound<'_, PyAny>) -> bool {
        obj.is_instance_of::<PyString>() && obj.extract::<String>().is_err()
    }

    fn refused(name: &str) -> PyErr {
        pyo3::exceptions::PyTypeError::new_err(format!(
            "argument '{name}': str holds a lone surrogate, which a Rust String cannot hold"
        ))
    }

    #[allow(dead_code)]
    fn one(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<String> {
        obj.extract::<String>()
            .map_err(|e| if lone(obj) { refused(name) } else { e })
    }

    #[allow(dead_code)]
    fn optional(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<Option<String>> {
        if obj.is_none() {
            Ok(None)
        } else {
            one(obj, name).map(Some)
        }
    }

    #[allow(dead_code)]
    fn list(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<Vec<String>> {
        obj.extract::<Vec<String>>().map_err(|e| {
            let holds_lone = !obj.is_instance_of::<PyString>()
                && obj
                    .try_iter()
                    .is_ok_and(|items| items.flatten().any(|x| lone(&x)));
            if holds_lone { refused(name) } else { e }
        })
    }

    pub fn one_align(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "align")
    }
}

fn mix_inner(
    a: Bound<'_, PyAny>,
    b: Bound<'_, PyAny>,
    t: f64,
) -> Result<serde_json::Value, String> {
    let a: serde_json::Value = crate::pyconv::FromPy::from_py(&a)?;
    let b: serde_json::Value = crate::pyconv::FromPy::from_py(&b)?;
    let out = port::mix(a, b, t)?;
    Ok(out)
}

/// `mix`.
#[pyfunction]
#[pyo3(name = "mix", signature = (a, b, t))]
fn mix(py: Python<'_>, a: Bound<'_, PyAny>, b: Bound<'_, PyAny>, t: f64) -> PyResult<Py<PyAny>> {
    mix_inner(a, b, t)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn lum_inner(c: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let c: serde_json::Value = crate::pyconv::FromPy::from_py(&c)?;
    let out = port::lum(c)?;
    Ok(out)
}

/// `lum`.
#[pyfunction]
#[pyo3(name = "lum", signature = (c))]
fn lum(py: Python<'_>, c: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    lum_inner(c)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn orange_inner(c: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let c: serde_json::Value = crate::pyconv::FromPy::from_py(&c)?;
    let out = port::orange(c)?;
    Ok(out)
}

/// `orange`.
#[pyfunction]
#[pyo3(name = "orange", signature = (c))]
fn orange(py: Python<'_>, c: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    orange_inner(c)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn sat_inner(c: Bound<'_, PyAny>, k: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let c: serde_json::Value = crate::pyconv::FromPy::from_py(&c)?;
    let k: serde_json::Value = crate::pyconv::FromPy::from_py(&k)?;
    let out = port::sat(c, k)?;
    Ok(out)
}

/// `sat`.
#[pyfunction]
#[pyo3(name = "sat", signature = (c, k))]
fn sat(py: Python<'_>, c: Bound<'_, PyAny>, k: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    sat_inner(c, k)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn desat_inner(c: Bound<'_, PyAny>, k: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let c: serde_json::Value = crate::pyconv::FromPy::from_py(&c)?;
    let k: serde_json::Value = crate::pyconv::FromPy::from_py(&k)?;
    let out = port::desat(c, k)?;
    Ok(out)
}

/// `desat`.
#[pyfunction]
#[pyo3(name = "desat", signature = (c, k))]
fn desat(py: Python<'_>, c: Bound<'_, PyAny>, k: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    desat_inner(c, k)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn sky_colors_inner(hour: f64) -> Result<serde_json::Value, String> {
    let out = port::sky_colors(hour)?;
    Ok(out)
}

/// `sky_colors`.
#[pyfunction]
#[pyo3(name = "sky_colors", signature = (hour))]
fn sky_colors(py: Python<'_>, hour: f64) -> PyResult<Py<PyAny>> {
    sky_colors_inner(hour)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn temp_color_inner(c: f64) -> Result<serde_json::Value, String> {
    let out = port::temp_color(c)?;
    Ok(out)
}

/// `temp_color`.
#[pyfunction]
#[pyo3(name = "temp_color", signature = (c))]
fn temp_color(py: Python<'_>, c: f64) -> PyResult<Py<PyAny>> {
    temp_color_inner(c)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn cw_inner(ch: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let ch: serde_json::Value = crate::pyconv::FromPy::from_py(&ch)?;
    let out = port::cw(ch)?;
    Ok(out)
}

/// `cw`.
#[pyfunction]
#[pyo3(name = "cw", signature = (ch))]
fn cw(py: Python<'_>, ch: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    cw_inner(ch)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn str_width_inner(s: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let s: serde_json::Value = crate::pyconv::FromPy::from_py(&s)?;
    let out = port::str_width(s)?;
    Ok(out)
}

/// `str_width`.
#[pyfunction]
#[pyo3(name = "str_width", signature = (s))]
fn str_width(py: Python<'_>, s: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    str_width_inner(s)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn clip_inner(s: Bound<'_, PyAny>, width: f64) -> Result<serde_json::Value, String> {
    let s: serde_json::Value = crate::pyconv::FromPy::from_py(&s)?;
    let out = port::clip(s, width)?;
    Ok(out)
}

/// `clip`.
#[pyfunction]
#[pyo3(name = "clip", signature = (s, width))]
fn clip(py: Python<'_>, s: Bound<'_, PyAny>, width: f64) -> PyResult<Py<PyAny>> {
    clip_inner(s, width)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn pad_inner(
    s: Bound<'_, PyAny>,
    width: Bound<'_, PyAny>,
    align: String,
) -> Result<serde_json::Value, String> {
    let s: serde_json::Value = crate::pyconv::FromPy::from_py(&s)?;
    let width: serde_json::Value = crate::pyconv::FromPy::from_py(&width)?;
    let out = port::pad(s, width, align)?;
    Ok(out)
}

/// `pad`.
#[pyfunction]
#[pyo3(name = "pad", signature = (s, width, align=String::from("<")))]
fn pad(
    py: Python<'_>,
    s: Bound<'_, PyAny>,
    width: Bound<'_, PyAny>,
    #[pyo3(from_py_with = crate::py_str::one_align)] align: String,
) -> PyResult<Py<PyAny>> {
    pad_inner(s, width, align)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn big_text_inner(
    s: Bound<'_, PyAny>,
    scale: Bound<'_, PyAny>,
) -> Result<serde_json::Value, String> {
    let s: serde_json::Value = crate::pyconv::FromPy::from_py(&s)?;
    let scale: serde_json::Value = crate::pyconv::FromPy::from_py(&scale)?;
    let out = port::big_text(s, scale)?;
    Ok(out)
}

/// `big_text`.
#[pyfunction]
#[pyo3(name = "big_text", signature = (s, scale))]
fn big_text(py: Python<'_>, s: Bound<'_, PyAny>, scale: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    big_text_inner(s, scale)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn http_json_inner(
    py: Python<'_>,
    url: Bound<'_, PyAny>,
    timeout: i64,
) -> Result<serde_json::Value, String> {
    let url: serde_json::Value = crate::pyconv::FromPy::from_py(&url)?;
    let out = port::http_json(py, url, timeout)?;
    Ok(out)
}

/// `http_json`.
#[pyfunction]
#[pyo3(name = "http_json", signature = (url, timeout=10))]
fn http_json(py: Python<'_>, url: Bound<'_, PyAny>, timeout: i64) -> PyResult<Py<PyAny>> {
    http_json_inner(py, url, timeout)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn locate_inner(py: Python<'_>, city: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let city: serde_json::Value = crate::pyconv::FromPy::from_py(&city)?;
    let out = port::locate(py, city)?;
    Ok(out)
}

/// `locate`.
#[pyfunction]
#[pyo3(name = "locate", signature = (city))]
fn locate(py: Python<'_>, city: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    locate_inner(py, city)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn fetch_weather_inner(
    py: Python<'_>,
    lat: Bound<'_, PyAny>,
    lon: Bound<'_, PyAny>,
) -> Result<serde_json::Value, String> {
    let lat: serde_json::Value = crate::pyconv::FromPy::from_py(&lat)?;
    let lon: serde_json::Value = crate::pyconv::FromPy::from_py(&lon)?;
    let out = port::fetch_weather(py, lat, lon)?;
    Ok(out)
}

/// `fetch_weather`.
#[pyfunction]
#[pyo3(name = "fetch_weather", signature = (lat, lon))]
fn fetch_weather(
    py: Python<'_>,
    lat: Bound<'_, PyAny>,
    lon: Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    fetch_weather_inner(py, lat, lon)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn make_fft_inner(n: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let n: serde_json::Value = crate::pyconv::FromPy::from_py(&n)?;
    let out = port::make_fft(n)?;
    Ok(out)
}

/// `make_fft`.
#[pyfunction]
#[pyo3(name = "make_fft", signature = (n))]
fn make_fft(py: Python<'_>, n: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    make_fft_inner(n)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn parse_cputime_inner(s: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let s: serde_json::Value = crate::pyconv::FromPy::from_py(&s)?;
    let out = port::parse_cputime(s)?;
    Ok(out)
}

/// `parse_cputime`.
#[pyfunction]
#[pyo3(name = "parse_cputime", signature = (s))]
fn parse_cputime(py: Python<'_>, s: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    parse_cputime_inner(s)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn parse_ps_darwin_inner(text: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let text: serde_json::Value = crate::pyconv::FromPy::from_py(&text)?;
    let out = port::parse_ps_darwin(text)?;
    Ok(out)
}

/// `parse_ps_darwin`.
#[pyfunction]
#[pyo3(name = "parse_ps_darwin", signature = (text))]
fn parse_ps_darwin(py: Python<'_>, text: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    parse_ps_darwin_inner(text)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn parse_vm_stat_inner(text: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let text: serde_json::Value = crate::pyconv::FromPy::from_py(&text)?;
    let out = port::parse_vm_stat(text)?;
    Ok(out)
}

/// `parse_vm_stat`.
#[pyfunction]
#[pyo3(name = "parse_vm_stat", signature = (text))]
fn parse_vm_stat(py: Python<'_>, text: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    parse_vm_stat_inner(text)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn darwin_cpu_ticks_inner() -> Result<serde_json::Value, String> {
    let out = port::darwin_cpu_ticks()?;
    Ok(out)
}

/// `darwin_cpu_ticks`.
#[pyfunction]
#[pyo3(name = "darwin_cpu_ticks", signature = ())]
fn darwin_cpu_ticks(py: Python<'_>) -> PyResult<Py<PyAny>> {
    darwin_cpu_ticks_inner()
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn run_text_inner(cmd: Bound<'_, PyAny>, timeout: i64) -> Result<serde_json::Value, String> {
    let cmd: serde_json::Value = crate::pyconv::FromPy::from_py(&cmd)?;
    let out = port::run_text(cmd, timeout)?;
    Ok(out)
}

/// `run_text`.
#[pyfunction]
#[pyo3(name = "run_text", signature = (cmd, timeout=5))]
fn run_text(py: Python<'_>, cmd: Bound<'_, PyAny>, timeout: i64) -> PyResult<Py<PyAny>> {
    run_text_inner(cmd, timeout)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn app_name_inner(raw: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let raw: serde_json::Value = crate::pyconv::FromPy::from_py(&raw)?;
    let out = port::app_name(raw)?;
    Ok(out)
}

/// `app_name`.
#[pyfunction]
#[pyo3(name = "app_name", signature = (raw))]
fn app_name(py: Python<'_>, raw: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    app_name_inner(raw)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn clean_text_inner(s: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let s: serde_json::Value = crate::pyconv::FromPy::from_py(&s)?;
    let out = port::clean_text(s)?;
    Ok(out)
}

/// `clean_text`.
#[pyfunction]
#[pyo3(name = "clean_text", signature = (s))]
fn clean_text(py: Python<'_>, s: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    clean_text_inner(s)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn current_inner(self_: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let self_: serde_json::Value = crate::pyconv::FromPy::from_py(&self_)?;
    let out = port::current(self_)?;
    Ok(out)
}

/// `current`.
#[pyfunction]
#[pyo3(name = "current", signature = (self_))]
fn current(py: Python<'_>, self_: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    current_inner(self_)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn position_inner(p: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let p: serde_json::Value = crate::pyconv::FromPy::from_py(&p)?;
    let out = port::position(p)?;
    Ok(out)
}

/// `position`.
#[pyfunction]
#[pyo3(name = "position", signature = (p))]
fn position(py: Python<'_>, p: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    position_inner(p)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn loop_inner(py: Python<'_>, self_: Bound<'_, PyAny>) -> Result<Py<PyAny>, String> {
    let mut self_: serde_json::Value = crate::pyconv::FromPy::from_py(&self_)?;
    let (ret, failure): (Py<PyAny>, Option<String>) = match port::r#loop(&mut self_) {
        Ok(_) => (py.None(), None),
        Err(e) => (py.None(), Some(e)),
    };
    let after: Vec<Py<PyAny>> =
        vec![crate::pyconv::ToPy::into_py(self_, py).map_err(|e| e.to_string())?];
    let exception: Py<PyAny> = match failure {
        Some(e) => error(e).into_value(py).into_any(),
        None => py.None(),
    };
    let items = [
        ret,
        pyo3::types::PyList::new(py, after)
            .map_err(|e| e.to_string())?
            .into_any()
            .unbind(),
        pyo3::types::PyString::new(py, "").into_any().unbind(),
        exception,
    ];
    pyo3::types::PyTuple::new(py, items)
        .map(|t| t.into_any().unbind())
        .map_err(|e| e.to_string())
}

/// `loop`.
#[pyfunction]
#[pyo3(name = "loop", signature = (self_))]
fn r#loop(py: Python<'_>, self_: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    loop_inner(py, self_).map_err(error)
}

fn parse_lrc_inner(text: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let text: serde_json::Value = crate::pyconv::FromPy::from_py(&text)?;
    let out = port::parse_lrc(text)?;
    Ok(out)
}

/// `parse_lrc`.
#[pyfunction]
#[pyo3(name = "parse_lrc", signature = (text))]
fn parse_lrc(py: Python<'_>, text: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    parse_lrc_inner(text)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn lrclib_json_inner(
    py: Python<'_>,
    path: Bound<'_, PyAny>,
    params: Bound<'_, PyAny>,
    timeout: i64,
) -> Result<serde_json::Value, String> {
    let path: serde_json::Value = crate::pyconv::FromPy::from_py(&path)?;
    let params: serde_json::Value = crate::pyconv::FromPy::from_py(&params)?;
    let out = port::lrclib_json(py, path, params, timeout)?;
    Ok(out)
}

/// `lrclib_json`.
#[pyfunction]
#[pyo3(name = "lrclib_json", signature = (path, params, timeout=8))]
fn lrclib_json(
    py: Python<'_>,
    path: Bound<'_, PyAny>,
    params: Bound<'_, PyAny>,
    timeout: i64,
) -> PyResult<Py<PyAny>> {
    lrclib_json_inner(py, path, params, timeout)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn fetch_lyrics_inner(
    py: Python<'_>,
    artist: Bound<'_, PyAny>,
    title: Bound<'_, PyAny>,
    album: Bound<'_, PyAny>,
    duration: f64,
) -> Result<serde_json::Value, String> {
    let artist: serde_json::Value = crate::pyconv::FromPy::from_py(&artist)?;
    let title: serde_json::Value = crate::pyconv::FromPy::from_py(&title)?;
    let album: serde_json::Value = crate::pyconv::FromPy::from_py(&album)?;
    let out = port::fetch_lyrics(py, artist, title, album, duration)?;
    Ok(out)
}

/// `fetch_lyrics`.
#[pyfunction]
#[pyo3(name = "fetch_lyrics", signature = (artist, title, album, duration))]
fn fetch_lyrics(
    py: Python<'_>,
    artist: Bound<'_, PyAny>,
    title: Bound<'_, PyAny>,
    album: Bound<'_, PyAny>,
    duration: f64,
) -> PyResult<Py<PyAny>> {
    fetch_lyrics_inner(py, artist, title, album, duration)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn track_of_inner(p: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let p: serde_json::Value = crate::pyconv::FromPy::from_py(&p)?;
    let out = port::track_of(p)?;
    Ok(out)
}

/// `track_of`.
#[pyfunction]
#[pyo3(name = "track_of", signature = (p))]
fn track_of(py: Python<'_>, p: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    track_of_inner(p)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn track_key_inner(track: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let track: serde_json::Value = crate::pyconv::FromPy::from_py(&track)?;
    let out = port::track_key(track)?;
    Ok(out)
}

/// `track_key`.
#[pyfunction]
#[pyo3(name = "track_key", signature = (track))]
fn track_key(py: Python<'_>, track: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    track_key_inner(track)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn worker_inner(
    py: Python<'_>,
    st: Bound<'_, PyAny>,
    city: Bound<'_, PyAny>,
) -> Result<Py<PyAny>, String> {
    let mut st: serde_json::Value = crate::pyconv::FromPy::from_py(&st)?;
    let city: serde_json::Value = crate::pyconv::FromPy::from_py(&city)?;
    let (ret, failure): (Py<PyAny>, Option<String>) = match port::worker(&mut st, city) {
        Ok(_) => (py.None(), None),
        Err(e) => (py.None(), Some(e)),
    };
    let after: Vec<Py<PyAny>> =
        vec![crate::pyconv::ToPy::into_py(st, py).map_err(|e| e.to_string())?];
    let exception: Py<PyAny> = match failure {
        Some(e) => error(e).into_value(py).into_any(),
        None => py.None(),
    };
    let items = [
        ret,
        pyo3::types::PyList::new(py, after)
            .map_err(|e| e.to_string())?
            .into_any()
            .unbind(),
        pyo3::types::PyString::new(py, "").into_any().unbind(),
        exception,
    ];
    pyo3::types::PyTuple::new(py, items)
        .map(|t| t.into_any().unbind())
        .map_err(|e| e.to_string())
}

/// `worker`.
#[pyfunction]
#[pyo3(name = "worker", signature = (st, city))]
fn worker(py: Python<'_>, st: Bound<'_, PyAny>, city: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    worker_inner(py, st, city).map_err(error)
}

fn local_now_inner(st: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let st: serde_json::Value = crate::pyconv::FromPy::from_py(&st)?;
    let out = port::local_now(st)?;
    Ok(out)
}

/// `local_now`.
#[pyfunction]
#[pyo3(name = "local_now", signature = (st))]
fn local_now(py: Python<'_>, st: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    local_now_inner(st)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn sgr_inner(key: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let key: serde_json::Value = crate::pyconv::FromPy::from_py(&key)?;
    let out = port::sgr(key)?;
    Ok(out)
}

/// `sgr`.
#[pyfunction]
#[pyo3(name = "sgr", signature = (key))]
fn sgr(py: Python<'_>, key: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    sgr_inner(key)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn paint_inner(
    grid: Bound<'_, PyAny>,
    prev: Bound<'_, PyAny>,
) -> Result<serde_json::Value, String> {
    let grid: serde_json::Value = crate::pyconv::FromPy::from_py(&grid)?;
    let prev: serde_json::Value = crate::pyconv::FromPy::from_py(&prev)?;
    let out = port::paint(grid, prev)?;
    Ok(out)
}

/// `paint`.
#[pyfunction]
#[pyo3(name = "paint", signature = (grid, prev))]
fn paint(py: Python<'_>, grid: Bound<'_, PyAny>, prev: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    paint_inner(grid, prev)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn draw_santa_inner(
    py: Python<'_>,
    fr: Bound<'_, PyAny>,
    santa: Bound<'_, PyAny>,
    t: f64,
) -> Result<Py<PyAny>, String> {
    let mut fr: serde_json::Value = crate::pyconv::FromPy::from_py(&fr)?;
    let santa: serde_json::Value = crate::pyconv::FromPy::from_py(&santa)?;
    let (ret, failure): (Py<PyAny>, Option<String>) = match port::draw_santa(&mut fr, santa, t) {
        Ok(_) => (py.None(), None),
        Err(e) => (py.None(), Some(e)),
    };
    let after: Vec<Py<PyAny>> =
        vec![crate::pyconv::ToPy::into_py(fr, py).map_err(|e| e.to_string())?];
    let exception: Py<PyAny> = match failure {
        Some(e) => error(e).into_value(py).into_any(),
        None => py.None(),
    };
    let items = [
        ret,
        pyo3::types::PyList::new(py, after)
            .map_err(|e| e.to_string())?
            .into_any()
            .unbind(),
        pyo3::types::PyString::new(py, "").into_any().unbind(),
        exception,
    ];
    pyo3::types::PyTuple::new(py, items)
        .map(|t| t.into_any().unbind())
        .map_err(|e| e.to_string())
}

/// `draw_santa`.
#[pyfunction]
#[pyo3(name = "draw_santa", signature = (fr, santa, t))]
fn draw_santa(
    py: Python<'_>,
    fr: Bound<'_, PyAny>,
    santa: Bound<'_, PyAny>,
    t: f64,
) -> PyResult<Py<PyAny>> {
    draw_santa_inner(py, fr, santa, t).map_err(error)
}

fn seg_inner(
    text: Bound<'_, PyAny>,
    fg: Option<Bound<'_, PyAny>>,
    bold: bool,
) -> Result<serde_json::Value, String> {
    let text: serde_json::Value = crate::pyconv::FromPy::from_py(&text)?;
    let fg: Option<serde_json::Value> = match &fg {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let out = port::seg(text, fg, bold)?;
    Ok(out)
}

/// `seg`.
#[pyfunction]
#[pyo3(name = "seg", signature = (text, fg=None, bold=false))]
fn seg(
    py: Python<'_>,
    text: Bound<'_, PyAny>,
    #[pyo3(from_py_with = crate::pyconv::given)] fg: Option<Bound<'_, PyAny>>,
    bold: bool,
) -> PyResult<Py<PyAny>> {
    seg_inner(text, fg, bold)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn width_of_inner(segs: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let segs: serde_json::Value = crate::pyconv::FromPy::from_py(&segs)?;
    let out = port::width_of(segs)?;
    Ok(out)
}

/// `width_of`.
#[pyfunction]
#[pyo3(name = "width_of", signature = (segs))]
fn width_of(py: Python<'_>, segs: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    width_of_inner(segs)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn fmt_temp_inner(
    c: Bound<'_, PyAny>,
    units: Bound<'_, PyAny>,
    unit_label: bool,
) -> Result<serde_json::Value, String> {
    let c: serde_json::Value = crate::pyconv::FromPy::from_py(&c)?;
    let units: serde_json::Value = crate::pyconv::FromPy::from_py(&units)?;
    let out = port::fmt_temp(c, units, unit_label)?;
    Ok(out)
}

/// `fmt_temp`.
#[pyfunction]
#[pyo3(name = "fmt_temp", signature = (c, units, unit_label=false))]
fn fmt_temp(
    py: Python<'_>,
    c: Bound<'_, PyAny>,
    units: Bound<'_, PyAny>,
    unit_label: bool,
) -> PyResult<Py<PyAny>> {
    fmt_temp_inner(c, units, unit_label)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn fmt_wind_inner(kmh: f64, units: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let units: serde_json::Value = crate::pyconv::FromPy::from_py(&units)?;
    let out = port::fmt_wind(kmh, units)?;
    Ok(out)
}

/// `fmt_wind`.
#[pyfunction]
#[pyo3(name = "fmt_wind", signature = (kmh, units))]
fn fmt_wind(py: Python<'_>, kmh: f64, units: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    fmt_wind_inner(kmh, units)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn build_lines_inner(
    st: Bound<'_, PyAny>,
    now: Bound<'_, PyAny>,
    w: f64,
    cfg: Bound<'_, PyAny>,
    big: Bound<'_, PyAny>,
    days: f64,
    footer: f64,
    icon: Bound<'_, PyAny>,
) -> Result<serde_json::Value, String> {
    let st: serde_json::Value = crate::pyconv::FromPy::from_py(&st)?;
    let now: serde_json::Value = crate::pyconv::FromPy::from_py(&now)?;
    let cfg: serde_json::Value = crate::pyconv::FromPy::from_py(&cfg)?;
    let big: serde_json::Value = crate::pyconv::FromPy::from_py(&big)?;
    let icon: serde_json::Value = crate::pyconv::FromPy::from_py(&icon)?;
    let out = port::build_lines(st, now, w, cfg, big, days, footer, icon)?;
    Ok(out)
}

/// `build_lines`.
#[pyfunction]
#[pyo3(name = "build_lines", signature = (st, now, w, cfg, big, days, footer, icon))]
fn build_lines(
    py: Python<'_>,
    st: Bound<'_, PyAny>,
    now: Bound<'_, PyAny>,
    w: f64,
    cfg: Bound<'_, PyAny>,
    big: Bound<'_, PyAny>,
    days: f64,
    footer: f64,
    icon: Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    build_lines_inner(st, now, w, cfg, big, days, footer, icon)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn ramp_inner(f: f64) -> Result<serde_json::Value, String> {
    let out = port::ramp(f)?;
    Ok(out)
}

/// `ramp`.
#[pyfunction]
#[pyo3(name = "ramp", signature = (f))]
fn ramp(py: Python<'_>, f: f64) -> PyResult<Py<PyAny>> {
    ramp_inner(f)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn gauge_inner(
    label: Bound<'_, PyAny>,
    frac: f64,
    text: Bound<'_, PyAny>,
    width: i64,
) -> Result<serde_json::Value, String> {
    let label: serde_json::Value = crate::pyconv::FromPy::from_py(&label)?;
    let text: serde_json::Value = crate::pyconv::FromPy::from_py(&text)?;
    let out = port::gauge(label, frac, text, width)?;
    Ok(out)
}

/// `gauge`.
#[pyfunction]
#[pyo3(name = "gauge", signature = (label, frac, text, width=28))]
fn gauge(
    py: Python<'_>,
    label: Bound<'_, PyAny>,
    frac: f64,
    text: Bound<'_, PyAny>,
    width: i64,
) -> PyResult<Py<PyAny>> {
    gauge_inner(label, frac, text, width)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn human_inner(b: f64) -> Result<serde_json::Value, String> {
    let out = port::human(b)?;
    Ok(out)
}

/// `human`.
#[pyfunction]
#[pyo3(name = "human", signature = (b))]
fn human(py: Python<'_>, b: f64) -> PyResult<Py<PyAny>> {
    human_inner(b)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn fmt_up_inner(sec: f64) -> Result<serde_json::Value, String> {
    let out = port::fmt_up(sec)?;
    Ok(out)
}

/// `fmt_up`.
#[pyfunction]
#[pyo3(name = "fmt_up", signature = (sec))]
fn fmt_up(py: Python<'_>, sec: f64) -> PyResult<Py<PyAny>> {
    fmt_up_inner(sec)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn panel_title_inner(label: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let label: serde_json::Value = crate::pyconv::FromPy::from_py(&label)?;
    let out = port::panel_title(label)?;
    Ok(out)
}

/// `panel_title`.
#[pyfunction]
#[pyo3(name = "panel_title", signature = (label))]
fn panel_title(py: Python<'_>, label: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    panel_title_inner(label)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn shrink_inner(
    py: Python<'_>,
    lines: Bound<'_, PyAny>,
    h: Bound<'_, PyAny>,
) -> Result<Py<PyAny>, String> {
    let mut lines: serde_json::Value = crate::pyconv::FromPy::from_py(&lines)?;
    let h: serde_json::Value = crate::pyconv::FromPy::from_py(&h)?;
    let (ret, failure): (Py<PyAny>, Option<String>) = match port::shrink(&mut lines, h) {
        Ok(out) => (
            crate::pyconv::ToPy::into_py(out, py).map_err(|e| e.to_string())?,
            None,
        ),
        Err(e) => (py.None(), Some(e)),
    };
    let after: Vec<Py<PyAny>> =
        vec![crate::pyconv::ToPy::into_py(lines, py).map_err(|e| e.to_string())?];
    let exception: Py<PyAny> = match failure {
        Some(e) => error(e).into_value(py).into_any(),
        None => py.None(),
    };
    let items = [
        ret,
        pyo3::types::PyList::new(py, after)
            .map_err(|e| e.to_string())?
            .into_any()
            .unbind(),
        pyo3::types::PyString::new(py, "").into_any().unbind(),
        exception,
    ];
    pyo3::types::PyTuple::new(py, items)
        .map(|t| t.into_any().unbind())
        .map_err(|e| e.to_string())
}

/// `shrink`.
#[pyfunction]
#[pyo3(name = "shrink", signature = (lines, h))]
fn shrink(py: Python<'_>, lines: Bound<'_, PyAny>, h: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    shrink_inner(py, lines, h).map_err(error)
}

fn fill_inner(segs: Bound<'_, PyAny>) -> Result<serde_json::Value, String> {
    let segs: serde_json::Value = crate::pyconv::FromPy::from_py(&segs)?;
    let out = port::fill(segs)?;
    Ok(out)
}

/// `fill`.
#[pyfunction]
#[pyo3(name = "fill", signature = (segs))]
fn fill(py: Python<'_>, segs: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    fill_inner(segs)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn build_proc_lines_inner(
    sm: Bound<'_, PyAny>,
    h: f64,
    cfg: Bound<'_, PyAny>,
) -> Result<serde_json::Value, String> {
    let sm: serde_json::Value = crate::pyconv::FromPy::from_py(&sm)?;
    let cfg: serde_json::Value = crate::pyconv::FromPy::from_py(&cfg)?;
    let out = port::build_proc_lines(sm, h, cfg)?;
    Ok(out)
}

/// `build_proc_lines`.
#[pyfunction]
#[pyo3(name = "build_proc_lines", signature = (sm, h, cfg))]
fn build_proc_lines(
    py: Python<'_>,
    sm: Bound<'_, PyAny>,
    h: f64,
    cfg: Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    build_proc_lines_inner(sm, h, cfg)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn fmt_time_inner(sec: f64) -> Result<serde_json::Value, String> {
    let out = port::fmt_time(sec)?;
    Ok(out)
}

/// `fmt_time`.
#[pyfunction]
#[pyo3(name = "fmt_time", signature = (sec))]
fn fmt_time(py: Python<'_>, sec: f64) -> PyResult<Py<PyAny>> {
    fmt_time_inner(sec)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn scroll_inner(
    text: Bound<'_, PyAny>,
    width: Bound<'_, PyAny>,
    t: Bound<'_, PyAny>,
    animate: Bound<'_, PyAny>,
    elapsed: Option<Bound<'_, PyAny>>,
) -> Result<serde_json::Value, String> {
    let text: serde_json::Value = crate::pyconv::FromPy::from_py(&text)?;
    let width: serde_json::Value = crate::pyconv::FromPy::from_py(&width)?;
    let t: serde_json::Value = crate::pyconv::FromPy::from_py(&t)?;
    let animate: serde_json::Value = crate::pyconv::FromPy::from_py(&animate)?;
    let elapsed: Option<serde_json::Value> = match &elapsed {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let out = port::scroll(text, width, t, animate, elapsed)?;
    Ok(out)
}

/// `scroll`.
#[pyfunction]
#[pyo3(name = "scroll", signature = (text, width, t, animate, elapsed=None))]
fn scroll(
    py: Python<'_>,
    text: Bound<'_, PyAny>,
    width: Bound<'_, PyAny>,
    t: Bound<'_, PyAny>,
    animate: Bound<'_, PyAny>,
    elapsed: Option<Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    scroll_inner(text, width, t, animate, elapsed)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn lyric_lines_inner(
    lm: Bound<'_, PyAny>,
    p: Bound<'_, PyAny>,
    pos: f64,
    t: Bound<'_, PyAny>,
    n: f64,
) -> Result<serde_json::Value, String> {
    let lm: serde_json::Value = crate::pyconv::FromPy::from_py(&lm)?;
    let p: serde_json::Value = crate::pyconv::FromPy::from_py(&p)?;
    let t: serde_json::Value = crate::pyconv::FromPy::from_py(&t)?;
    let out = port::lyric_lines(lm, p, pos, t, n)?;
    Ok(out)
}

/// `lyric_lines`.
#[pyfunction]
#[pyo3(name = "lyric_lines", signature = (lm, p, pos, t, n))]
fn lyric_lines(
    py: Python<'_>,
    lm: Bound<'_, PyAny>,
    p: Bound<'_, PyAny>,
    pos: f64,
    t: Bound<'_, PyAny>,
    n: f64,
) -> PyResult<Py<PyAny>> {
    lyric_lines_inner(lm, p, pos, t, n)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn build_media_lines_inner(
    mm: Bound<'_, PyAny>,
    h: f64,
    t: Bound<'_, PyAny>,
    lm: Option<Bound<'_, PyAny>>,
) -> Result<serde_json::Value, String> {
    let mm: serde_json::Value = crate::pyconv::FromPy::from_py(&mm)?;
    let t: serde_json::Value = crate::pyconv::FromPy::from_py(&t)?;
    let lm: Option<serde_json::Value> = match &lm {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let out = port::build_media_lines(mm, h, t, lm)?;
    Ok(out)
}

/// `build_media_lines`.
#[pyfunction]
#[pyo3(name = "build_media_lines", signature = (mm, h, t, lm=None))]
fn build_media_lines(
    py: Python<'_>,
    mm: Bound<'_, PyAny>,
    h: f64,
    t: Bound<'_, PyAny>,
    lm: Option<Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    build_media_lines_inner(mm, h, t, lm)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn draw_glass_inner(
    py: Python<'_>,
    fr: Bound<'_, PyAny>,
    lines: Bound<'_, PyAny>,
    x0: f64,
    y0: f64,
    pw: f64,
    ph: f64,
    border: Bound<'_, PyAny>,
    xmas: Option<Bound<'_, PyAny>>,
) -> Result<Py<PyAny>, String> {
    let mut fr: serde_json::Value = crate::pyconv::FromPy::from_py(&fr)?;
    let lines: serde_json::Value = crate::pyconv::FromPy::from_py(&lines)?;
    let border: serde_json::Value = crate::pyconv::FromPy::from_py(&border)?;
    let xmas: Option<serde_json::Value> = match &xmas {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let (ret, failure): (Py<PyAny>, Option<String>) =
        match port::draw_glass(&mut fr, lines, x0, y0, pw, ph, border, xmas) {
            Ok(_) => (py.None(), None),
            Err(e) => (py.None(), Some(e)),
        };
    let after: Vec<Py<PyAny>> =
        vec![crate::pyconv::ToPy::into_py(fr, py).map_err(|e| e.to_string())?];
    let exception: Py<PyAny> = match failure {
        Some(e) => error(e).into_value(py).into_any(),
        None => py.None(),
    };
    let items = [
        ret,
        pyo3::types::PyList::new(py, after)
            .map_err(|e| e.to_string())?
            .into_any()
            .unbind(),
        pyo3::types::PyString::new(py, "").into_any().unbind(),
        exception,
    ];
    pyo3::types::PyTuple::new(py, items)
        .map(|t| t.into_any().unbind())
        .map_err(|e| e.to_string())
}

/// `draw_glass`.
#[pyfunction]
#[pyo3(name = "draw_glass", signature = (fr, lines, x0, y0, pw, ph, border, xmas=None))]
fn draw_glass(
    py: Python<'_>,
    fr: Bound<'_, PyAny>,
    lines: Bound<'_, PyAny>,
    x0: f64,
    y0: f64,
    pw: f64,
    ph: f64,
    border: Bound<'_, PyAny>,
    xmas: Option<Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    draw_glass_inner(py, fr, lines, x0, y0, pw, ph, border, xmas).map_err(error)
}

fn draw_panels_inner(
    fr: Bound<'_, PyAny>,
    st: Bound<'_, PyAny>,
    now: Bound<'_, PyAny>,
    cfg: Bound<'_, PyAny>,
    pulse: f64,
    t: f64,
) -> Result<serde_json::Value, String> {
    let fr: serde_json::Value = crate::pyconv::FromPy::from_py(&fr)?;
    let st: serde_json::Value = crate::pyconv::FromPy::from_py(&st)?;
    let now: serde_json::Value = crate::pyconv::FromPy::from_py(&now)?;
    let cfg: serde_json::Value = crate::pyconv::FromPy::from_py(&cfg)?;
    let out = port::draw_panels(fr, st, now, cfg, pulse, t)?;
    Ok(out)
}

/// `draw_panels`.
#[pyfunction]
#[pyo3(name = "draw_panels", signature = (fr, st, now, cfg, pulse, t=0.0))]
fn draw_panels(
    py: Python<'_>,
    fr: Bound<'_, PyAny>,
    st: Bound<'_, PyAny>,
    now: Bound<'_, PyAny>,
    cfg: Bound<'_, PyAny>,
    pulse: f64,
    t: f64,
) -> PyResult<Py<PyAny>> {
    draw_panels_inner(fr, st, now, cfg, pulse, t)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn compose_inner(
    w: f64,
    h: f64,
    st: Bound<'_, PyAny>,
    cfg: Bound<'_, PyAny>,
    scene: Bound<'_, PyAny>,
    t: Bound<'_, PyAny>,
) -> Result<serde_json::Value, String> {
    let st: serde_json::Value = crate::pyconv::FromPy::from_py(&st)?;
    let cfg: serde_json::Value = crate::pyconv::FromPy::from_py(&cfg)?;
    let scene: serde_json::Value = crate::pyconv::FromPy::from_py(&scene)?;
    let t: serde_json::Value = crate::pyconv::FromPy::from_py(&t)?;
    let out = port::compose(w, h, st, cfg, scene, t)?;
    Ok(out)
}

/// `compose`.
#[pyfunction]
#[pyo3(name = "compose", signature = (w, h, st, cfg, scene, t))]
fn compose(
    py: Python<'_>,
    w: f64,
    h: f64,
    st: Bound<'_, PyAny>,
    cfg: Bound<'_, PyAny>,
    scene: Bound<'_, PyAny>,
    t: Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    compose_inner(w, h, st, cfg, scene, t)
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn load_config_inner() -> Result<serde_json::Value, String> {
    let out = port::load_config()?;
    Ok(out)
}

/// `load_config`.
#[pyfunction]
#[pyo3(name = "load_config", signature = ())]
fn load_config(py: Python<'_>) -> PyResult<Py<PyAny>> {
    load_config_inner()
        .map_err(error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn run_inner(py: Python<'_>, cfg: Bound<'_, PyAny>, santa_now: bool) -> Result<Py<PyAny>, String> {
    let mut cfg: serde_json::Value = crate::pyconv::FromPy::from_py(&cfg)?;
    let (ret, failure): (Py<PyAny>, Option<String>) = match port::run(&mut cfg, santa_now) {
        Ok(_) => (py.None(), None),
        Err(e) => (py.None(), Some(e)),
    };
    let after: Vec<Py<PyAny>> =
        vec![crate::pyconv::ToPy::into_py(cfg, py).map_err(|e| e.to_string())?];
    let exception: Py<PyAny> = match failure {
        Some(e) => error(e).into_value(py).into_any(),
        None => py.None(),
    };
    let items = [
        ret,
        pyo3::types::PyList::new(py, after)
            .map_err(|e| e.to_string())?
            .into_any()
            .unbind(),
        pyo3::types::PyString::new(py, "").into_any().unbind(),
        exception,
    ];
    pyo3::types::PyTuple::new(py, items)
        .map(|t| t.into_any().unbind())
        .map_err(|e| e.to_string())
}

/// `run`.
#[pyfunction]
#[pyo3(name = "run", signature = (cfg, santa_now=false))]
fn run(py: Python<'_>, cfg: Bound<'_, PyAny>, santa_now: bool) -> PyResult<Py<PyAny>> {
    run_inner(py, cfg, santa_now).map_err(error)
}

fn once_inner(py: Python<'_>, cfg: Bound<'_, PyAny>, santa_now: bool) -> Result<Py<PyAny>, String> {
    let cfg: serde_json::Value = crate::pyconv::FromPy::from_py(&cfg)?;
    let mut stdout = String::new();
    let (ret, failure): (Py<PyAny>, Option<String>) = match port::once(cfg, santa_now, &mut stdout)
    {
        Ok(_) => (py.None(), None),
        Err(e) => (py.None(), Some(e)),
    };
    let after: Vec<Py<PyAny>> = vec![];
    let exception: Py<PyAny> = match failure {
        Some(e) => error(e).into_value(py).into_any(),
        None => py.None(),
    };
    let items = [
        ret,
        pyo3::types::PyList::new(py, after)
            .map_err(|e| e.to_string())?
            .into_any()
            .unbind(),
        pyo3::types::PyString::new(py, &stdout).into_any().unbind(),
        exception,
    ];
    pyo3::types::PyTuple::new(py, items)
        .map(|t| t.into_any().unbind())
        .map_err(|e| e.to_string())
}

/// `once`.
#[pyfunction]
#[pyo3(name = "once", signature = (cfg, santa_now=false))]
fn once(py: Python<'_>, cfg: Bound<'_, PyAny>, santa_now: bool) -> PyResult<Py<PyAny>> {
    once_inner(py, cfg, santa_now).map_err(error)
}

#[cfg(feature = "python-module")]
#[pymodule]
#[pyo3(name = "_native")]
fn native_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let _ = crate::NATIVE.set(m.py(), m.clone().unbind());
    m.add_function(wrap_pyfunction!(crate::unpickled_error, m)?)?;
    m.add_function(wrap_pyfunction!(crate::mix, m)?)?;
    m.add_function(wrap_pyfunction!(crate::lum, m)?)?;
    m.add_function(wrap_pyfunction!(crate::orange, m)?)?;
    m.add_function(wrap_pyfunction!(crate::sat, m)?)?;
    m.add_function(wrap_pyfunction!(crate::desat, m)?)?;
    m.add_function(wrap_pyfunction!(crate::sky_colors, m)?)?;
    m.add_function(wrap_pyfunction!(crate::temp_color, m)?)?;
    m.add_function(wrap_pyfunction!(crate::cw, m)?)?;
    m.add_function(wrap_pyfunction!(crate::str_width, m)?)?;
    m.add_function(wrap_pyfunction!(crate::clip, m)?)?;
    m.add_function(wrap_pyfunction!(crate::pad, m)?)?;
    m.add_function(wrap_pyfunction!(crate::big_text, m)?)?;
    m.add_function(wrap_pyfunction!(crate::http_json, m)?)?;
    m.add_function(wrap_pyfunction!(crate::locate, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fetch_weather, m)?)?;
    m.add_function(wrap_pyfunction!(crate::make_fft, m)?)?;
    m.add_function(wrap_pyfunction!(crate::parse_cputime, m)?)?;
    m.add_function(wrap_pyfunction!(crate::parse_ps_darwin, m)?)?;
    m.add_function(wrap_pyfunction!(crate::parse_vm_stat, m)?)?;
    m.add_function(wrap_pyfunction!(crate::darwin_cpu_ticks, m)?)?;
    m.add_function(wrap_pyfunction!(crate::run_text, m)?)?;
    m.add_function(wrap_pyfunction!(crate::app_name, m)?)?;
    m.add_function(wrap_pyfunction!(crate::clean_text, m)?)?;
    m.add_function(wrap_pyfunction!(crate::current, m)?)?;
    m.add_function(wrap_pyfunction!(crate::position, m)?)?;
    m.add_function(wrap_pyfunction!(crate::r#loop, m)?)?;
    m.add_function(wrap_pyfunction!(crate::parse_lrc, m)?)?;
    m.add_function(wrap_pyfunction!(crate::lrclib_json, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fetch_lyrics, m)?)?;
    m.add_function(wrap_pyfunction!(crate::track_of, m)?)?;
    m.add_function(wrap_pyfunction!(crate::track_key, m)?)?;
    m.add_function(wrap_pyfunction!(crate::worker, m)?)?;
    m.add_function(wrap_pyfunction!(crate::local_now, m)?)?;
    m.add_function(wrap_pyfunction!(crate::sgr, m)?)?;
    m.add_function(wrap_pyfunction!(crate::paint, m)?)?;
    m.add_function(wrap_pyfunction!(crate::draw_santa, m)?)?;
    m.add_function(wrap_pyfunction!(crate::seg, m)?)?;
    m.add_function(wrap_pyfunction!(crate::width_of, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fmt_temp, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fmt_wind, m)?)?;
    m.add_function(wrap_pyfunction!(crate::build_lines, m)?)?;
    m.add_function(wrap_pyfunction!(crate::ramp, m)?)?;
    m.add_function(wrap_pyfunction!(crate::gauge, m)?)?;
    m.add_function(wrap_pyfunction!(crate::human, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fmt_up, m)?)?;
    m.add_function(wrap_pyfunction!(crate::panel_title, m)?)?;
    m.add_function(wrap_pyfunction!(crate::shrink, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fill, m)?)?;
    m.add_function(wrap_pyfunction!(crate::build_proc_lines, m)?)?;
    m.add_function(wrap_pyfunction!(crate::fmt_time, m)?)?;
    m.add_function(wrap_pyfunction!(crate::scroll, m)?)?;
    m.add_function(wrap_pyfunction!(crate::lyric_lines, m)?)?;
    m.add_function(wrap_pyfunction!(crate::build_media_lines, m)?)?;
    m.add_function(wrap_pyfunction!(crate::draw_glass, m)?)?;
    m.add_function(wrap_pyfunction!(crate::draw_panels, m)?)?;
    m.add_function(wrap_pyfunction!(crate::compose, m)?)?;
    m.add_function(wrap_pyfunction!(crate::load_config, m)?)?;
    m.add_function(wrap_pyfunction!(crate::run, m)?)?;
    m.add_function(wrap_pyfunction!(crate::once, m)?)?;
    Ok(())
}
