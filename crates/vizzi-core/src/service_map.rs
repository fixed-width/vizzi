//! Direct deployment declarations in a single captured Compose file.
//! No interpolation, expansion of aliases or lookup outside this input.

use regex::Regex;
use serde::Serialize;
use std::{collections::BTreeMap, sync::LazyLock};
use tree_sitter::{Node, Parser};

/// Admission limit before loading a whole file or allocating a syntax tree.
pub const MAX_BYTES: usize = 1024 * 1024;
const MAX_LINKS: usize = 4096;

/// A location in this manifest, with one-based line numbers.
#[derive(Debug, Serialize)]
pub struct Link {
    /// Service containing the declaration.
    pub from: String,
    /// Exact service key in the same mapping.
    pub to: String,
    /// Line of the dependency or environment entry.
    pub line: usize,
    /// Environment variable for a literal address, absent for `depends_on`.
    pub setting: Option<String>,
}

/// Facts for one file. The caller owns its capture and version identities.
#[derive(Debug, Default, Serialize)]
pub struct ServiceMap {
    /// Service names and their one-based declaration lines, including isolated roles.
    pub services: BTreeMap<String, usize>,
    /// Written occurrences in source order.
    pub links: Vec<Link>,
    /// Skipped constructs and entries without a local match.
    pub omissions: usize,
}

fn items(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk())
        .filter(|n| !n.is_extra() && n.kind() != "anchor")
        .collect()
}

fn contents(mut node: Node<'_>) -> Option<Node<'_>> {
    while matches!(
        node.kind(),
        "stream" | "document" | "block_node" | "flow_node" | "block_sequence_item"
    ) {
        let [child] = items(node)[..] else {
            return None;
        };
        node = child;
    }
    Some(node)
}

fn mapping(node: Node<'_>) -> Option<Vec<Node<'_>>> {
    let value = contents(node)?;
    matches!(value.kind(), "block_mapping" | "flow_mapping").then(|| items(value))
}

fn scalar<'a>(text: &'a str, node: Node<'_>) -> Option<&'a str> {
    let value = contents(node)?;
    let raw = text.get(value.byte_range())?;
    match value.kind() {
        "plain_scalar" => Some(raw),
        "double_quote_scalar" | "single_quote_scalar" if value.named_child_count() == 0 => {
            raw.get(1..raw.len() - 1)
        }
        _ => None,
    }
}

fn key<'a>(text: &'a str, pair: Node<'_>) -> Option<&'a str> {
    scalar(text, pair.child_by_field_name("key")?)
}

fn identifier(name: &str) -> bool {
    name.len() <= 256
        && name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn address(value: &str) -> Option<&str> {
    static ENDPOINT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A(?:[a-zA-Z][a-zA-Z0-9+.-]*://([a-zA-Z0-9_.-]+)(?::[0-9]+)?(?:[/?#][^\s]*)?|([a-zA-Z0-9_.-]+):[0-9]+)\z").unwrap()
    });
    let parts = ENDPOINT.captures(value)?;
    Some(parts.get(1).or_else(|| parts.get(2))?.as_str())
}

fn entry<'a>(
    text: &'a str,
    node: Node<'_>,
    environment: bool,
    sequence: bool,
) -> Option<(&'a str, Option<&'a str>)> {
    if !environment {
        let target = if sequence {
            scalar(text, node)?
        } else {
            key(text, node)?
        };
        return Some((target, None));
    }
    let (name, value) = if sequence {
        scalar(text, node)?.split_once('=')?
    } else {
        (
            key(text, node)?,
            scalar(text, node.child_by_field_name("value")?)?,
        )
    };
    if !identifier(name) {
        return None;
    }
    Some((address(value)?, Some(name)))
}

impl ServiceMap {
    fn inspect(&mut self, text: &str, from: &str, field: Node<'_>) {
        let environment = match key(text, field) {
            Some("environment") => true,
            Some("depends_on") => false,
            Some("extends" | "<<") | None => {
                self.omissions += 1;
                return;
            }
            _ => return,
        };
        let Some(value) = field.child_by_field_name("value").and_then(contents) else {
            self.omissions += 1;
            return;
        };
        let sequence = match value.kind() {
            "block_sequence" | "flow_sequence" => true,
            "block_mapping" | "flow_mapping" => false,
            _ => {
                self.omissions += 1;
                return;
            }
        };
        for node in items(value) {
            if let Some((to, setting)) = entry(text, node, environment, sequence)
                && self.services.contains_key(to)
            {
                self.links.push(Link {
                    from: from.into(),
                    to: to.into(),
                    setting: setting.map(str::to_owned),
                    line: node.start_position().row + 1,
                });
                if self.links.len() > MAX_LINKS {
                    return;
                }
            } else {
                self.omissions += 1;
            }
        }
    }
}

/// Reads a single YAML document. Only unambiguous, directly written keys participate.
/// Mapping keys are collected first so forward and backward references agree.
pub fn compose(text: &str) -> Result<ServiceMap, &'static str> {
    if text.len() > MAX_BYTES {
        return Err("Compose file exceeds 1 MiB");
    }
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_yaml::LANGUAGE.into())
        .map_err(|_| "YAML parser unavailable")?;
    let tree = parser.parse(text, None).ok_or("YAML parsing failed")?;
    let root = tree.root_node();
    if root.has_error() {
        return Err("Invalid YAML syntax");
    }
    let mut map = ServiceMap::default();
    let mut services = None;
    for pair in mapping(root).ok_or("Expected a single YAML mapping")? {
        match key(text, pair) {
            Some("services") => {
                if services.is_some() {
                    return Err("Duplicate services mapping");
                }
                services = Some(
                    pair.child_by_field_name("value")
                        .and_then(mapping)
                        .ok_or("Expected a services mapping")?,
                );
            }
            Some("include" | "<<") => map.omissions += 1,
            _ => {}
        }
    }
    let services = services.ok_or("No services mapping in this file")?;
    if services.len() > 512 {
        return Err("Compose file exceeds 512 service entries");
    }
    let mut roles = vec![];
    for pair in services {
        let Some(name) = key(text, pair).filter(|name| identifier(name)) else {
            map.omissions += 1;
            continue;
        };
        if map
            .services
            .insert(name.to_owned(), pair.start_position().row + 1)
            .is_some()
        {
            return Err("Duplicate service name");
        }
        roles.push((name, pair));
    }
    for (name, pair) in roles {
        let Some(fields) = pair.child_by_field_name("value").and_then(mapping) else {
            map.omissions += 1;
            continue;
        };
        for field in fields {
            map.inspect(text, name, field);
            if map.links.len() > MAX_LINKS {
                return Err("Compose file exceeds 4096 matched references");
            }
        }
    }
    Ok(map)
}
