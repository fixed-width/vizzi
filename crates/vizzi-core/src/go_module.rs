//! Shared interpretation of captured Go module paths.

use std::borrow::Cow;

/// A bounded directory-relative search for the closest Go module.
pub fn manifests(path: &str) -> impl Iterator<Item = String> {
    enclosing_files(path, "go.mod")
}

pub(crate) fn enclosing_files<'a>(
    path: &'a str,
    name: &'static str,
) -> impl Iterator<Item = String> + 'a {
    fn parent(path: &str) -> &str {
        path.rsplit_once('/').map_or("", |(dir, _)| dir)
    }
    std::iter::successors(Some(parent(path)), |dir| {
        (!dir.is_empty()).then(|| parent(dir))
    })
    .take(64)
    .map(move |dir| {
        if dir.is_empty() {
            name.into()
        } else {
            format!("{dir}/{name}")
        }
    })
}

/// Returns a module path from a Go module directive.
pub fn module_path(text: &str) -> Option<Cow<'_, str>> {
    let mut modules = directives(text).filter(|(directive, _)| *directive == "module");
    let (_, args) = modules.next()?;
    let [name] = args.as_slice() else { return None };
    let name = unquote(name)?;
    import_path(&name)?;
    modules.next().is_none().then_some(name)
}

/// Returns a literal import path suitable for a capture-relative lookup.
pub fn import_path(value: &str) -> Option<&str> {
    (value.len() <= 512
        && value.split('/').all(|part| {
            !part.is_empty()
                && !matches!(part, "." | "..")
                && part
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~' | '+'))
        }))
    .then_some(value)
}

/// Yields the directive and its line's token slices, including rows inside blocks.
pub fn directives(text: &str) -> impl Iterator<Item = (&str, Vec<&str>)> {
    let mut block = None;
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(move |line| {
            let mut tokens = std::iter::successors(Some(line), |text| {
                let (token, rest) = take_token(text.trim_start())?;
                (!token.is_empty()).then_some(rest)
            })
            .map_while(|text| take_token(text.trim_start()).map(|(token, _)| token));
            let first = tokens.next()?;
            let args: Vec<_> = tokens.collect();
            if let Some(directive) = block {
                if first == ")" {
                    block = None;
                    return None;
                }
                let mut row = Vec::with_capacity(args.len() + 1);
                row.push(first);
                row.extend(args);
                return Some((directive, row));
            }
            // The Go module format separates a block opener from the directive.
            if args == ["("] {
                block = Some(first);
                return None;
            }
            Some((first, args))
        })
}

fn take_token(text: &str) -> Option<(&str, &str)> {
    if text.is_empty() || text.starts_with("//") {
        return None;
    }
    let end = match text.as_bytes()[0] {
        b'(' | b')' => 1,
        b'"' => {
            let mut escaped = false;
            text.as_bytes()
                .iter()
                .enumerate()
                .skip(1)
                .find_map(|(i, &byte)| {
                    let end = byte == b'"' && !escaped;
                    escaped = byte == b'\\' && !escaped;
                    end.then_some(i + 1)
                })?
        }
        b'`' => text[1..].find('`')? + 2,
        _ => text
            .char_indices()
            .find_map(|(i, ch)| {
                (ch.is_whitespace() || matches!(ch, '(' | ')') || text[i..].starts_with("//"))
                    .then_some(i)
            })
            .unwrap_or(text.len()),
    };
    Some(text.split_at(end))
}

/// Decodes a path token, with Go string escapes for quoted paths.
pub fn unquote(token: &str) -> Option<Cow<'_, str>> {
    if let Some(body) = token.strip_prefix('`') {
        let body = body.strip_suffix('`')?;
        return Some(Cow::Borrowed(body));
    }
    let Some(body) = token.strip_prefix('"') else {
        return Some(Cow::Borrowed(token));
    };
    let body = body.strip_suffix('"')?;
    if !body.contains('\\') {
        return Some(Cow::Borrowed(body));
    }
    let mut remaining = body.as_bytes();
    let mut result = Vec::with_capacity(body.len());
    while let Some((&byte, rest)) = remaining.split_first() {
        remaining = rest;
        if byte != b'\\' {
            result.push(byte);
            continue;
        }
        let (&escape, rest) = remaining.split_first()?;
        remaining = rest;
        let (digits, radix) = match escape {
            b'x' => (2, 16),
            b'u' => (4, 16),
            b'U' => (8, 16),
            b'0'..=b'7' => {
                let octal = [escape, *remaining.first()?, *remaining.get(1)?];
                result.push(u8::from_str_radix(std::str::from_utf8(&octal).ok()?, 8).ok()?);
                remaining = remaining.get(2..)?;
                continue;
            }
            b'\\' | b'"' => {
                result.push(escape);
                continue;
            }
            b'a' | b'b' | b'f' | b'n' | b'r' | b't' | b'v' => {
                result.push(match escape {
                    b'a' => 7,
                    b'b' => 8,
                    b'f' => 12,
                    b'n' => 10,
                    b'r' => 13,
                    b't' => 9,
                    _ => 11,
                });
                continue;
            }
            _ => return None,
        };
        let value =
            u32::from_str_radix(std::str::from_utf8(remaining.get(..digits)?).ok()?, radix).ok()?;
        remaining = remaining.get(digits..)?;
        if escape == b'x' {
            result.push(u8::try_from(value).ok()?);
        } else {
            result.extend_from_slice(char::from_u32(value)?.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }
    String::from_utf8(result).ok().map(Cow::Owned)
}

pub(crate) fn package_name(doc: &crate::model::Document) -> Option<&str> {
    let mut packages = doc
        .analyses()
        .iter()
        .filter(|analysis| analysis.context.language == "go")
        .flat_map(|analysis| &analysis.facts)
        .filter(|fact| fact.kind == "package" && fact.parent.is_none() && fact.unique);
    let package = packages.next()?;
    (package.name.len() <= 128 && packages.next().is_none()).then_some(&package.name)
}

pub(crate) fn nearest_manifest<'a>(
    snapshot: &'a crate::model::Snapshot,
    path: &str,
) -> Option<&'a crate::model::Document> {
    manifests(path).find_map(|path| snapshot.file_by_path(&path).map(AsRef::as_ref))
}

pub(crate) fn captured_module(doc: &crate::model::Document, limit: usize) -> Option<Cow<'_, str>> {
    let text = doc.resident_source().filter(|text| text.len() <= limit)?;
    captured_module_name(doc, text)
}

pub(crate) fn captured_module_name<'a>(
    doc: &crate::model::Document,
    text: &'a str,
) -> Option<Cow<'a, str>> {
    use crate::policy::{Classification, GO_PROJECT_METADATA, SourceOnlyReason};
    if !matches!(doc.classification(), Classification::SourceOnly {
        language: Some(language), reason: SourceOnlyReason::ProjectMetadata, ..
    } if language == GO_PROJECT_METADATA)
    {
        return None;
    }
    module_path(text)
}
