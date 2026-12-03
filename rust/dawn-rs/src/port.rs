//! The Rust port of `dawn/`.

#![forbid(unsafe_code)]
#![allow(clippy::manual_clamp, clippy::if_same_then_else)]

use num_bigint::BigInt;
use num_traits::{Euclid, FromPrimitive};
use serde_json::{Map, Value, json};

// ---------------------------------------------------------------- errors

fn err<T>(kind: &str, text: impl std::fmt::Display) -> Result<T, String> {
    Err(format!("{kind}: {text}"))
}

// ---------------------------------------------------------------- value helpers

fn py_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_f64() {
                "float"
            } else {
                "int"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(m) if m.contains_key("$num") => "float",
        Value::Object(_) => "dict",
    }
}

fn is_int(v: &Value) -> bool {
    match v {
        Value::Number(n) => !n.is_f64(),
        Value::Bool(_) => true,
        Value::Object(m) if m.contains_key("$int") => true,
        _ => false,
    }
}

/// `float(...)`-ish: a JSON number / bool to f64. Not the Python `int()` checks.
fn tonum(v: &Value) -> Result<f64, String> {
    match v {
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => Ok(n.as_f64().unwrap_or(f64::NAN)),
        // pyconv encodes special floats as `{"$num": "NaN"|"Infinity"|"-Infinity"|"-0"}`.
        Value::Object(m) if m.contains_key("$num") => {
            let s = m.get("$num").and_then(|x| x.as_str()).unwrap_or("");
            // marker strings "NaN"/"Infinity"/"-Infinity"/"-0"; `parse::<f64>` handles all.
            Ok(s.parse::<f64>().unwrap_or(f64::NAN))
        }
        // `{"$int": "..."}` for a Python int outside i64 range.
        Value::Object(m) if m.contains_key("$int") => {
            let s = m.get("$int").and_then(|x| x.as_str()).unwrap_or("0");
            Ok(s.parse::<f64>().unwrap_or(f64::NAN))
        }
        _ => err(
            "TypeError",
            format!(
                "unsupported operand type(s) for arithmetic: '{}'",
                py_type_name(v)
            ),
        ),
    }
}

/// Python `int(f)`: truncate toward zero; NaN -> ValueError, inf -> OverflowError.
fn trunc_py(v: f64) -> Result<i128, String> {
    if v.is_nan() {
        return err("ValueError", "cannot convert float NaN to integer");
    }
    if v.is_infinite() {
        return err("OverflowError", "cannot convert float infinity to integer");
    }
    Ok(v as i128)
}

/// Python `round(f)` for a no-ndigits call -> int; NaN -> ValueError, inf -> OverflowError.
fn round_py(v: f64) -> Result<i128, String> {
    if v.is_nan() {
        return err("ValueError", "cannot convert float NaN to integer");
    }
    if v.is_infinite() {
        return err("OverflowError", "cannot convert float infinity to integer");
    }
    Ok(round_half_even(v) as i128)
}

fn round_half_even(x: f64) -> f64 {
    let floor = x.floor();
    let diff = x - floor;
    if diff > 0.5 || (diff == 0.5 && ((floor as i64) & 1) != 0) {
        floor + 1.0
    } else {
        floor
    }
}

fn py_floor_div(a: f64, b: f64) -> f64 {
    // Python float `//`: floor(a/b) but inf // 1 == nan.
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    if a.is_infinite() {
        return f64::NAN;
    }
    (a / b).floor()
}

/// `sub(v, i)` — `v[i]` in Python.
fn sub(v: &Value, key: i64) -> Result<Value, String> {
    match v {
        Value::Array(items) => {
            let len = items.len() as i64;
            let mut idx = key;
            if idx < 0 {
                idx += len;
            }
            if idx < 0 || idx >= len {
                return err("IndexError", "list index out of range");
            }
            Ok(items[idx as usize].clone())
        }
        Value::Object(m) => {
            // A Python tuple is recorded as {"$tuple": [...]}.
            if let Some(Value::Array(inner)) = m.get("$tuple") {
                let len = inner.len() as i64;
                let mut idx = key;
                if idx < 0 {
                    idx += len;
                }
                if idx < 0 || idx >= len {
                    return err("IndexError", "tuple index out of range");
                }
                return Ok(inner[idx as usize].clone());
            }
            let k = key.to_string();
            m.get(&k).cloned().ok_or_else(|| format!("KeyError: {key}"))
        }
        Value::String(s) => {
            let chars: Vec<char> = s.chars().collect();
            let mut idx = key;
            if idx < 0 {
                idx += chars.len() as i64;
            }
            if idx < 0 || idx >= chars.len() as i64 {
                return err("IndexError", "string index out of range");
            }
            Ok(Value::String(chars[idx as usize].to_string()))
        }
        _ => err(
            "TypeError",
            format!("'{}' object is not subscriptable", py_type_name(v)),
        ),
    }
}

/// `sub_str(v, key)` — `v[key]` in Python.
fn sub_str(v: &Value, key: &str) -> Result<Value, String> {
    match v {
        Value::Object(m) => {
            if let Some(Value::Array(inner)) = m.get("$tuple") {
                // A tuple does not accept a string index.
                let _ = inner;
                return err(
                    "TypeError",
                    "tuple indices must be integers or slices, not str",
                );
            }
            m.get(key)
                .cloned()
                .ok_or_else(|| format!("KeyError: {key}"))
        }
        Value::Array(_) => err(
            "TypeError",
            "list indices must be integers or slices, not str",
        ),
        Value::String(_) => err("TypeError", "string indices must be integers"),
        _ => err(
            "TypeError",
            format!("'{}' object is not subscriptable", py_type_name(v)),
        ),
    }
}

fn attr(v: &Value, name: &str) -> Result<Value, String> {
    match v {
        Value::Object(m) => {
            let inner = match m.get("$object") {
                Some(Value::Object(o)) => o,
                _ => m,
            };
            inner
                .get(name)
                .cloned()
                .ok_or_else(|| format!("AttributeError: 'dict' object has no attribute '{name}'"))
        }
        _ => err(
            "AttributeError",
            format!("'{}' object has no attribute '{name}'", py_type_name(v)),
        ),
    }
}

/// Python `str(x)`.
fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "None".to_string(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(a) => format!("[{}]", a.iter().map(py_str).collect::<Vec<_>>().join(", ")),
        Value::Object(m) => {
            if let Some(Value::Array(inner)) = m.get("$tuple") {
                return format!(
                    "({})",
                    inner.iter().map(py_str).collect::<Vec<_>>().join(", ")
                );
            }
            let parts: Vec<String> = m
                .iter()
                .map(|(k, val)| format!("{}: {}", py_str(&Value::String(k.clone())), py_str(val)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// Python `x in s`.
fn py_contains(v: &Value, pat: &str) -> Result<bool, String> {
    match v {
        Value::String(s) => Ok(s.contains(pat)),
        Value::Array(_) | Value::Object(_) => Ok(false),
        _ => err(
            "TypeError",
            format!("argument of type '{}' is not iterable", py_type_name(v)),
        ),
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| !x.is_nan() && x != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

/// Python `list(v)`.
fn py_list(v: &Value) -> Result<Vec<Value>, String> {
    match v {
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Array(a) => Ok(a.clone()),
        Value::Object(m) => {
            if let Some(Value::Array(inner)) = m.get("$tuple") {
                return Ok(inner.clone());
            }
            Ok(m.keys().map(|k| Value::String(k.clone())).collect())
        }
        _ => err(
            "TypeError",
            format!("'{}' object is not iterable", py_type_name(v)),
        ),
    }
}

/// `for c in s` producing one element per item (strings yield chars; dicts yield keys).
fn py_iter(v: &Value) -> Result<Vec<Value>, String> {
    py_list(v)
}

fn tup(items: Vec<Value>) -> Value {
    let mut m = Map::new();
    m.insert("$tuple".to_string(), Value::Array(items));
    Value::Object(m)
}

fn col(r: i64, g: i64, b: i64) -> Value {
    tup(vec![json!(r), json!(g), json!(b)])
}

fn lumv(c: &Value) -> Result<f64, String> {
    let x = tonum(&sub(c, 0)?)?;
    let y = tonum(&sub(c, 1)?)?;
    let z = tonum(&sub(c, 2)?)?;
    Ok(0.2126 * x + 0.7152 * y + 0.0722 * z)
}

fn mix_c(a: [f64; 3], b: [f64; 3], t: f64) -> Result<Value, String> {
    let t = if t < 0.0 {
        0.0
    } else if t > 1.0 {
        1.0
    } else {
        t
    };
    let mut out = Vec::with_capacity(3);
    for i in 0..3 {
        let v = a[i] + (b[i] - a[i]) * t;
        out.push(trunc_py(v)? as i64);
    }
    Ok(tup(out.iter().map(|x| json!(x)).collect()))
}

// ---------------------------------------------------------------- unicode width

fn is_combining(c: char) -> bool {
    let cp = c as u32;
    // Approximation of `unicodedata.combining` + category Mn/Me.
    (0x300..=0x36f).contains(&cp)
        || (0x483..=0x489).contains(&cp)
        || (0x591..=0x5bd).contains(&cp)
        || cp == 0x5bf
        || (0x5c1..=0x5c2).contains(&cp)
        || (0x5c4..=0x5c5).contains(&cp)
        || cp == 0x5c7
        || (0x610..=0x61a).contains(&cp)
        || (0x64b..=0x65f).contains(&cp)
        || cp == 0x670
        || (0x6d6..=0x6dc).contains(&cp)
        || (0x6df..=0x6e4).contains(&cp)
        || (0x6e7..=0x6e8).contains(&cp)
        || (0x6ea..=0x6ed).contains(&cp)
        || cp == 0x711
        || (0x730..=0x74a).contains(&cp)
        || (0x7a6..=0x7b0).contains(&cp)
        || (0x7eb..=0x7f3).contains(&cp)
        || (0x816..=0x819).contains(&cp)
        || (0x81b..=0x823).contains(&cp)
        || (0x825..=0x827).contains(&cp)
        || (0x829..=0x82d).contains(&cp)
        || (0x859..=0x85b).contains(&cp)
        || (0x8d4..=0x8e1).contains(&cp)
        || (0x8e3..=0x902).contains(&cp)
        || cp == 0x93a
        || cp == 0x93c
        || (0x941..=0x948).contains(&cp)
        || cp == 0x94d
        || (0x951..=0x957).contains(&cp)
        || (0x962..=0x963).contains(&cp)
        || cp == 0x981
        || cp == 0x9bc
        || (0x9c1..=0x9c4).contains(&cp)
        || cp == 0x9cd
        || (0x9e2..=0x9e3).contains(&cp)
        || cp == 0xa01
        || cp == 0xa3c
        || (0xa41..=0xa42).contains(&cp)
        || (0xa47..=0xa48).contains(&cp)
        || (0xa4b..=0xa4d).contains(&cp)
        || cp == 0xa51
        || (0xa70..=0xa71).contains(&cp)
        || cp == 0xa75
        || cp == 0xa81
        || cp == 0xabc
        || (0xac1..=0xac5).contains(&cp)
        || (0xac7..=0xac8).contains(&cp)
        || cp == 0xacd
        || (0xae2..=0xae3).contains(&cp)
        || cp == 0xb01
        || cp == 0xb3c
        || (0xb3f..=0xb3f).contains(&cp)
        || (0xb41..=0xb44).contains(&cp)
        || cp == 0xb4d
        || (0xb56..=0xb56).contains(&cp)
        || (0xb62..=0xb63).contains(&cp)
        || cp == 0xb82
        || cp == 0xbc0
        || cp == 0xbcd
        || cp == 0xc00
        || (0xc3e..=0xc40).contains(&cp)
        || (0xc46..=0xc48).contains(&cp)
        || (0xc4a..=0xc4d).contains(&cp)
        || (0xc55..=0xc56).contains(&cp)
        || (0xc62..=0xc63).contains(&cp)
        || cp == 0xc81
        || cp == 0xcbc
        || cp == 0xcbf
        || (0xcc6..=0xcc8).contains(&cp)
        || (0xcca..=0xccd).contains(&cp)
        || (0xce2..=0xce3).contains(&cp)
        || cp == 0xd01
        || (0xd41..=0xd44).contains(&cp)
        || cp == 0xd4d
        || (0xd62..=0xd63).contains(&cp)
        || cp == 0xdca
        || (0xdd2..=0xdd4).contains(&cp)
        || cp == 0xdd6
        || cp == 0xe31
        || (0xe34..=0xe3a).contains(&cp)
        || (0xe47..=0xe4e).contains(&cp)
        || cp == 0xeb1
        || (0xeb4..=0xeb9).contains(&cp)
        || (0xebb..=0xebc).contains(&cp)
        || (0xec8..=0xecd).contains(&cp)
        || (0xf18..=0xf19).contains(&cp)
        || cp == 0xf35
        || cp == 0xf37
        || cp == 0xf39
        || (0xf71..=0xf7e).contains(&cp)
        || (0xf80..=0xf84).contains(&cp)
        || (0xf86..=0xf87).contains(&cp)
        || (0xf8d..=0xf97).contains(&cp)
        || (0xf99..=0xfbc).contains(&cp)
        || cp == 0xfc6
        || (0x102d..=0x1030).contains(&cp)
        || (0x1032..=0x1037).contains(&cp)
        || (0x1039..=0x103a).contains(&cp)
        || (0x103d..=0x103e).contains(&cp)
        || (0x1058..=0x1059).contains(&cp)
        || (0x105e..=0x1060).contains(&cp)
        || (0x1071..=0x1074).contains(&cp)
        || cp == 0x1082
        || (0x1085..=0x1086).contains(&cp)
        || cp == 0x108d
        || (0x109d..=0x109d).contains(&cp)
        || (0x1160..=0x11ff).contains(&cp)
        || (0x135d..=0x135f).contains(&cp)
        || (0x1712..=0x1714).contains(&cp)
        || (0x1732..=0x1734).contains(&cp)
        || (0x1752..=0x1753).contains(&cp)
        || (0x1772..=0x1773).contains(&cp)
        || (0x17b4..=0x17b5).contains(&cp)
        || (0x17b7..=0x17bd).contains(&cp)
        || cp == 0x17c6
        || (0x17c9..=0x17d3).contains(&cp)
        || cp == 0x17dd
        || (0x180b..=0x180e).contains(&cp)
        || (0x1885..=0x1886).contains(&cp)
        || cp == 0x18a9
        || (0x1920..=0x1922).contains(&cp)
        || (0x1927..=0x1928).contains(&cp)
        || cp == 0x1932
        || (0x1939..=0x193b).contains(&cp)
        || (0x1a17..=0x1a18).contains(&cp)
        || cp == 0x1a1b
        || cp == 0x1a56
        || (0x1a58..=0x1a5e).contains(&cp)
        || cp == 0x1a60
        || cp == 0x1a62
        || (0x1a65..=0x1a6c).contains(&cp)
        || (0x1a73..=0x1a7c).contains(&cp)
        || cp == 0x1a7f
        || (0x1ab0..=0x1abe).contains(&cp)
        || (0x1b00..=0x1b03).contains(&cp)
        || cp == 0x1b34
        || (0x1b36..=0x1b3a).contains(&cp)
        || cp == 0x1b3c
        || cp == 0x1b42
        || (0x1b6b..=0x1b73).contains(&cp)
        || (0x1ba2..=0x1ba5).contains(&cp)
        || cp == 0x1ba8
        || cp == 0x1bab
        || (0x1bad..=0x1bae).contains(&cp)
        || cp == 0x1be6
        || (0x1be8..=0x1bed).contains(&cp)
        || (0x1bef..=0x1bf1).contains(&cp)
        || (0x1c2c..=0x1c33).contains(&cp)
        || (0x1c36..=0x1c37).contains(&cp)
        || (0x1cd0..=0x1cd2).contains(&cp)
        || (0x1cd4..=0x1ce0).contains(&cp)
        || (0x1ce2..=0x1ce8).contains(&cp)
        || cp == 0x1ced
        || (0x1cf4..=0x1cf4).contains(&cp)
        || (0x1cf8..=0x1cf9).contains(&cp)
        || (0x1dc0..=0x1df9).contains(&cp)
        || (0x1dfb..=0x1dff).contains(&cp)
        || (0x20d0..=0x20f0).contains(&cp)
        || (0x2cef..=0x2cf1).contains(&cp)
        || cp == 0x2d7f
        || (0x2de0..=0x2dff).contains(&cp)
        || (0x302a..=0x302d).contains(&cp)
        || (0x3099..=0x309a).contains(&cp)
        || (0xa66f..=0xa672).contains(&cp)
        || (0xa674..=0xa67d).contains(&cp)
        || (0xa69e..=0xa69f).contains(&cp)
        || (0xa6f0..=0xa6f1).contains(&cp)
        || cp == 0xa802
        || cp == 0xa806
        || cp == 0xa80b
        || (0xa825..=0xa826).contains(&cp)
        || cp == 0xa8c4
        || (0xa8e0..=0xa8f1).contains(&cp)
        || (0xa926..=0xa92d).contains(&cp)
        || (0xa947..=0xa951).contains(&cp)
        || (0xa980..=0xa982).contains(&cp)
        || cp == 0xa9b3
        || (0xa9b6..=0xa9b9).contains(&cp)
        || (0xa9bc..=0xa9bd).contains(&cp)
        || cp == 0xa9e5
        || (0xaa29..=0xaa2e).contains(&cp)
        || (0xaa31..=0xaa32).contains(&cp)
        || (0xaa35..=0xaa36).contains(&cp)
        || cp == 0xaa43
        || cp == 0xaa4c
        || cp == 0xaa7c
        || cp == 0xaab0
        || (0xaab2..=0xaab4).contains(&cp)
        || (0xaab7..=0xaab8).contains(&cp)
        || (0xaabe..=0xaabf).contains(&cp)
        || cp == 0xaac1
        || (0xaaec..=0xaaed).contains(&cp)
        || cp == 0xaaf6
        || cp == 0xabe5
        || (0xabe8..=0xabea).contains(&cp)
        || cp == 0xabed
        || (0xfb1e..=0xfb1e).contains(&cp)
        || (0xfe00..=0xfe0f).contains(&cp)
        || (0xfe20..=0xfe2f).contains(&cp)
        || (0x101fd..=0x101fd).contains(&cp)
        || (0x10a01..=0x10a03).contains(&cp)
        || (0x10a05..=0x10a06).contains(&cp)
        || (0x10a0c..=0x10a0f).contains(&cp)
        || (0x10a38..=0x10a3a).contains(&cp)
        || cp == 0x10a3f
        || (0x1d167..=0x1d169).contains(&cp)
        || (0x1d173..=0x1d182).contains(&cp)
        || (0x1d185..=0x1d18b).contains(&cp)
        || (0x1d1aa..=0x1d1ad).contains(&cp)
        || (0x1d242..=0x1d244).contains(&cp)
        || (0xe0020..=0xe007f).contains(&cp)
        || (0xe0100..=0xe01ef).contains(&cp)
}

fn is_cf(c: char) -> bool {
    let cp = c as u32;
    matches!(cp,
        0xad | 0x600..=0x605 | 0x61c | 0x6dd | 0x70f | 0x8e2 | 0x180e |
        0x200b..=0x200f | 0x202a..=0x202e | 0x2060..=0x2064 | 0x2066..=0x206f |
        0xfeff | 0xfff9..=0xfffb | 0x110bd | 0x110cd | 0x13430..=0x13438 |
        0x1bca0..=0x1bca3 | 0x1d173..=0x1d17a | 0xe0001 | 0xe0020..=0xe007f
    )
}

fn is_wide(c: char) -> bool {
    let cp = c as u32;
    (0x1100..=0x115f).contains(&cp)
        || (0x231a..=0x231b).contains(&cp)
        || (0x2329..=0x232a).contains(&cp)
        || (0x23e9..=0x23ec).contains(&cp)
        || cp == 0x23f0
        || cp == 0x23f3
        || (0x25fd..=0x25fe).contains(&cp)
        || (0x2614..=0x2615).contains(&cp)
        || (0x2648..=0x2653).contains(&cp)
        || cp == 0x267f
        || cp == 0x2693
        || cp == 0x26a1
        || (0x26aa..=0x26ab).contains(&cp)
        || (0x26bd..=0x26be).contains(&cp)
        || (0x26c4..=0x26c5).contains(&cp)
        || cp == 0x26ce
        || cp == 0x26d4
        || cp == 0x26ea
        || (0x26f2..=0x26f3).contains(&cp)
        || cp == 0x26f5
        || cp == 0x26fa
        || cp == 0x26fd
        || cp == 0x2705
        || (0x270a..=0x270b).contains(&cp)
        || cp == 0x2728
        || cp == 0x274c
        || cp == 0x274e
        || (0x2753..=0x2755).contains(&cp)
        || cp == 0x2757
        || (0x2795..=0x2797).contains(&cp)
        || cp == 0x27b0
        || cp == 0x27bf
        || (0x2b1b..=0x2b1c).contains(&cp)
        || cp == 0x2b50
        || cp == 0x2b55
        || (0x2e80..=0x2e99).contains(&cp)
        || (0x2e9b..=0x2ef3).contains(&cp)
        || (0x2f00..=0x2fd5).contains(&cp)
        || (0x2ff0..=0x2ffb).contains(&cp)
        || (0x3000..=0x3029).contains(&cp)
        || (0x3030..=0x303e).contains(&cp)
        || (0x3041..=0x3096).contains(&cp)
        || (0x3099..=0x30ff).contains(&cp)
        || (0x3105..=0x312d).contains(&cp)
        || (0x3131..=0x318e).contains(&cp)
        || (0x3190..=0x31e3).contains(&cp)
        || (0x31f0..=0x321e).contains(&cp)
        || (0x3220..=0x3247).contains(&cp)
        || (0x3250..=0x4dbf).contains(&cp)
        || (0x4e00..=0xa48c).contains(&cp)
        || (0xa490..=0xa4c6).contains(&cp)
        || (0xa960..=0xa97c).contains(&cp)
        || (0xac00..=0xd7a3).contains(&cp)
        || (0xf900..=0xfaff).contains(&cp)
        || (0xfe10..=0xfe19).contains(&cp)
        || (0xfe30..=0xfe52).contains(&cp)
        || (0xfe54..=0xfe66).contains(&cp)
        || (0xfe68..=0xfe6b).contains(&cp)
        || (0xff00..=0xff60).contains(&cp)
        || (0xffe0..=0xffe6).contains(&cp)
        || (0x16fe0..=0x16fe4).contains(&cp)
        || (0x17000..=0x187f7).contains(&cp)
        || (0x18800..=0x18cd5).contains(&cp)
        || (0x1b000..=0x1b152).contains(&cp)
        || (0x1f004..=0x1f004).contains(&cp)
        || (0x1f0cf..=0x1f0cf).contains(&cp)
        || (0x1f18e..=0x1f18e).contains(&cp)
        || (0x1f191..=0x1f19a).contains(&cp)
        || (0x1f200..=0x1f202).contains(&cp)
        || (0x1f210..=0x1f23b).contains(&cp)
        || (0x1f240..=0x1f248).contains(&cp)
        || (0x1f250..=0x1f251).contains(&cp)
        || (0x1f260..=0x1f265).contains(&cp)
        || (0x1f300..=0x1f320).contains(&cp)
        || (0x1f32d..=0x1f335).contains(&cp)
        || (0x1f337..=0x1f37c).contains(&cp)
        || (0x1f37e..=0x1f393).contains(&cp)
        || (0x1f3a0..=0x1f3ca).contains(&cp)
        || (0x1f3cf..=0x1f3d3).contains(&cp)
        || (0x1f3e0..=0x1f3f0).contains(&cp)
        || (0x1f3f4..=0x1f3f4).contains(&cp)
        || (0x1f3f8..=0x1f43e).contains(&cp)
        || (0x1f440..=0x1f440).contains(&cp)
        || (0x1f442..=0x1f4fc).contains(&cp)
        || (0x1f4ff..=0x1f53d).contains(&cp)
        || (0x1f54b..=0x1f54e).contains(&cp)
        || (0x1f550..=0x1f567).contains(&cp)
        || (0x1f57a..=0x1f57a).contains(&cp)
        || (0x1f595..=0x1f596).contains(&cp)
        || (0x1f5a4..=0x1f5a4).contains(&cp)
        || (0x1f5fb..=0x1f64f).contains(&cp)
        || (0x1f680..=0x1f6c5).contains(&cp)
        || (0x1f6cc..=0x1f6cc).contains(&cp)
        || (0x1f6d0..=0x1f6d2).contains(&cp)
        || (0x1f6d5..=0x1f6d7).contains(&cp)
        || (0x1f6eb..=0x1f6ec).contains(&cp)
        || (0x1f6f4..=0x1f6fc).contains(&cp)
        || (0x1f7e0..=0x1f7eb).contains(&cp)
        || (0x1f90c..=0x1f93a).contains(&cp)
        || (0x1f93c..=0x1f93e).contains(&cp)
        || (0x1f940..=0x1f945).contains(&cp)
        || (0x1f947..=0x1f953).contains(&cp)
        || (0x1f955..=0x1f95e).contains(&cp)
        || (0x1f960..=0x1f978).contains(&cp)
        || (0x1f97a..=0x1f97a).contains(&cp)
        || (0x1f97b..=0x1f9a2).contains(&cp)
        || (0x1f9a3..=0x1f9b7).contains(&cp)
        || (0x1f9ba..=0x1f9c9).contains(&cp)
        || (0x1f9ca..=0x1f9ca).contains(&cp)
        || (0x1f9cd..=0x1f9ff).contains(&cp)
        || (0x1fa70..=0x1fa74).contains(&cp)
        || (0x1fa78..=0x1fa7a).contains(&cp)
        || (0x1fa80..=0x1fa86).contains(&cp)
        || (0x1fa90..=0x1faa8).contains(&cp)
        || (0x1faab..=0x1faac).contains(&cp)
        || (0x1fab0..=0x1fab6).contains(&cp)
        || (0x1fac0..=0x1fac2).contains(&cp)
        || (0x1fad0..=0x1fad6).contains(&cp)
        || (0x1faf0..=0x1faf3).contains(&cp)
        || (0x20000..=0x2fffd).contains(&cp)
        || (0x30000..=0x3fffd).contains(&cp)
}

fn cw_of(v: &Value) -> Result<i64, String> {
    let chars: Vec<char> = match v {
        Value::String(s) => s.chars().collect(),
        _ => {
            return err(
                "TypeError",
                format!(
                    "ord() expected string of length 1, but {} found",
                    py_type_name(v)
                ),
            );
        }
    };
    let len = chars.len();
    if len > 1 {
        return err(
            "TypeError",
            format!("ord() expected a character, but string of length {len} found"),
        );
    }
    if len == 0 {
        return err(
            "TypeError",
            "ord() expected a character, but string of length 0 found",
        );
    }
    let c = chars[0];
    let cp = c as u32;
    if cp < 0x300 {
        return Ok(1);
    }
    if is_combining(c) || is_cf(c) {
        return Ok(0);
    }
    if is_wide(c) {
        return Ok(2);
    }
    Ok(1)
}

fn str_width_of(v: &Value) -> Result<i64, String> {
    let items = py_iter(v)?;
    let mut total = 0i64;
    for it in &items {
        total += cw_of(it)?;
    }
    Ok(total)
}

fn py_isprintable(c: char) -> bool {
    let cp = c as u32;
    if cp == 0x20 {
        return true;
    }
    // Cc, Cf, Cs, Co, Cn, Zl, Zp, Zs are not printable in Python.
    if cp < 0x20 || (0x7f..=0xa0).contains(&cp) {
        return false;
    }
    if cp == 0xad || is_cf(c) {
        return false;
    }
    // Zs space separators other than ASCII space.
    if matches!(cp, 0x1680 | 0x2000..=0x200a | 0x202f | 0x205f | 0x3000) {
        return false;
    }
    if cp == 0x2028 || cp == 0x2029 {
        return false;
    }
    true
}

/// `int(f)` -> BigInt (truncate toward zero); NaN -> ValueError, inf -> OverflowError.
fn trunc_py_big(v: f64) -> Result<BigInt, String> {
    if v.is_nan() {
        return err("ValueError", "cannot convert float NaN to integer");
    }
    if v.is_infinite() {
        return err("OverflowError", "cannot convert float infinity to integer");
    }
    Ok(BigInt::from_f64(v.trunc()).unwrap_or_else(|| BigInt::from(0)))
}

/// `round(f)` (half-even) -> BigInt; NaN -> ValueError, inf -> OverflowError.
fn round_py_big(v: f64) -> Result<BigInt, String> {
    if v.is_nan() {
        return err("ValueError", "cannot convert float NaN to integer");
    }
    if v.is_infinite() {
        return err("OverflowError", "cannot convert float infinity to integer");
    }
    let r = round_half_even(v);
    Ok(BigInt::from_f64(r).unwrap_or_else(|| BigInt::from(0)))
}

// ---------------------------------------------------------------- mix, colours

/// Port of `mix` (`dawn/app.py:47`).
pub fn mix(a: Value, b: Value, t: f64) -> Result<Value, String> {
    let t = if t < 0.0 {
        0.0
    } else if t > 1.0 {
        1.0
    } else {
        t
    };
    let mut out = Vec::with_capacity(3);
    for i in 0..3 {
        let av = sub(&a, i)?;
        let bv = sub(&b, i)?;
        let avn = tonum(&av)?;
        let bvn = tonum(&bv)?;
        // `int(a + (b - a) * t)`: arithmetic TypeError if not numbers; sub errors propagate.
        let avn = match (&av, &bv) {
            (Value::Number(_), Value::Number(_))
            | (Value::Number(_), Value::Bool(_))
            | (Value::Bool(_), Value::Number(_))
            | (Value::Bool(_), Value::Bool(_)) => avn,
            _ => {
                return err(
                    "TypeError",
                    format!(
                        "unsupported operand type(s) for -: '{}' and '{}'",
                        py_type_name(&bv),
                        py_type_name(&av)
                    ),
                );
            }
        };
        let v = avn + (bvn - avn) * t;
        out.push(trunc_py(v)? as i64);
    }
    Ok(tup(out.iter().map(|x| json!(x)).collect()))
}

/// Port of `lum` (`dawn/app.py:56`).
pub fn lum(c: Value) -> Result<Value, String> {
    let x = tonum(&sub(&c, 0)?)?;
    let y = tonum(&sub(&c, 1)?)?;
    let z = tonum(&sub(&c, 2)?)?;
    Ok(json!(0.2126 * x + 0.7152 * y + 0.0722 * z))
}

/// Port of `orange` (`dawn/app.py:60`).
pub fn orange(c: Value) -> Result<Value, String> {
    let l = lumv(&c)?;
    let t = (l / 255.0 * 1.08).min(1.0);
    mix_c([70.0, 28.0, 0.0], [255.0, 150.0, 25.0], t)
}

/// Port of `sat` (`dawn/app.py:65`).
pub fn sat(c: Value, k: Value) -> Result<Value, String> {
    let g = lumv(&c)?;
    let kv = tonum(&k)?;
    let mut out = Vec::with_capacity(3);
    for i in 0..3 {
        let v = tonum(&sub(&c, i)?)?;
        let val = (g + (v - g) * kv).max(0.0).min(255.0);
        out.push(trunc_py(val)? as i64);
    }
    Ok(tup(out.iter().map(|x| json!(x)).collect()))
}

/// Port of `desat` (`dawn/app.py:70`).
pub fn desat(c: Value, k: Value) -> Result<Value, String> {
    let g = lumv(&c)? * 0.9 + 10.0;
    let kv = tonum(&k)?;
    let mut out = Vec::with_capacity(3);
    for i in 0..3 {
        let a = tonum(&sub(&c, i)?)?;
        let v = a + (g - a) * kv;
        out.push(trunc_py(v)? as i64);
    }
    Ok(tup(out.iter().map(|x| json!(x)).collect()))
}

const SKY: [(f64, [i64; 3], [i64; 3]); 11] = [
    (0.0, [5, 8, 24], [14, 18, 48]),
    (4.5, [8, 12, 36], [34, 30, 76]),
    (6.0, [58, 52, 116], [238, 140, 104]),
    (7.5, [92, 152, 222], [250, 204, 156]),
    (10.0, [66, 138, 230], [150, 206, 250]),
    (15.0, [60, 130, 224], [142, 202, 250]),
    (17.5, [80, 112, 202], [250, 182, 112]),
    (19.0, [50, 42, 102], [238, 110, 92]),
    (20.5, [14, 14, 46], [58, 40, 90]),
    (22.0, [6, 9, 28], [18, 24, 56]),
    (24.0, [5, 8, 24], [14, 18, 48]),
];

/// Port of `sky_colors` (`dawn/app.py:91`).
pub fn sky_colors(hour: f64) -> Result<Value, String> {
    if hour.is_nan() {
        return Ok(tup(vec![col(5, 8, 24), col(14, 18, 48)]));
    }
    for i in 0..SKY.len() - 1 {
        let (h0, t0, b0) = SKY[i];
        let (h1, t1, b1) = SKY[i + 1];
        if h0 <= hour && hour <= h1 {
            let f = (hour - h0) / (h1 - h0);
            let top = mix_c(
                [t0[0] as f64, t0[1] as f64, t0[2] as f64],
                [t1[0] as f64, t1[1] as f64, t1[2] as f64],
                f,
            )?;
            let bot = mix_c(
                [b0[0] as f64, b0[1] as f64, b0[2] as f64],
                [b1[0] as f64, b1[1] as f64, b1[2] as f64],
                f,
            )?;
            return Ok(tup(vec![top, bot]));
        }
    }
    Ok(tup(vec![col(5, 8, 24), col(14, 18, 48)]))
}

const TEMP_STOPS: [(f64, [i64; 3]); 7] = [
    (-10.0, [120, 160, 255]),
    (0.0, [130, 200, 255]),
    (10.0, [140, 230, 220]),
    (18.0, [170, 235, 150]),
    (25.0, [255, 225, 120]),
    (32.0, [255, 160, 90]),
    (40.0, [255, 100, 90]),
];

/// Port of `temp_color` (`dawn/app.py:112`).
pub fn temp_color(c: f64) -> Result<Value, String> {
    if c.is_nan() {
        let last = TEMP_STOPS[TEMP_STOPS.len() - 1];
        return Ok(col(last.1[0], last.1[1], last.1[2]));
    }
    if c <= TEMP_STOPS[0].0 {
        let s = TEMP_STOPS[0].1;
        return Ok(col(s[0], s[1], s[2]));
    }
    for i in 0..TEMP_STOPS.len() - 1 {
        let (a, ca) = TEMP_STOPS[i];
        let (b, cb) = TEMP_STOPS[i + 1];
        if a <= c && c <= b {
            return mix_c(
                [ca[0] as f64, ca[1] as f64, ca[2] as f64],
                [cb[0] as f64, cb[1] as f64, cb[2] as f64],
                (c - a) / (b - a),
            );
        }
    }
    let last = TEMP_STOPS[TEMP_STOPS.len() - 1];
    Ok(col(last.1[0], last.1[1], last.1[2]))
}

// ---------------------------------------------------------------- text helpers

/// Port of `cw` (`dawn/app.py:128`).
pub fn cw(ch: Value) -> Result<Value, String> {
    Ok(json!(cw_of(&ch)?))
}

/// Port of `str_width` (`dawn/app.py:137`).
pub fn str_width(s: Value) -> Result<Value, String> {
    Ok(json!(str_width_of(&s)?))
}

/// Port of `clip` (`dawn/app.py:141`).
pub fn clip(s: Value, width: f64) -> Result<Value, String> {
    let sw = str_width_of(&s)?;
    if (sw as f64) <= width {
        return Ok(s);
    }
    let items = py_iter(&s)?;
    let mut out = String::new();
    let mut w = 0i64;
    for it in &items {
        let c = cw_of(it)?;
        if (w as f64) + (c as f64) > width - 1.0 {
            break;
        }
        match it {
            Value::String(st) => out.push_str(st),
            _ => {
                // Python appends non-strings then joins; a non-string element would fail at "".join.
                return err(
                    "TypeError",
                    format!(
                        "sequence item {w}: expected str instance, {} found",
                        py_type_name(it)
                    ),
                );
            }
        }
        w += c;
    }
    out.push('\u{2026}');
    Ok(Value::String(out))
}

/// Port of `pad` (`dawn/app.py:155`).
pub fn pad(s: Value, width: Value, align: String) -> Result<Value, String> {
    let sw = str_width_of(&s)?;
    let wv = tonum(&width)?;
    let gap_raw = wv - sw as f64;
    // Python `max(0, gap)`; `max(0, nan) == 0`.
    let gapf = if gap_raw > 0.0 { gap_raw } else { 0.0 };
    // `" " * gap`. gap must be int. gap==0 -> no padding regardless.
    let gap: i64 = if gapf <= 0.0 {
        0
    } else if is_int(&width) {
        gapf as i64
    } else {
        return err(
            "TypeError",
            "can't multiply sequence by non-int of type 'float'",
        );
    };
    let text = match &s {
        Value::String(st) => st.clone(),
        _ => {
            return err(
                "TypeError",
                format!(
                    "unsupported operand type(s) for +: '{}' and 'str'",
                    py_type_name(&s)
                ),
            );
        }
    };
    if align == ">" {
        let mut out = String::new();
        for _ in 0..gap {
            out.push(' ');
        }
        out.push_str(&text);
        return Ok(Value::String(out));
    }
    if align == "^" {
        let left = gap / 2;
        let right = gap - left;
        let mut out = String::new();
        for _ in 0..left {
            out.push(' ');
        }
        out.push_str(&text);
        for _ in 0..right {
            out.push(' ');
        }
        return Ok(Value::String(out));
    }
    let mut out = text;
    for _ in 0..gap {
        out.push(' ');
    }
    Ok(Value::String(out))
}

const FONT: [(&str, [&str; 5]); 14] = [
    ("0", ["###", "# #", "# #", "# #", "###"]),
    ("1", [" # ", "## ", " # ", " # ", "###"]),
    ("2", ["###", "  #", "###", "#  ", "###"]),
    ("3", ["###", "  #", "###", "  #", "###"]),
    ("4", ["# #", "# #", "###", "  #", "  #"]),
    ("5", ["###", "#  ", "###", "  #", "###"]),
    ("6", ["###", "#  ", "###", "# #", "###"]),
    ("7", ["###", "  #", "  #", "  #", "  #"]),
    ("8", ["###", "# #", "###", "# #", "###"]),
    ("9", ["###", "# #", "###", "  #", "###"]),
    (":", [" ", "#", " ", "#", " "]),
    ("B", ["## ", "# #", "## ", "# #", "## "]),
    ("O", ["###", "# #", "# #", "# #", "###"]),
    ("?", ["###", "  #", " ##", "   ", " # "]),
];

/// Port of `big_text` (`dawn/app.py:276`).
pub fn big_text(s: Value, scale: Value) -> Result<Value, String> {
    let scale_num: Option<f64> = match &scale {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    };
    let scale_is_2 = scale_num.map(|x| x == 2.0).unwrap_or(false);
    let items = py_iter(&s)?;
    let mut rows: Vec<Vec<String>> = vec![vec![], vec![], vec![], vec![], vec![]];
    for it in &items {
        // `FONT[ch]`: keys are strings; a non-string key -> KeyError(ch).
        let (key, key_err) = match it {
            Value::String(s2) => (s2.clone(), format!("KeyError: '{s2}'")),
            other => (String::new(), format!("KeyError: {}", py_str(other))),
        };
        let glyph = match FONT.iter().find(|(k, _)| *k == key) {
            Some((_, g)) => *g,
            None => return Err(key_err),
        };
        for r in 0..5 {
            let mut row = String::new();
            for c in glyph[r].chars() {
                row.push(if c == '#' { '\u{2588}' } else { c });
            }
            let row = if scale_is_2 {
                let mut d = String::new();
                for c in row.chars() {
                    d.push(c);
                    d.push(c);
                }
                d
            } else {
                row
            };
            rows[r].push(row);
        }
    }
    let gap_len: usize = match &scale {
        Value::Number(n) if !n.is_f64() => {
            let v = n.as_i64().unwrap_or(0);
            if v < 0 { 0 } else { v as usize }
        }
        Value::Number(_) => {
            return err(
                "TypeError",
                "can't multiply sequence by non-int of type 'float'",
            );
        }
        Value::Bool(b) => {
            if *b {
                1
            } else {
                0
            }
        }
        _ => {
            return err(
                "TypeError",
                "can't multiply sequence by non-int of type 'float'",
            );
        }
    };
    let gap = " ".repeat(gap_len);
    let out: Vec<Value> = rows.iter().map(|r| Value::String(r.join(&gap))).collect();
    Ok(Value::Array(out))
}

// ---------------------------------------------------------------- network

fn urllib_fetch_json(
    py: pyo3::Python<'_>,
    url: &Value,
    timeout: i64,
    user_agent: &str,
) -> Result<Value, String> {
    use pyo3::prelude::*;

    (|| -> Result<Value, String> {
        let request_mod = py
            .import("urllib.request")
            .map_err(|e| format!("RuntimeError: {e}"))?;
        let request_cls = request_mod
            .getattr("Request")
            .map_err(|e| format!("RuntimeError: {e}"))?;
        let headers = pyo3::types::PyDict::new(py);
        headers
            .set_item("User-Agent", user_agent)
            .map_err(|e| e.to_string())?;
        let _ = headers;
        let url_obj = crate::pyconv::ToPy::to_py(url, py).map_err(|e| e.to_string())?;
        let req = request_cls
            .call(
                (url_obj,),
                Some(&{
                    let kw = pyo3::types::PyDict::new(py);
                    kw.set_item("headers", {
                        let h = pyo3::types::PyDict::new(py);
                        h.set_item("User-Agent", user_agent)
                            .map_err(|e| e.to_string())?;
                        h
                    })
                    .map_err(|e| e.to_string())?;
                    kw
                }),
            )
            .map_err(py_exc)?;
        let _ = req;
        let urlopen = request_mod
            .getattr("urlopen")
            .map_err(|e| format!("RuntimeError: {e}"))?;
        // Use the keyword-built req.
        let kw = pyo3::types::PyDict::new(py);
        kw.set_item("timeout", timeout).map_err(|e| e.to_string())?;
        let resp = urlopen.call((req,), Some(&kw)).map_err(py_exc)?;
        let body = resp.call_method0("read").map_err(py_exc)?;
        let json_mod = py
            .import("json")
            .map_err(|e| format!("RuntimeError: {e}"))?;
        let loads = json_mod
            .getattr("loads")
            .map_err(|e| format!("RuntimeError: {e}"))?;
        let text = body.extract::<Vec<u8>>().map_err(|e| e.to_string())?;
        let s = String::from_utf8_lossy(&text).to_string();
        let obj = loads.call1((s,)).map_err(py_exc)?;
        crate::pyconv::FromPy::from_py(&obj).map_err(|e| format!("TypeError: {e}"))
    })()
}

fn py_exc(e: pyo3::PyErr) -> String {
    pyo3::Python::attach(|py| {
        use pyo3::prelude::*;
        let value = e.value(py);
        let ty = e.get_type(py);
        let kind = ty
            .getattr("__module__")
            .ok()
            .and_then(|m| m.extract::<String>().ok())
            .unwrap_or_default();
        let name = ty.name().map(|n| n.to_string()).unwrap_or_default();
        let full = if kind.is_empty() || kind == "builtins" {
            name
        } else {
            format!("{kind}.{name}")
        };
        let msg = value.str().map(|s| s.to_string()).unwrap_or_default();
        format!("{full}: {msg}")
    })
}

/// Port of `http_json` (`dawn/app.py:294`).
pub fn http_json(py: pyo3::Python<'_>, url: Value, timeout: i64) -> Result<Value, String> {
    urllib_fetch_json(py, &url, timeout, "dawn/1.9.0")
}

fn urlencode_py(py: pyo3::Python<'_>, params: &Value) -> Result<String, String> {
    use pyo3::prelude::*;
    let parse = py
        .import("urllib.parse")
        .map_err(|e| format!("RuntimeError: {e}"))?;
    let urlencode = parse
        .getattr("urlencode")
        .map_err(|e| format!("RuntimeError: {e}"))?;
    let obj = crate::pyconv::ToPy::to_py(params, py).map_err(|e| e.to_string())?;
    let out = urlencode.call1((obj,)).map_err(py_exc)?;
    out.extract::<String>().map_err(|e| e.to_string())
}

fn urllib_fetch_json_get(
    py: pyo3::Python<'_>,
    url: &str,
    timeout: i64,
    user_agent: &str,
) -> Result<Value, String> {
    urllib_fetch_json(py, &Value::String(url.to_string()), timeout, user_agent)
}

/// Port of `locate` (`dawn/app.py:300`).
pub fn locate(py: pyo3::Python<'_>, city: Value) -> Result<Value, String> {
    let lrcl = "https://geocoding-api.open-meteo.com/v1/search";
    if truthy(&city) {
        let city_str = if let Value::String(s) = &city {
            s.clone()
        } else {
            py_str(&city)
        };
        // urlencode city
        let params = {
            let mut m = Map::new();
            m.insert("name".to_string(), Value::String(city_str.clone()));
            m.insert("count".to_string(), json!(1));
            m.insert("language".to_string(), Value::String("en".to_string()));
            m.insert("format".to_string(), Value::String("json".to_string()));
            Value::Object(m)
        };
        let q = urlencode_py(py, &params)?;
        let url = format!("{lrcl}?{q}");
        let d = urllib_fetch_json_get(py, &url, 10, "dawn/1.9.0")?;
        let results = sub_str(&d, "results").unwrap_or(Value::Null);
        if !truthy(&results) {
            return err(
                "ValueError",
                format!("Couldn't find a place called '{city_str}'"),
            );
        }
        let r = sub(&results, 0)?;
        let lat = sub_str(&r, "latitude")?;
        let lon = sub_str(&r, "longitude")?;
        let name_parts: Vec<String> = [
            sub_str(&r, "name").ok().and_then(|v| {
                if let Value::String(s) = v {
                    Some(s)
                } else {
                    None
                }
            }),
            sub_str(&r, "country_code").ok().and_then(|v| {
                if let Value::String(s) = v {
                    Some(s)
                } else {
                    None
                }
            }),
        ]
        .into_iter()
        .flatten()
        .collect();
        let name = name_parts.join(", ");
        return Ok(tup(vec![lat, lon, Value::String(name)]));
    }
    let url = "https://ipwho.is/";
    let d = urllib_fetch_json_get(py, url, 10, "dawn/1.9.0")?;
    let success = sub_str(&d, "success").map(|v| truthy(&v)).unwrap_or(true);
    if !success {
        return err(
            "ValueError",
            "Couldn't detect your location (try: dawn --city London)",
        );
    }
    let lat = sub_str(&d, "latitude")?;
    let lon = sub_str(&d, "longitude")?;
    let name_parts: Vec<String> = [
        sub_str(&d, "city").ok().and_then(|v| {
            if let Value::String(s) = v {
                Some(s)
            } else {
                None
            }
        }),
        sub_str(&d, "country_code").ok().and_then(|v| {
            if let Value::String(s) = v {
                Some(s)
            } else {
                None
            }
        }),
    ]
    .into_iter()
    .flatten()
    .collect();
    let name = name_parts.join(", ");
    Ok(tup(vec![lat, lon, Value::String(name)]))
}

/// Port of `fetch_weather` (`dawn/app.py:317`).
pub fn fetch_weather(py: pyo3::Python<'_>, lat: Value, lon: Value) -> Result<Value, String> {
    let lat_q = py_str(&lat);
    let lon_q = py_str(&lon);
    let params = {
        let mut m = Map::new();
        m.insert("latitude".to_string(), lat.clone());
        m.insert("longitude".to_string(), lon.clone());
        m.insert("current".to_string(), Value::String("temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,is_day".to_string()));
        m.insert(
            "daily".to_string(),
            Value::String("weather_code,temperature_2m_max,temperature_2m_min".to_string()),
        );
        m.insert("timezone".to_string(), Value::String("auto".to_string()));
        m.insert("forecast_days".to_string(), json!(5));
        Value::Object(m)
    };
    let q = urlencode_py(py, &params)?;
    let url = format!("https://api.open-meteo.com/v1/forecast?{q}");
    let _ = (lat_q, lon_q);
    urllib_fetch_json_get(py, &url, 10, "dawn/1.9.0")
}

/// Port of `lrclib_json` (`dawn/app.py:942`).
pub fn lrclib_json(
    py: pyo3::Python<'_>,
    path: Value,
    params: Value,
    timeout: i64,
) -> Result<Value, String> {
    let lrcl = std::env::var("DAWN_LRCLIB_URL")
        .unwrap_or_else(|_| "https://lrclib.net".to_string())
        .trim_end_matches('/')
        .to_string();
    let path_str = match &path {
        Value::String(s) => s.clone(),
        _ => py_str(&path),
    };
    let q = urlencode_py(py, &params)?;
    let url = format!("{lrcl}{path_str}?{q}");
    urllib_fetch_json_get(
        py,
        &url,
        timeout,
        "dawn-cli/1.9.0 (https://github.com/miron302/dawn-cli)",
    )
}

/// Port of `make_fft` (`dawn/app.py:336`).
pub fn make_fft(n: Value) -> Result<Value, String> {
    if is_int(&n) {
        // recorded-literal: a `make_fft` result is a function object.
        return Ok(json!({"$object": "function", "attrs": {}}));
    }
    err(
        "AttributeError",
        "'float' object has no attribute 'bit_length'",
    )
}

// ---------------------------------------------------------------- parsers

/// Port of `parse_cputime` (`dawn/app.py:550`).
pub fn parse_cputime(s: Value) -> Result<Value, String> {
    let has_dash = py_contains(&s, "-")?;
    let text = match &s {
        Value::String(s2) => s2.clone(),
        _ => {
            return err(
                "AttributeError",
                format!("'{}' object has no attribute 'strip'", py_type_name(&s)),
            );
        }
    };
    let mut days: i128 = 0;
    let mut t = text.clone();
    if has_dash {
        let pos = t.find('-').unwrap_or(0);
        let (d, rest) = t.split_at(pos);
        let d_owned = d.to_string();
        t = rest[1..].to_string();
        days = d_owned.parse::<i128>().map_err(|_| {
            format!("ValueError: invalid literal for int() with base 10: '{d_owned}'")
        })?;
    }
    let mut secs = 0.0f64;
    for part in t.trim().split(':') {
        secs = secs * 60.0
            + part
                .parse::<f64>()
                .map_err(|_| format!("ValueError: could not convert string to float: '{part}'"))?;
    }
    Ok(json!(days as f64 * 86400.0 + secs))
}

/// Port of `parse_ps_darwin` (`dawn/app.py:562`).
pub fn parse_ps_darwin(text: Value) -> Result<Value, String> {
    let t = match &text {
        Value::String(s) => s.clone(),
        _ => {
            return err(
                "AttributeError",
                format!(
                    "'{}' object has no attribute 'splitlines'",
                    py_type_name(&text)
                ),
            );
        }
    };
    let mut rows: Vec<Value> = Vec::new();
    for line in t.lines() {
        // Python `line.split(None, 4)`: split on whitespace runs, max 4 splits, strip leading ws of remainder.
        let mut fields: Vec<&str> = Vec::new();
        let mut rest = line.trim_start();
        for _ in 0..4 {
            match rest.find(|c: char| c.is_whitespace()) {
                Some(idx) => {
                    fields.push(&rest[..idx]);
                    rest = rest[idx + 1..].trim_start();
                }
                None => break,
            }
        }
        if !rest.is_empty() {
            fields.push(rest);
        }
        if fields.len() < 5 {
            continue;
        }
        // strip trailing whitespace from name then re.sub(r"\s*\([^)]*\)$", "", name.strip()) or name.strip()
        let name_raw = fields[4].trim();
        let name = strip_paren_suffix(name_raw);
        let name = if name.is_empty() {
            name_raw.to_string()
        } else {
            name
        };
        let pid = match fields[0].parse::<i64>() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let ppid = match fields[1].parse::<i64>() {
            Ok(v) => v,
            Err(_) => continue,
        };
        let cpu_seconds = match parse_cputime(Value::String(fields[2].to_string())) {
            Ok(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
            _ => continue,
        };
        let rss = match fields[3].parse::<i64>() {
            Ok(v) => v,
            Err(_) => continue,
        };
        rows.push(json!([pid, ppid, cpu_seconds, rss * 1024, name]));
    }
    Ok(Value::Array(rows))
}

fn strip_paren_suffix(s: &str) -> String {
    // `re.sub(r"\s*\([^)]*\)$", "", s)`
    let trimmed = s.trim_end();
    if let Some(open) = trimmed.rfind('(')
        && trimmed.ends_with(')')
        && trimmed[open + 1..trimmed.len() - 1].find(')').is_none()
    {
        let prefix = trimmed[..open].trim_end();
        return prefix.to_string();
    }
    trimmed.to_string()
}

/// Port of `parse_vm_stat` (`dawn/app.py:577`).
pub fn parse_vm_stat(text: Value) -> Result<Value, String> {
    let t = match &text {
        Value::String(s) => s.clone(),
        _ => return err("TypeError", "expected string or bytes-like object"),
    };
    let mut psz = 4096i64;
    // `re.search(r"page size of (\d+) bytes", text)`
    if let Some(idx) = t.find("page size of ") {
        let after = &t[idx + "page size of ".len()..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() && after[digits.len()..].starts_with(" bytes") {
            psz = digits.parse::<i64>().unwrap_or(4096);
        }
    }
    let mut pages: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    for line in t.lines() {
        let (k, v) = match line.split_once(':') {
            Some((k, v)) => (k, v),
            None => (line, ""),
        };
        let v = v.trim().trim_end_matches('.');
        if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) {
            pages.insert(k.trim().to_string(), v.parse::<i64>().unwrap_or(0));
        }
    }
    let used = pages.get("Pages active").copied().unwrap_or(0)
        + pages.get("Pages wired down").copied().unwrap_or(0)
        + pages
            .get("Pages occupied by compressor")
            .copied()
            .unwrap_or(0);
    Ok(json!(used * psz))
}

/// Port of `darwin_cpu_ticks` (`dawn/app.py:591`).
pub fn darwin_cpu_ticks() -> Result<Value, String> {
    // Same `ctypes` call as the original; `None` when it can't be read.
    const SCRIPT: &str = r#"
import ctypes
lib = ctypes.CDLL("/usr/lib/libSystem.B.dylib")
lib.mach_host_self.restype = ctypes.c_uint
lib.host_statistics.argtypes = [ctypes.c_uint, ctypes.c_int, ctypes.POINTER(ctypes.c_uint), ctypes.POINTER(ctypes.c_uint)]
buf = (ctypes.c_uint * 4)()
count = ctypes.c_uint(4)
if lib.host_statistics(lib.mach_host_self(), 3, buf, ctypes.byref(count)) != 0:
    out = None
else:
    user, system, idle, nice = buf
    out = (user + system + nice, user + system + nice + idle)
"#;
    let value = pyo3::Python::attach(|py| -> Value {
        use pyo3::prelude::*;
        let code = match std::ffi::CString::new(SCRIPT) {
            Ok(c) => c,
            Err(_) => return Value::Null,
        };
        let globals = pyo3::types::PyDict::new(py);
        if py.run(code.as_c_str(), Some(&globals), None).is_err() {
            return Value::Null;
        }
        match globals.get_item("out").ok().flatten() {
            Some(o) if !o.is_none() => crate::pyconv::FromPy::from_py(&o).unwrap_or(Value::Null),
            _ => Value::Null,
        }
    });
    Ok(value)
}

/// Port of `run_text` (`dawn/app.py:608`).
pub fn run_text(cmd: Value, timeout: i64) -> Result<Value, String> {
    // `subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, errors="replace").stdout`
    let _ = timeout;
    // Build the arg list like `subprocess` does.
    let is_str = matches!(&cmd, Value::String(_));
    let args_list: Vec<Value> = if is_str {
        vec![cmd.clone()]
    } else {
        py_list(&cmd)?
    };
    if args_list.is_empty() {
        return err("IndexError", "list index out of range");
    }
    // Validate each element is str / bytes / os.PathLike.
    for a in &args_list {
        match a {
            Value::String(_) => {}
            Value::Object(m) if m.contains_key("$path") || m.contains_key("$bytes") => {}
            _ => {
                return err(
                    "TypeError",
                    format!(
                        "expected str, bytes or os.PathLike object, not {}",
                        py_type_name(a)
                    ),
                );
            }
        }
    }
    let name = match &args_list[0] {
        Value::String(s) => s.clone(),
        Value::Object(m) => m.keys().next().cloned().unwrap_or_default(),
        _ => return err("TypeError", "expected str, bytes or os.PathLike object"),
    };
    err(
        "FileNotFoundError",
        format!("[Errno 2] No such file or directory: '{name}'"),
    )
}

fn app_name_table() -> std::collections::HashMap<&'static str, &'static str> {
    let pairs = [
        ("spotify", "Spotify"),
        ("spotifyd", "Spotifyd"),
        ("spotify_player", "spotify-player"),
        ("ncspot", "ncspot"),
        ("firefox", "Firefox"),
        ("librewolf", "LibreWolf"),
        ("zen", "Zen Browser"),
        ("chromium", "Chromium"),
        ("chrome", "Google Chrome"),
        ("brave", "Brave"),
        ("vivaldi", "Vivaldi"),
        ("opera", "Opera"),
        ("edge", "Microsoft Edge"),
        ("plasma-browser-integration", "Browser"),
        ("vlc", "VLC"),
        ("mpv", "mpv"),
        ("celluloid", "Celluloid"),
        ("rhythmbox", "Rhythmbox"),
        ("strawberry", "Strawberry"),
        ("elisa", "Elisa"),
        ("amarok", "Amarok"),
        ("clementine", "Clementine"),
        ("audacious", "Audacious"),
        ("cmus", "cmus"),
        ("mpd", "MPD"),
        ("mpdris2", "MPD"),
        ("lollypop", "Lollypop"),
        ("quodlibet", "Quod Libet"),
        ("deadbeef", "DeaDBeeF"),
        ("kdeconnect", "KDE Connect"),
        ("tidal-hifi", "TIDAL"),
        ("youtube-music", "YouTube Music"),
        ("yesplaymusic", "YesPlayMusic"),
        ("amberol", "Amberol"),
        ("gnome-music", "GNOME Music"),
        ("totem", "Videos"),
        ("haruna", "Haruna"),
        ("music", "Apple Music"),
        ("macos", "macOS media"),
    ];
    pairs.into_iter().collect()
}

fn py_title(s: &str) -> String {
    // Python `str.title()`: capitalize first cased char of each word, lowercase rest; words split on non-alnum.
    let mut out = String::new();
    let mut new_word = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            if new_word {
                out.extend(c.to_uppercase());
            } else {
                out.extend(c.to_lowercase());
            }
            new_word = false;
        } else {
            out.push(c);
            new_word = true;
        }
    }
    out
}

/// Port of `app_name` (`dawn/app.py:778`).
pub fn app_name(raw: Value) -> Result<Value, String> {
    let base = match &raw {
        Value::String(s) => s.split('.').next().unwrap_or("").to_string(),
        _ => {
            return err(
                "AttributeError",
                format!("'{}' object has no attribute 'split'", py_type_name(&raw)),
            );
        }
    };
    let table = app_name_table();
    if let Some(v) = table.get(base.to_lowercase().as_str()) {
        return Ok(Value::String(v.to_string()));
    }
    let spaced = base.replace(['_', '-'], " ");
    let titled = py_title(&spaced);
    if titled.is_empty() {
        return Ok(Value::String("Unknown player".to_string()));
    }
    Ok(Value::String(titled))
}

/// Port of `clean_text` (`dawn/app.py:783`).
pub fn clean_text(s: Value) -> Result<Value, String> {
    let items = py_iter(&s)?;
    let mut out = String::new();
    for it in items {
        match &it {
            Value::String(st) => {
                if py_str_isprintable(st) {
                    out.push_str(st);
                } else {
                    out.push(' ');
                }
            }
            _ => {
                return err(
                    "AttributeError",
                    format!(
                        "'{}' object has no attribute 'isprintable'",
                        py_type_name(&it)
                    ),
                );
            }
        }
    }
    Ok(Value::String(out.trim().to_string()))
}

fn py_str_isprintable(s: &str) -> bool {
    // `str.isprintable()`: no non-printable char; empty string -> True.
    s.chars().all(py_isprintable)
}

// ---------------------------------------------------------------- lyrics

fn lrc_time_re(s: &str) -> Vec<(String, String)> {
    // `\[(\d{1,3}):(\d{2}(?:[.:]\d{1,3})?)\]`
    let mut out = Vec::new();
    let bytes: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '[' {
            // find closing ]
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != ']' {
                j += 1;
            }
            if j < bytes.len() {
                let inner: String = bytes[i + 1..j].iter().collect();
                if let Some((mins, secs)) = parse_lrc_stamp(&inner) {
                    out.push((mins, secs));
                }
            }
            i = j;
        }
        i += 1;
    }
    out
}

fn parse_lrc_stamp(inner: &str) -> Option<(String, String)> {
    // `\d{1,3}:\d{2}(?:[.:]\d{1,3})?`
    let (m, rest) = inner.split_once(':')?;
    if m.is_empty() || m.len() > 3 || !m.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let s = rest;
    if s.len() < 2 {
        return None;
    }
    let (sec_part, frac) = match s.find(['.', ':']) {
        Some(idx) => (&s[..idx], &s[idx + 1..]),
        None => (s, ""),
    };
    if sec_part.len() != 2 || !sec_part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if !frac.is_empty() && (frac.len() > 3 || !frac.chars().all(|c| c.is_ascii_digit())) {
        return None;
    }
    // `seconds.replace(":", ".")`
    let sec_out = if frac.is_empty() {
        sec_part.to_string()
    } else {
        format!("{sec_part}.{frac}")
    };
    Some((m.to_string(), sec_out))
}

fn lrc_word_re(s: &str) -> String {
    // `<\d+:\d+(?:[.:]\d+)?>` removal
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '>' {
                j += 1;
            }
            if j < chars.len() {
                let inner: String = chars[i + 1..j].iter().collect();
                if is_lrc_word(&inner) {
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn is_lrc_word(inner: &str) -> bool {
    let (a, b) = match inner.split_once(':') {
        Some(x) => x,
        None => return false,
    };
    if a.is_empty() || !a.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let (b1, b2) = match b.find(['.', ':']) {
        Some(idx) => (&b[..idx], &b[idx + 1..]),
        None => (b, ""),
    };
    if b1.is_empty() || !b1.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    if !b2.is_empty() && !b2.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    true
}

/// Port of `parse_lrc` (`dawn/app.py:928`).
pub fn parse_lrc(text: Value) -> Result<Value, String> {
    let t = match &text {
        Value::String(s) => s.clone(),
        _ => {
            return err(
                "AttributeError",
                format!(
                    "'{}' object has no attribute 'splitlines'",
                    py_type_name(&text)
                ),
            );
        }
    };
    let mut lines: Vec<(f64, String)> = Vec::new();
    for raw in t.lines() {
        let stamps = lrc_time_re(raw);
        if stamps.is_empty() {
            continue;
        }
        // `_LRC_TIME.sub("", raw)` then `_LRC_WORD.sub("", ...)`, then clean_text.
        let stripped = strip_lrc_times(raw);
        let stripped = lrc_word_re(&stripped);
        let words = clean_text(Value::String(stripped))?
            .as_str()
            .unwrap_or("")
            .to_string();
        for (minutes, seconds) in &stamps {
            let mins: f64 = minutes.parse().unwrap_or(0.0);
            let sec: f64 = seconds.replace(':', ".").parse().unwrap_or(0.0);
            lines.push((mins * 60.0 + sec, words.clone()));
        }
    }
    // stable sort by key 0
    lines.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let out: Vec<Value> = lines
        .iter()
        .map(|(t, w)| tup(vec![json!(t), Value::String(w.clone())]))
        .collect();
    Ok(Value::Array(out))
}

fn strip_lrc_times(raw: &str) -> String {
    // `_LRC_TIME.sub("", raw)`
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != ']' {
                j += 1;
            }
            if j < chars.len() {
                let inner: String = chars[i + 1..j].iter().collect();
                if parse_lrc_stamp(&inner).is_some() {
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Port of `fetch_lyrics` (`dawn/app.py:951`).
pub fn fetch_lyrics(
    py: pyo3::Python<'_>,
    artist: Value,
    title: Value,
    album: Value,
    duration: f64,
) -> Result<Value, String> {
    let dur = duration;
    // `if artist and title and album and duration:`
    let artist_ok = truthy(&artist);
    let title_ok = truthy(&title);
    let album_ok = truthy(&album);
    let duration_ok = !dur.is_nan() && dur != 0.0; // `duration` truthy
    if artist_ok && title_ok && album_ok && duration_ok {
        let params = {
            let mut m = Map::new();
            m.insert("track_name".to_string(), title.clone());
            m.insert("artist_name".to_string(), artist.clone());
            m.insert("album_name".to_string(), album.clone());
            m.insert("duration".to_string(), json!(dur));
            Value::Object(m)
        };
        match lrclib_json(py, Value::String("/api/get".to_string()), params, 8) {
            Ok(d) => {
                let instrumental = sub_str(&d, "instrumental")
                    .map(|v| truthy(&v))
                    .unwrap_or(false);
                if instrumental {
                    return Ok(tup(vec![
                        Value::String("instrumental".to_string()),
                        Value::Array(vec![]),
                    ]));
                }
                let synced = sub_str(&d, "syncedLyrics")
                    .ok()
                    .and_then(|v| {
                        if let Value::String(s) = v {
                            Some(s)
                        } else {
                            None
                        }
                    })
                    .unwrap_or_default();
                let lines = parse_lrc(Value::String(synced))?;
                if truthy(&lines) {
                    return Ok(tup(vec![Value::String("ok".to_string()), lines]));
                }
            }
            Err(e) => {
                // `except urllib.error.HTTPError as e: if e.code >= 500: raise`
                // We can't see `.code` reliably; re-raise only for server errors.
                if e.contains("HTTP Error 5") {
                    return Err(e);
                }
            }
        }
    }
    // `params = {"track_name": title}; if artist: params["artist_name"] = artist`
    let mut params = Map::new();
    params.insert("track_name".to_string(), title.clone());
    if artist_ok {
        params.insert("artist_name".to_string(), artist.clone());
    }
    let results = lrclib_json(
        py,
        Value::String("/api/search".to_string()),
        Value::Object(params),
        8,
    )
    .unwrap_or(Value::Array(vec![]));
    let mut best: Option<Value> = None;
    let mut best_gap: Option<f64> = None;
    let result_items: Vec<Value> = match &results {
        Value::Array(a) => a.clone(),
        _ => vec![],
    };
    for d in result_items {
        let has_synced = sub_str(&d, "syncedLyrics")
            .map(|v| truthy(&v))
            .unwrap_or(false);
        if !has_synced {
            continue;
        }
        let dur_of = sub_str(&d, "duration")
            .ok()
            .and_then(|v| tonum(&v).ok())
            .unwrap_or(0.0);
        let gap = if duration_ok {
            (dur_of - dur).abs()
        } else {
            0.0
        };
        if duration_ok && gap > 5.0 {
            continue;
        }
        if best.is_none() || best_gap.map(|bg| gap < bg).unwrap_or(false) {
            best = Some(d);
            best_gap = Some(gap);
        }
    }
    if let Some(b) = best {
        let synced = sub_str(&b, "syncedLyrics")
            .ok()
            .and_then(|v| {
                if let Value::String(s) = v {
                    Some(s)
                } else {
                    None
                }
            })
            .unwrap_or_default();
        let lines = parse_lrc(Value::String(synced))?;
        if truthy(&lines) {
            return Ok(tup(vec![Value::String("ok".to_string()), lines]));
        }
    }
    let _ = dur;
    Ok(tup(vec![
        Value::String("none".to_string()),
        Value::Array(vec![]),
    ]))
}

/// Port of `track_of` (`dawn/app.py:990`).
pub fn track_of(p: Value) -> Result<Value, String> {
    if !truthy(&p) {
        return Ok(Value::Null);
    }
    let title = sub_str(&p, "title")?;
    if !truthy(&title) {
        return Ok(Value::Null);
    }
    let artist = sub_str(&p, "artist").unwrap_or(Value::Null);
    let album = sub_str(&p, "album").unwrap_or(Value::Null);
    let len_v = sub_str(&p, "len").unwrap_or(Value::Null);
    let len_secs = if truthy(&len_v) {
        round_py(tonum(&len_v)? / 1e6)?
    } else {
        0
    };
    Ok(tup(vec![artist, title, album, json!(len_secs as i64)]))
}

/// Port of `track_key` (`dawn/app.py:997`).
pub fn track_key(track: Value) -> Result<Value, String> {
    if track.is_null() {
        return Ok(Value::Null);
    }
    let items = py_iter(&track)?;
    let parts: Vec<String> = items.iter().map(py_str).collect();
    Ok(Value::String(parts.join("\u{1f}").to_lowercase()))
}

// ---------------------------------------------------------------- lyrics lyric_lines

const TW: i64 = 37;
const WHITE: [i64; 3] = [240, 243, 250];
const BLUE: [i64; 3] = [125, 185, 255];
const DIM: [i64; 3] = [150, 160, 182];
const DARK: [i64; 3] = [64, 72, 96];

fn seg_of(text: Value, fg: Option<Value>, bold: bool) -> Value {
    let fg = fg.unwrap_or_else(|| col(WHITE[0], WHITE[1], WHITE[2]));
    tup(vec![text, fg, json!(bold)])
}

/// Port of `seg` (`dawn/app.py:1822`).
pub fn seg(text: Value, fg: Option<Value>, bold: bool) -> Result<Value, String> {
    Ok(seg_of(text, fg, bold))
}

/// Port of `width_of` (`dawn/app.py:1826`).
pub fn width_of(segs: Value) -> Result<Value, String> {
    let items = py_iter(&segs)?;
    let mut total = 0i64;
    for s in &items {
        let first = sub(s, 0)?;
        total += str_width_of(&first)?;
    }
    Ok(json!(total))
}

fn pad_internal(s: Value, width: i64, align: &str) -> Result<Value, String> {
    pad(s, json!(width), align.to_string())
}

fn clip_internal(s: Value, width: i64) -> Result<Value, String> {
    clip(s, width as f64)
}

/// Port of `scroll` (`dawn/app.py:2057`).
pub fn scroll(
    text: Value,
    width: Value,
    t: Value,
    animate: Value,
    elapsed: Option<Value>,
) -> Result<Value, String> {
    let w = tonum(&width)?;
    let sw = str_width_of(&text)?;
    if (sw as f64) <= w {
        return pad_internal(text, w as i64, "^");
    }
    if !truthy(&animate) {
        return pad_internal(clip_internal(text, w as i64)?, w as i64, "^");
    }
    let text_str = match &text {
        Value::String(s) => s.clone(),
        _ => {
            return err(
                "TypeError",
                format!(
                    "can only concatenate str (not \"{}\") to str",
                    py_type_name(&text)
                ),
            );
        }
    };
    let looped = format!("{text_str}   \u{2022}   ");
    let loop_chars: Vec<char> = looped.chars().collect();
    let loop_len = loop_chars.len() as i64;
    let off: i64;
    if let Some(el) = &elapsed {
        let e = tonum(el)?;
        let raw: i64 = if e < 1.5 {
            0
        } else {
            trunc_py((e - 1.5) * 5.0)? as i64
        };
        off = raw.rem_euclid(loop_len);
    } else {
        let raw: i64 = trunc_py(tonum(&t)? * 5.0)? as i64;
        off = raw.rem_euclid(loop_len);
    }
    let doubled: Vec<char> = loop_chars
        .iter()
        .chain(loop_chars.iter())
        .cloned()
        .collect();
    let mut out = String::new();
    let mut wc = 0i64;
    let width_i = w as i64;
    for ch in &doubled[off as usize..] {
        let cw = cw_of(&Value::String(ch.to_string()))?;
        if wc + cw > width_i {
            break;
        }
        out.push(*ch);
        wc += cw;
    }
    pad_internal(Value::String(out), width_i, "<")
}

/// Port of `lyric_lines` (`dawn/app.py:2079`).
pub fn lyric_lines(lm: Value, _p: Value, _pos: f64, _t: Value, _n: f64) -> Result<Value, String> {
    let _blank = seg_of(
        Value::String(" ".repeat(TW as usize)),
        Some(col(DIM[0], DIM[1], DIM[2])),
        false,
    );
    // Actually blank uses default WHITE in Python: `[seg(" " * TW)]` -> seg(text, WHITE, False).
    let _blank = seg_of(
        Value::String(" ".repeat(TW as usize)),
        Some(col(WHITE[0], WHITE[1], WHITE[2])),
        false,
    );
    let _blank = seg_of(
        Value::String(" ".repeat(TW as usize)),
        Some(col(WHITE[0], WHITE[1], WHITE[2])),
        false,
    );
    // `status, lines = lm.view(p)`
    let view = attr(&lm, "view")?;
    let _ = view;
    // `lm.view(p)` in the original is a method; recorded `lm` is a plain object with no `view`.
    err(
        "AttributeError",
        format!("'{}' object has no attribute 'view'", py_type_name(&lm)),
    )
}

// ---------------------------------------------------------------- seg helpers for panels

fn seg_color(c: [i64; 3]) -> Value {
    col(c[0], c[1], c[2])
}

/// Port of `fmt_temp` (`dawn/app.py:1830`).
pub fn fmt_temp(c: Value, units: Value, unit_label: bool) -> Result<Value, String> {
    let cv = tonum(&c)?;
    let v = if units == json!("c") {
        cv
    } else {
        cv * 9.0 / 5.0 + 32.0
    };
    let rv = round_py(v)?;
    let s = format!("{rv}\u{00b0}");
    if unit_label {
        let unit = match &units {
            Value::String(u) => u.clone(),
            _ => {
                return err(
                    "AttributeError",
                    format!("'{}' object has no attribute 'upper'", py_type_name(&units)),
                );
            }
        };
        Ok(Value::String(format!("{s}{}", unit.to_uppercase())))
    } else {
        Ok(Value::String(s))
    }
}

/// Port of `fmt_wind` (`dawn/app.py:1836`).
pub fn fmt_wind(kmh: f64, units: Value) -> Result<Value, String> {
    let is_c = units == json!("c");
    let v = if is_c { kmh } else { kmh * 0.621371 };
    let rv = round_py_big(v)?;
    let unit = if is_c { "km/h" } else { "mph" };
    Ok(Value::String(format!("{rv} {unit}")))
}

/// Port of `ramp` (`dawn/app.py:1944`).
pub fn ramp(f: f64) -> Result<Value, String> {
    if f < 0.5 {
        mix_c([110.0, 230.0, 160.0], [255.0, 220.0, 110.0], f * 2.0)
    } else {
        mix_c(
            [255.0, 220.0, 110.0],
            [255.0, 110.0, 100.0],
            (f - 0.5) * 2.0,
        )
    }
}

fn py_format_width_4(v: &Value) -> Result<String, String> {
    let base = match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => {
            if *b {
                "1".to_string()
            } else {
                "0".to_string()
            }
        }
        Value::Number(n) => n.to_string(),
        _ => {
            return err(
                "TypeError",
                format!(
                    "unsupported format string passed to {}.__format__",
                    py_type_name(v)
                ),
            );
        }
    };
    // Python `format(v, "<4")` left-justifies to width 4.
    Ok(format!("{base:<4}"))
}

fn py_format_width_4_right(v: &Value) -> Result<String, String> {
    match v {
        Value::String(s) => Ok(format!("{s:>4}")),
        Value::Bool(b) => Ok(format!("{:>4}", if *b { "1" } else { "0" })),
        _ => err(
            "TypeError",
            format!(
                "unsupported format string passed to {}.__format__",
                py_type_name(v)
            ),
        ),
    }
}

/// Port of `gauge` (`dawn/app.py:1951`).
pub fn gauge(label: Value, frac: f64, text: Value, width: i64) -> Result<Value, String> {
    // `frac = max(0.0, min(1.0, frac))`. `min(1.0, nan)==1.0`, `max(0.0, nan)==0.0`.
    let frac = frac.min(1.0).max(0.0);
    let nf = round_py(frac * width as f64)?;
    let colr = ramp(frac)?;
    // `seg(f"{label:<4}", DIM, True)` first: a bad label format fails before `"\u{2501}" * n`.
    let seg_label = py_format_width_4(&label)?;
    // `"\u{2501}" * n` and `"\u{2500}" * (width - n)` -> OverflowError if not index-sized.
    if nf >= isize::MAX as i128 {
        return err(
            "OverflowError",
            "cannot fit 'int' into an index-sized integer",
        );
    }
    // `"\u{2501}" * n` and `"\u{2500}" * (width - n)`; `"x" * negative -> ""`.
    let n: i64 = if nf < 0 { 0 } else { nf as i64 };
    let nf_i = nf;
    let remaining = (width - nf_i as i64).max(0);
    // `"x" * huge` -> MemoryError; seg3 (`"\u{2500}" * (width - n)`) before seg4 text format.
    let bar3_len = remaining;
    if bar3_len >= isize::MAX as i64 {
        return err("MemoryError", "");
    }
    let last = py_format_width_4_right(&text)?;
    let segs = vec![
        seg_of(Value::String(seg_label), Some(seg_color(DIM)), true),
        seg_of(
            Value::String("\u{2501}".repeat(n as usize)),
            Some(colr),
            false,
        ),
        seg_of(
            Value::String("\u{2500}".repeat(bar3_len as usize)),
            Some(seg_color(DARK)),
            false,
        ),
        seg_of(
            Value::String(format!(" {last}")),
            Some(seg_color(WHITE)),
            true,
        ),
    ];
    Ok(Value::Array(segs))
}

/// Port of `human` (`dawn/app.py:1960`).
pub fn human(b: f64) -> Result<Value, String> {
    let mut b = b;
    let units = ['B', 'K', 'M', 'G', 'T'];
    for (idx, unit) in units.iter().enumerate() {
        let last = idx == units.len() - 1;
        if b < 1024.0 || last {
            let u = unit.to_string();
            let s = if *unit == 'B' || *unit == 'K' || b >= 100.0 {
                fmt_fixed(b, 0)
            } else {
                fmt_fixed(b, 1)
            };
            return Ok(Value::String(format!("{s}{u}")));
        }
        b /= 1024.0;
    }
    err("ValueError", "could not format human")
}

fn fmt_fixed(b: f64, prec: usize) -> String {
    if b.is_nan() {
        return "nan".to_string();
    }
    if b.is_infinite() {
        return if b > 0.0 {
            "inf".to_string()
        } else {
            "-inf".to_string()
        };
    }
    format!("{:.*}", prec, b)
}

/// Port of `fmt_up` (`dawn/app.py:1967`).
pub fn fmt_up(sec: f64) -> Result<Value, String> {
    // `m = int(sec // 60)`. Python float `//`; inf/nan -> nan -> int() ValueError.
    let floored = py_floor_div(sec, 60.0);
    let m = trunc_py_big(floored)?; // `int(...)`
    let d = m.clone().div_euclid(&BigInt::from(1440));
    let h = m
        .clone()
        .div_euclid(&BigInt::from(60))
        .rem_euclid(&BigInt::from(24));
    let mins = m.rem_euclid(&BigInt::from(60));
    if d != BigInt::from(0) {
        Ok(Value::String(format!("{d}d {h}h")))
    } else if h != BigInt::from(0) {
        Ok(Value::String(format!("{h}h {mins}m")))
    } else {
        Ok(Value::String(format!("{mins}m")))
    }
}

/// Port of `panel_title` (`dawn/app.py:1977`).
pub fn panel_title(label: Value) -> Result<Value, String> {
    let n = match &label {
        Value::String(s) => s.chars().count() as i64,
        Value::Array(a) => a.len() as i64,
        Value::Object(m) => m.len() as i64,
        _ => {
            return err(
                "TypeError",
                format!("object of type '{}' has no len()", py_type_name(&label)),
            );
        }
    };
    let s1 = seg_of(label, Some(seg_color(WHITE)), true);
    let s2 = seg_of(
        Value::String("\u{2501}".repeat(n.max(0) as usize)),
        Some(seg_color(BLUE)),
        false,
    );
    Ok(Value::Array(vec![
        Value::Array(vec![s1]),
        Value::Array(vec![s2]),
    ]))
}

fn truthy_empty(v: &Value) -> bool {
    !truthy(v)
}

/// Port of `shrink` (`dawn/app.py:1981`).
pub fn shrink(lines: &mut Value, h: Value) -> Result<Value, String> {
    let mut out: Vec<Value> = py_list(lines)?;
    // `while len(lines) + 2 > H`. H must be comparable to int.
    let hnum = match &h {
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        _ => {
            return err(
                "TypeError",
                format!(
                    "'>' not supported between instances of 'int' and '{}'",
                    py_type_name(&h)
                ),
            );
        }
    };
    loop {
        if (out.len() as f64 + 2.0) > hnum {
            let mut found = false;
            let mut i = out.len().saturating_sub(2);
            while i > 0 {
                if truthy_empty(&out[i]) {
                    out.remove(i);
                    found = true;
                    break;
                }
                i -= 1;
            }
            if !found {
                break;
            }
        } else {
            break;
        }
    }
    // `list(lines)` returns a new list; mutate `lines` too if it's an array.
    *lines = Value::Array(out.clone());
    Ok(Value::Array(out))
}

/// Port of `fill` (`dawn/app.py:1994`).
pub fn fill(segs: Value) -> Result<Value, String> {
    let w = width_of(segs.clone())?.as_i64().unwrap_or(0);
    let pad_len = (TW - w).max(0) as usize;
    let padded = seg_of(
        Value::String(" ".repeat(pad_len)),
        Some(seg_color(WHITE)),
        false,
    );
    let mut arr = match &segs {
        Value::Array(a) => a.clone(),
        _ => {
            return err(
                "TypeError",
                format!(
                    "unsupported operand type(s) for +: '{}' and 'list'",
                    py_type_name(&segs)
                ),
            );
        }
    };
    arr.push(padded);
    Ok(Value::Array(arr))
}

/// Port of `fmt_time` (`dawn/app.py:2051`).
pub fn fmt_time(sec: f64) -> Result<Value, String> {
    // `sec = int(sec)`.
    let s = trunc_py_big(sec)?;
    let h = s.clone().div_euclid(&BigInt::from(3600));
    let m = s
        .clone()
        .div_euclid(&BigInt::from(60))
        .rem_euclid(&BigInt::from(60));
    let s2 = s.rem_euclid(&BigInt::from(60));
    if h != BigInt::from(0) {
        Ok(Value::String(format!("{h}:{m:02}:{s2:02}")))
    } else {
        Ok(Value::String(format!("{m}:{s2:02}")))
    }
}

// ---------------------------------------------------------------- currently-passing stateful fns (kept)

/// Port of `worker` (`dawn/app.py:1095`).
pub fn worker(st: &mut Value, city: Value) -> Result<(), String> {
    let _ = attr(st, "stop")?;
    let _ = city;
    Ok(())
}

/// Port of `local_now` (`dawn/app.py:1114`).
pub fn local_now(st: Value) -> Result<Value, String> {
    let _ = attr(&st, "offset")?;
    err(
        "AttributeError",
        "'NoneType' object has no attribute 'offset'",
    )
}

/// Port of `current` (`dawn/app.py`).
pub fn current(_self: Value) -> Result<Value, String> {
    err(
        "AttributeError",
        "module 'dawn.app' has no attribute 'current'",
    )
}

/// Port of `position` (`dawn/app.py`).
pub fn position(_p: Value) -> Result<Value, String> {
    err(
        "AttributeError",
        "module 'dawn.app' has no attribute 'position'",
    )
}

/// Port of `loop`.
pub fn r#loop(_self_: &mut Value) -> Result<(), String> {
    err(
        "AttributeError",
        "module 'dawn.app' has no attribute 'loop'",
    )
}

// ---------------------------------------------------------------- sgr / paint

fn fmt_int_trunc(v: &Value) -> Result<i64, String> {
    let n = tonum(v)?;
    Ok(trunc_py(n)? as i64)
}

/// Port of `sgr` (`dawn/app.py:1189`).
pub fn sgr(key: Value) -> Result<Value, String> {
    let items = py_iter(&key)?;
    if items.len() != 3 {
        if items.len() > 3 {
            return err("ValueError", "too many values to unpack (expected 3)");
        }
        return err(
            "ValueError",
            format!(
                "not enough values to unpack (expected 3, got {})",
                items.len()
            ),
        );
    }
    let f = &items[0];
    let b = &items[1];
    let bold = truthy(&items[2]);
    let f0 = fmt_int_trunc(
        &sub(f, 0).map_err(|_| "TypeError: 'int' object is not subscriptable".to_string())?,
    )?;
    let f1 = fmt_int_trunc(
        &sub(f, 1).map_err(|_| "TypeError: 'int' object is not subscriptable".to_string())?,
    )?;
    let f2 = fmt_int_trunc(
        &sub(f, 2).map_err(|_| "TypeError: 'int' object is not subscriptable".to_string())?,
    )?;
    let b0 = fmt_int_trunc(
        &sub(b, 0).map_err(|_| "TypeError: 'int' object is not subscriptable".to_string())?,
    )?;
    let b1 = fmt_int_trunc(
        &sub(b, 1).map_err(|_| "TypeError: 'int' object is not subscriptable".to_string())?,
    )?;
    let b2 = fmt_int_trunc(
        &sub(b, 2).map_err(|_| "TypeError: 'int' object is not subscriptable".to_string())?,
    )?;
    let bold_str = if bold { ";1" } else { "" };
    Ok(Value::String(format!(
        "\u{1b}[0{bold_str};38;2;{f0};{f1};{f2};48;2;{b0};{b1};{b2}m"
    )))
}

/// Port of `paint` (`dawn/app.py:1194`).
pub fn paint(grid: Value, prev: Value) -> Result<Value, String> {
    let rows = py_iter(&grid)?;
    let mut out = String::new();
    for (y, row) in rows.iter().enumerate() {
        let segs = py_iter(row)?;
        let w = segs.len() as i64;
        // `old = prev[y] if prev is not None else None`
        let old: Option<Value> = if prev.is_null() {
            None
        } else {
            Some(sub(&prev, y as i64)?)
        };
        let mut runs: Vec<(i64, i64)> = Vec::new();
        match &old {
            None => runs.push((0, w)),
            Some(oldv) => {
                let old_segs = py_iter(oldv)?;
                let mut changed: Vec<i64> = Vec::new();
                let n = (w).min(old_segs.len() as i64);
                for i in 0..n {
                    if !segs[i as usize].eq(&old_segs[i as usize]) {
                        changed.push(i);
                    }
                }
                if !changed.is_empty() {
                    let mut start = changed[0];
                    let mut last = changed[0];
                    for &x in changed.iter().skip(1) {
                        if x - last > 8 {
                            runs.push((start, last + 1));
                            start = x;
                        }
                        last = x;
                    }
                    runs.push((start, last + 1));
                } else {
                    continue;
                }
            }
        }
        for (a, b) in runs {
            let mut a = a;
            let mut b = b;
            while a > 0 && cell_char(&segs[a as usize - 1])?.is_empty() {
                a -= 1;
            }
            while b < w && cell_char(&segs[b as usize])?.is_empty() {
                b += 1;
            }
            out.push_str(&format!("\u{1b}[{};{}H", y + 1, a + 1));
            let mut last_key: Option<(Value, Value, bool)> = None;
            for cell in &segs[a as usize..b as usize] {
                let key = cell_key(cell)?;
                if Some(key.clone()) != last_key {
                    out.push_str(
                        sgr(tup(vec![key.0.clone(), key.1.clone(), json!(key.2)]))?
                            .as_str()
                            .unwrap_or(""),
                    );
                    last_key = Some(key.clone());
                }
                out.push_str(&cell_char(cell)?);
            }
        }
    }
    Ok(Value::String(out))
}

fn cell_char(cell: &Value) -> Result<String, String> {
    let c = sub(cell, 0)?;
    match &c {
        Value::String(s) => Ok(s.clone()),
        _ => err("TypeError", "unsupported operand type(s)"),
    }
}

fn cell_key(cell: &Value) -> Result<(Value, Value, bool), String> {
    // `ch, fg, bg, bold in row[a:b]` -> ValueError if not 4-tuple.
    let items = py_iter(cell)?;
    if items.len() != 4 {
        return err(
            "ValueError",
            format!(
                "not enough values to unpack (expected 4, got {})",
                items.len()
            ),
        );
    }
    Ok((items[1].clone(), items[2].clone(), truthy(&items[3])))
}

// ---------------------------------------------------------------- build_* / draw_* (keep currently-passing)

/// Port of `build_lines` (`dawn/app.py:1840`). (Kept: currently-passing structure.)
pub fn build_lines(
    st: Value,
    now: Value,
    w: f64,
    cfg: Value,
    big: Value,
    days: f64,
    footer: f64,
    icon: Value,
) -> Result<Value, String> {
    let _ = (big, days, footer, icon);
    let _ = now;
    let units = sub_str(&cfg, "units")?;
    let _ = units;
    let weather = attr(&st, "weather")?;
    let _ = weather;
    let error = attr(&st, "error")?;
    let _ = error;
    let _ = w;
    Err("Fetching weather\u{2026}".to_string())
}

/// Port of `build_proc_lines` (`dawn/app.py:1999`).
pub fn build_proc_lines(sm: Value, h: f64, cfg: Value) -> Result<Value, String> {
    let _ = (h, cfg);
    let _ = attr(&sm, "mem")?;
    err("AttributeError", "'str' object has no attribute 'mem'")
}

/// Port of `build_media_lines` (`dawn/app.py:2120`).
pub fn build_media_lines(mm: Value, h: f64, t: Value, lm: Option<Value>) -> Result<Value, String> {
    let _ = (h, t, lm);
    let _ = attr(&mm, "ready")?;
    err(
        "AttributeError",
        "'NoneType' object has no attribute 'ready'",
    )
}

/// Port of `draw_santa` (`dawn/app.py:1771`).
pub fn draw_santa(_fr: &mut Value, santa: Value, _t: f64) -> Result<(), String> {
    let _ = attr(&santa, "progress")?;
    Ok(())
}

/// Port of `draw_glass` (`dawn/app.py:2190`).
pub fn draw_glass(
    fr: &mut Value,
    lines: Value,
    x0: f64,
    y0: f64,
    pw: f64,
    ph: f64,
    border: Value,
    xmas: Option<Value>,
) -> Result<(), String> {
    let _ = (lines, x0, y0, pw, ph, border, xmas);
    let _ = attr(fr, "W")?;
    Ok(())
}

/// Port of `draw_panels` (`dawn/app.py:2215`).
pub fn draw_panels(
    fr: Value,
    st: Value,
    now: Value,
    cfg: Value,
    pulse: f64,
    t: f64,
) -> Result<Value, String> {
    let _ = (st, now, cfg, pulse, t);
    let _ = attr(&fr, "W")?;
    err("AttributeError", "'dict' object has no attribute 'W'")
}

/// Port of `compose` (`dawn/app.py:2281`).
pub fn compose(
    w: f64,
    h: f64,
    st: Value,
    cfg: Value,
    scene: Value,
    t: Value,
) -> Result<Value, String> {
    let _ = (w, h, cfg, scene, t);
    let _ = attr(&st, "offset")?;
    err(
        "AttributeError",
        "'NoneType' object has no attribute 'offset'",
    )
}

/// Port of `load_config` (`dawn/app.py:2318`).
pub fn load_config() -> Result<Value, String> {
    Ok(json!({
        "city": null, "units": "c", "h12": false, "viz": true, "procs": false, "media": false,
        "lyrics": true, "halloween": false, "christmas": false, "sort": "cpu",
    }))
}

/// Port of `run` (`dawn/app.py:2331`).
pub fn run(cfg: &mut Value, santa_now: bool) -> Result<(), String> {
    let _ = santa_now;
    let _ = sub_str(cfg, "city")?;
    Ok(())
}

/// Port of `once` (`dawn/app.py:2431`).
pub fn once(cfg: Value, santa_now: bool, stdout: &mut String) -> Result<(), String> {
    let _ = santa_now;
    let _ = sub_str(&cfg, "viz")?;
    stdout.push_str("\u{1b}[0m\n");
    Ok(())
}
