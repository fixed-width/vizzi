//! A per-request set of bindings. Only line numbers can leave this module with a match.
use std::collections::{BTreeMap, BTreeSet};

const MAX_VALUE: usize = 4096;
const MAX_LINES: usize = 64;

#[derive(Default)]
pub(super) struct Value {
    pub text: String,
    pub lines: BTreeSet<usize>,
    pub used_default: bool,
}

#[derive(Default)]
pub(super) struct Variables {
    // A declared but unresolved variable must not activate a fallback.
    entries: BTreeMap<String, Option<Value>>,
}

fn valid_name(key: &str) -> bool {
    key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn assignment(line: &str) -> Option<(&str, &str, bool)> {
    let line = line.strip_prefix("export ").unwrap_or(line);
    let (name, raw) = line.split_once('=')?;
    let name = name.trim();
    if !valid_name(name) {
        return None;
    }
    let value = raw.trim();
    if let Some(quote @ ('\'' | '"')) = value.chars().next() {
        let (body, rest) = value[1..].split_once(quote)?;
        if !rest.trim().is_empty() && !rest.trim_start().starts_with('#') {
            return None;
        }
        // Escaped quotes and multiline assignments need a full dotenv reader.
        if body.ends_with('\\') || (quote == '"' && body.contains('\\')) {
            return None;
        }
        return Some((name, body, quote == '"'));
    }
    let end = raw
        .match_indices('#')
        .find(|(i, _)| raw[..*i].ends_with(char::is_whitespace))
        .map_or(raw.len(), |(i, _)| i);
    Some((name, raw[..end].trim(), true))
}

impl Variables {
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        if text.len() > super::MAX_VARIABLE_BYTES {
            return Err("Variables file exceeds 256 KiB");
        }
        let mut vars = Self::default();
        let mut bytes = 0;
        for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (name, raw, interpolate) =
                assignment(line).ok_or("Expected one simple NAME=value assignment per line")?;
            if vars.entries.contains_key(name) {
                return Err("Duplicate variable in variables file");
            }
            let mut value = if interpolate {
                vars.expand(raw)
            } else {
                Some(Value {
                    text: raw.into(),
                    ..Value::default()
                })
            };
            if let Some(v) = &mut value {
                v.lines.insert(index + 1);
                bytes += v.text.len();
                if bytes > super::MAX_BYTES || v.text.len() > MAX_VALUE || v.lines.len() > MAX_LINES
                {
                    return Err("Variables file exceeds expansion limits");
                }
            }
            vars.entries.insert(name.to_owned(), value);
        }
        Ok(vars)
    }

    pub fn resolve(&self, name: &str, raw: Option<&str>) -> Option<Value> {
        if let Some(raw) = raw {
            return self.expand(raw);
        }
        let mut value = Value::default();
        self.append(name, &mut value)?;
        Some(value)
    }

    fn expand(&self, mut raw: &str) -> Option<Value> {
        let mut result = Value::default();
        while let Some((literal, tail)) = raw.split_once('$') {
            result.text.push_str(literal);
            if let Some(tail) = tail.strip_prefix('$') {
                result.text.push('$');
                raw = tail;
            } else if let Some(tail) = tail.strip_prefix('{') {
                let (expr, tail) = tail.split_once('}')?;
                self.append(expr, &mut result)?;
                raw = tail;
            } else {
                let end = tail
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .unwrap_or(tail.len());
                self.append(&tail[..end], &mut result)?;
                raw = &tail[end..];
            }
            if result.text.len() > MAX_VALUE || result.lines.len() > MAX_LINES {
                return None;
            }
        }
        result.text.push_str(raw);
        (result.text.len() <= MAX_VALUE).then_some(result)
    }

    fn append(&self, expression: &str, output: &mut Value) -> Option<()> {
        let (name, default, empty) = match expression.split_once('-') {
            Some((key, fallback)) if !fallback.contains(['$', '{']) => (
                key.strip_suffix(':').unwrap_or(key),
                Some(fallback),
                key.ends_with(':'),
            ),
            _ => (expression, None, false),
        };
        if !valid_name(name) {
            return None;
        }
        if let Some(entry) = self.entries.get(name) {
            let value = entry.as_ref()?;
            output.lines.extend(&value.lines);
            output.used_default |= value.used_default;
            if !empty || !value.text.is_empty() {
                output.text.push_str(&value.text);
                return Some(());
            }
        }
        output.text.push_str(default?);
        output.used_default = true;
        Some(())
    }
}
