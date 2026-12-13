//! Syntax helpers for direct YAML declarations. No alias expansion.
use tree_sitter::Node;

pub(super) fn items(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk())
        .filter(|n| !n.is_extra() && n.kind() != "anchor")
        .collect()
}

pub(super) fn contents(mut node: Node<'_>) -> Option<Node<'_>> {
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

pub(super) fn mapping(node: Node<'_>) -> Option<Vec<Node<'_>>> {
    let value = contents(node)?;
    matches!(value.kind(), "block_mapping" | "flow_mapping").then(|| items(value))
}

pub(super) fn sequence_items(node: Node<'_>) -> Option<Vec<Node<'_>>> {
    let value = contents(node)?;
    matches!(value.kind(), "block_sequence" | "flow_sequence").then(|| items(value))
}

pub(super) fn scalar<'a>(text: &'a str, node: Node<'_>) -> Option<&'a str> {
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

pub(super) fn key<'a>(text: &'a str, pair: Node<'_>) -> Option<&'a str> {
    scalar(text, pair.child_by_field_name("key")?)
}

use super::{Coverage, Document, Error, Reason, coverage};
use tree_sitter::Parser;
const FILE_LIMIT: Reason = Reason::new(
    "file_limit",
    "Selection exceeds 128 files",
    "Use a smaller selection of descriptors.",
);
const BYTE_LIMIT: Reason = Reason::new(
    "byte_limit",
    "Selection exceeds 4 MiB",
    "Reduce the combined size of the selected files.",
);
pub(super) fn field<'a>(text: &str, node: Node<'a>, name: &str) -> Option<Node<'a>> {
    let pair = mapping(node)?
        .into_iter()
        .find(|&item| key(text, item) == Some(name))?;
    pair.child_by_field_name("value")
}

pub(super) fn namespace<'a>(text: &'a str, metadata: Node<'_>) -> Option<&'a str> {
    let mut merged = false;
    for pair in mapping(metadata)? {
        match key(text, pair)? {
            "namespace" => return scalar(text, pair.child_by_field_name("value")?),
            "<<" => merged = true,
            _ => {}
        }
    }
    // A merge may set the namespace, but cannot override a direct declaration.
    (!merged).then_some("default")
}

pub(super) fn visit<'a>(
    documents: &[&'a Document],
    coverage: &mut Coverage,
    mut apply: impl FnMut(&'a Document, &str, Node<'_>, &mut Coverage) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_yaml::LANGUAGE.into())
        .map_err(|_| Error::Data("YAML parser unavailable"))?;
    let mut remaining = 4 * 1024 * 1024;
    for (index, &doc) in documents.iter().enumerate() {
        let bytes = doc.captured().len();
        let skip = if index >= 128 {
            Some(FILE_LIMIT)
        } else if bytes > 1024 * 1024 {
            Some(coverage::FILE_SIZE)
        } else if bytes > remaining {
            Some(BYTE_LIMIT)
        } else {
            None
        };
        if let Some(reason) = skip {
            coverage.record(reason, doc, None);
            continue;
        }
        remaining -= bytes;
        let Some(text) = doc.captured().read_text(1024 * 1024)? else {
            coverage.record(coverage::ENCODING, doc, None);
            continue;
        };
        let tree = parser
            .parse(text.as_bytes(), None)
            .ok_or(Error::Data("YAML parsing failed"))?;
        if tree.root_node().has_error() {
            coverage.record(coverage::YAML, doc, None);
            continue;
        }
        for document in items(tree.root_node()) {
            // A trailing YAML separator can introduce an empty document.
            if items(document).is_empty() {
                continue;
            }
            apply(doc, &text, document, coverage)?;
        }
    }
    Ok(())
}
