//! Minimal pure-Rust JSON value representation and deterministic formatter.

use std::fmt::Write as _;

/// Dynamic JSON value node.
#[derive(Clone, Debug, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    Str(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    pub fn object() -> Self {
        Self::Object(Vec::new())
    }

    pub fn push_field(&mut self, key: impl Into<String>, value: JsonValue) {
        if let Self::Object(entries) = self {
            entries.push((key.into(), value));
        }
    }

    /// Formats as indented deterministic JSON with trailing newline.
    pub fn to_pretty_string(&self) -> String {
        let mut out = String::with_capacity(2048);
        write_json(&mut out, self, 0);
        out.push('\n');
        out
    }
}

impl From<bool> for JsonValue {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}

impl From<i64> for JsonValue {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}

impl From<u64> for JsonValue {
    fn from(v: u64) -> Self {
        Self::UInt(v)
    }
}

impl From<u32> for JsonValue {
    fn from(v: u32) -> Self {
        Self::UInt(v as u64)
    }
}

impl From<usize> for JsonValue {
    fn from(v: usize) -> Self {
        Self::UInt(v as u64)
    }
}

impl From<f64> for JsonValue {
    fn from(v: f64) -> Self {
        Self::Float(v)
    }
}

impl From<&str> for JsonValue {
    fn from(v: &str) -> Self {
        Self::Str(v.to_string())
    }
}

impl From<String> for JsonValue {
    fn from(v: String) -> Self {
        Self::Str(v)
    }
}

fn write_indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_escaped_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_json(out: &mut String, val: &JsonValue, depth: usize) {
    match val {
        JsonValue::Null => out.push_str("null"),
        JsonValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        JsonValue::Int(i) => {
            let _ = write!(out, "{i}");
        }
        JsonValue::UInt(u) => {
            let _ = write!(out, "{u}");
        }
        JsonValue::Float(f) => {
            if f.is_finite() {
                let _ = write!(out, "{f:.4}");
            } else {
                out.push_str("null");
            }
        }
        JsonValue::Str(s) => write_escaped_str(out, s),
        JsonValue::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (idx, item) in items.iter().enumerate() {
                write_indent(out, depth + 1);
                write_json(out, item, depth + 1);
                if idx + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            write_indent(out, depth);
            out.push(']');
        }
        JsonValue::Object(fields) => {
            if fields.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (idx, (key, value)) in fields.iter().enumerate() {
                write_indent(out, depth + 1);
                write_escaped_str(out, key);
                out.push_str(": ");
                write_json(out, value, depth + 1);
                if idx + 1 < fields.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            write_indent(out, depth);
            out.push('}');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_strings_and_formats_cleanly() {
        let mut root = JsonValue::object();
        root.push_field("name", JsonValue::from("Layer\"Bench\\v1\n"));
        root.push_field("ok", JsonValue::from(true));
        root.push_field("score", JsonValue::from(0.995));
        let rendered = root.to_pretty_string();
        assert!(rendered.contains("\"Layer\\\"Bench\\\\v1\\n\""));
        assert!(rendered.contains("\"score\": 0.9950"));
    }
}
