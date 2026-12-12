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
