//! Go declarations and written calls from captured source.
use crate::{
    analysis::{Analyzer, LanguageAdapter},
    calls::CallExpression,
    model::{Analysis, Context, ContextId, Fact, ModelError},
    syntax::{CallRules, Declaration, SyntaxAnalyzer, unparenthesized},
};
use tree_sitter::Node;

const CALL: CallExpression = CallExpression {
    kind: "call_expression",
    callee_field: "function",
    callee_suffix: None,
    receiver_field: None,
    unwrap_callee: Some(callee),
    name_kinds: &["identifier", "field_identifier", "type_identifier"],
    name_fields: &[("selector_expression", "field"), ("qualified_type", "name")],
};

const CALLS: CallRules = CallRules {
    // Tree-sitter also parses some one-argument generic invocations as conversions.
    expressions: &[
        CALL,
        CallExpression {
            kind: "type_conversion_expression",
            callee_field: "type",
            ..CALL
        },
    ],
    finish: None,
};

pub(crate) struct GoAdapter;

impl LanguageAdapter for GoAdapter {
    fn context(&self) -> Context {
        Context {
            language: "go".into(),
            description: "Tree-sitter Go, raw syntax with written-call candidates".into(),
            id: ContextId::derive(&[
                b"raw-go-syntax-v1",
                include_bytes!("go.rs"),
                include_bytes!("syntax.rs"),
                include_bytes!("calls.rs"),
                include_bytes!("coloring.rs"),
                include_bytes!("syntax_state.rs"),
                include_bytes!("analysis.rs"),
                include_bytes!("model.rs"),
                include_bytes!("captured_source.rs"),
                include_bytes!("../../../Cargo.lock"),
            ]),
        }
    }

    fn create(&self) -> Result<Box<dyn Analyzer>, ModelError> {
        Ok(Box::new(
            SyntaxAnalyzer::new(
                tree_sitter_go::LANGUAGE.into(),
                tree_sitter_go::HIGHLIGHTS_QUERY,
                self.context(),
                collect,
                scope,
                CALLS,
            )?
            .with_entry_point(entry_point),
        ))
    }

    fn supports_written_calls(&self) -> bool {
        CALLS.supported()
    }
}

fn package_name(node: Node<'_>) -> Option<Node<'_>> {
    node.named_children(&mut node.walk())
        .find(|child| child.kind() == "package_identifier" && !child.is_missing())
}

pub(crate) fn entry_point(node: Node<'_>, text: &str) -> bool {
    node.kind() == "function_declaration"
        && node
            .child_by_field_name("name")
            .and_then(|n| text.get(n.byte_range()))
            == Some("main")
        && node.child_by_field_name("body").is_some()
        && node.child_by_field_name("result").is_none()
        && node.child_by_field_name("type_parameters").is_none()
        && node
            .child_by_field_name("parameters")
            .is_some_and(|parameters| {
                parameters
                    .named_children(&mut parameters.walk())
                    .all(|child| child.is_extra())
            })
        && node
            .parent()
            .filter(|parent| parent.kind() == "source_file")
            .is_some_and(|root| {
                root.named_children(&mut root.walk())
                    .find(|child| child.kind() == "package_clause" && !child.has_error())
                    .and_then(package_name)
                    .and_then(|n| text.get(n.byte_range()))
                    == Some("main")
            })
}

fn callee(mut node: Node<'_>) -> Option<Node<'_>> {
    for _ in 0..8 {
        node = unparenthesized(node);
        node = match node.kind() {
            "generic_type" | "type_instantiation_expression" => node.child_by_field_name("type")?,
            "parenthesized_type" => node
                .named_children(&mut node.walk())
                .find(|child| !child.is_extra())?,
            // The parser cannot distinguish f[T] from a subscript in this position.
            "index_expression" => node.child_by_field_name("operand")?,
            _ => return Some(node),
        };
    }
    None
}

fn receiver(node: Node<'_>, text: &str) -> Option<String> {
    let list = node.child_by_field_name("receiver")?;
    let parameter = list
        .named_children(&mut list.walk())
        .find(|child| child.kind() == "parameter_declaration")?;
    let mut ty = parameter.child_by_field_name("type")?;
    if ty.kind() == "pointer_type" {
        ty = ty
            .named_children(&mut ty.walk())
            .find(|child| !child.is_extra())?;
    }
    if ty.kind() == "generic_type" {
        ty = ty.child_by_field_name("type")?;
    }
    (ty.kind() == "type_identifier").then_some(text.get(ty.byte_range())?.into())
}

fn kind(node: Node<'_>) -> Option<&'static str> {
    Some(match node.kind() {
        "package_clause" => "package",
        "function_declaration" | "method_declaration"
            if node.child_by_field_name("body").is_some() =>
        {
            "function"
        }
        "function_declaration" | "method_declaration" | "method_elem" => "signature",
        "type_alias" => "type",
        "type_spec" => match node.child_by_field_name("type")?.kind() {
            "struct_type" => "struct",
            "interface_type" => "interface",
            _ => "type",
        },
        "field_declaration" => "field",
        "const_spec" => "constant",
        "var_spec" => "variable",
        _ => return None,
    })
}

fn identity(node: Node<'_>, name: &str, text: &str) -> String {
    receiver(node, text).map_or_else(|| name.into(), |ty| format!("{ty}::{name}"))
}

fn scope(node: Node<'_>, text: &str) -> Option<(&'static str, String)> {
    if let Some(name) = literal_binding(node).and_then(|name| text.get(name.byte_range())) {
        return Some(("function", name.into()));
    }
    let kind = kind(node)?;
    let name = node
        .child_by_field_name("name")
        .or_else(|| package_name(node))?;
    Some((kind, identity(node, text.get(name.byte_range())?, text)))
}

pub(crate) fn method_receiver(analysis: &Analysis, fact: &Fact) -> Option<String> {
    if analysis.context.language != "go"
        || fact.parent.is_some()
        || !matches!(fact.kind.as_str(), "function" | "signature")
    {
        return None;
    }
    let key = fact.lexical_key_components()?;
    let identity = key.last()?.split_once(':')?.1;
    let (receiver, method) = identity.split_once("::")?;
    (method == fact.name).then(|| receiver.to_owned())
}

fn literal_binding(node: Node<'_>) -> Option<Node<'_>> {
    let expression = match node.kind() {
        "var_spec" => node.child_by_field_name("value")?,
        "short_var_declaration" => node.child_by_field_name("right")?,
        _ => return None,
    };
    let mut cursor = expression.walk();
    let mut values = expression
        .named_children(&mut cursor)
        .filter(|child| !child.is_extra());
    let value = values.next()?;
    if values.next().is_some() || unparenthesized(value).kind() != "func_literal" {
        return None;
    }
    let mut cursor = node.walk();
    let name = match node.kind() {
        "var_spec" => {
            let mut names = node
                .children_by_field_name("name", &mut cursor)
                .filter(Node::is_named);
            let name = names.next()?;
            names.next().is_none().then_some(name)?
        }
        "short_var_declaration" => {
            let left = node.child_by_field_name("left")?;
            let mut cursor = left.walk();
            let mut names = left
                .named_children(&mut cursor)
                .filter(|child| !child.is_extra());
            let name = names.next()?;
            names.next().is_none().then_some(name)?
        }
        _ => return None,
    };
    (name.kind() == "identifier" && !name.is_missing()).then_some(name)
}

pub(crate) fn owns_calls(kind: &str) -> bool {
    kind == "function"
}

fn collect(node: Node<'_>, text: &str, output: &mut Vec<Declaration>) {
    if let Some(name) =
        literal_binding(node).filter(|name| text.get(name.byte_range()) != Some("_"))
    {
        let Some(spelling) = text.get(name.byte_range()) else {
            return;
        };
        let mut declaration = Declaration::at(node, "function", spelling.into());
        declaration.name_span = Some(name.byte_range());
        output.push(declaration);
        return;
    }
    if node.kind() == "func_literal"
        && node
            .parent()
            .is_some_and(|parent| parent.kind() == "argument_list")
    {
        let mut declaration = Declaration::at(node, "callback", "callback".into());
        declaration.owns_calls = owns_calls(declaration.kind);
        output.push(declaration);
        return;
    }
    let Some(kind) = kind(node) else { return };
    let mut cursor = node.walk();
    let names = node
        .children_by_field_name("name", &mut cursor)
        .filter(|child| child.is_named() && !child.is_missing())
        .chain(
            (node.kind() == "package_clause")
                .then(|| package_name(node))
                .flatten(),
        );
    for name_node in names {
        let Some(name) = text
            .get(name_node.byte_range())
            .filter(|name| !name.is_empty() && *name != "_")
        else {
            continue;
        };
        let mut declaration = Declaration::at(node, kind, name.into());
        declaration.name_span = Some(name_node.byte_range());
        if node.kind() == "method_declaration" {
            declaration.identity = Some(identity(node, name, text));
        }
        declaration.owns_calls = owns_calls(kind);
        output.push(declaration);
    }
}
