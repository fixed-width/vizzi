//! Operation tokens and the source fragment for a C# file's top-level statements.

use super::{is_conditional_branch, is_top_level_statement};
use crate::{
    calls::{csharp_operator, record},
    model::{Analysis, Fact},
    syntax::{Checkpoints, ScopeFacts},
};
use std::ops::Range;
use tree_sitter::Node;

pub(super) fn finish(
    root: Node<'_>,
    text: &str,
    owners: &ScopeFacts,
    analysis: &mut Analysis,
    cancelled: &dyn Fn() -> bool,
) -> bool {
    let mut checks = Checkpoints::new(cancelled);
    let mut cursor = root.walk();
    let mut statements = Vec::new();
    let mut body = None::<Range<usize>>;
    let Some(calls) = &mut analysis.calls else {
        return !cancelled();
    };
    'traversal: loop {
        if checks.poll() {
            return false;
        }
        let node = cursor.node();
        if !node.has_error() {
            if is_top_level_statement(node) {
                let mut group = node;
                while let Some(parent) = group
                    .parent()
                    .filter(|&parent| is_conditional_branch(parent))
                {
                    if checks.poll() {
                        return false;
                    }
                    group = parent;
                }
                let group_span = group.byte_range();
                let extent = body.get_or_insert_with(|| group_span.clone());
                extent.end = extent.end.max(group_span.end);
                statements.push(node.byte_range());
            }
            if let Some(token) = operation(node, text) {
                let span = token.byte_range();
                if let Some(spelling) = text.get(span.clone()) {
                    record(
                        node,
                        span.clone(),
                        Some((spelling.into(), span)),
                        text,
                        owners,
                        false,
                        calls,
                    );
                }
            }
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if checks.poll() {
                return false;
            }
            if !cursor.goto_parent() {
                break 'traversal;
            }
        }
    }
    if let Some(span) = body {
        let owner = analysis.facts.len();
        for site in &mut calls.sites {
            if site.owner.is_none()
                && let Some(statement) = statements
                    .get(statements.partition_point(|statement| statement.end <= site.span.start))
                && statement.start <= site.span.start
                && site.span.end <= statement.end
            {
                site.owner = Some(owner);
            }
        }
        analysis.facts.push(Fact {
            declaration_span: Some(span.clone()),
            name_span: None,
            definition_anchor: None,
            parent: None,
            key: "csharp:top-level-statements".into(),
            kind: "function".into(),
            name: super::TOP_LEVEL_STATEMENTS.into(),
            unqualified_name_start: None,
            span,
            unique: true,
        });
    }
    calls
        .sites
        .sort_by_key(|site| (site.span.start, site.span.end));
    !cancelled()
}

fn operation<'a>(node: Node<'a>, text: &str) -> Option<Node<'a>> {
    let token = match node.kind() {
        "implicit_object_creation_expression" => {
            return node
                .children(&mut node.walk())
                .find(|token| token.kind() == "new");
        }
        "binary_expression" | "assignment_expression" => node.child_by_field_name("operator")?,
        "prefix_unary_expression" | "postfix_unary_expression" => {
            node.children(&mut node.walk())
                .find(|node| !node.is_named() && !node.is_extra())?
        }
        _ => return None,
    };
    let spelling = text.get(token.byte_range())?;
    let overloadable = match node.kind() {
        "prefix_unary_expression" => matches!(spelling, "+" | "-" | "!" | "~" | "++" | "--"),
        "postfix_unary_expression" => matches!(spelling, "++" | "--"),
        _ => csharp_operator(spelling),
    };
    overloadable.then_some(token)
}
