//! Raw C# declarations and written calls from captured source.

use crate::{
    analysis::{Analyzer, LanguageAdapter},
    calls::CallExpression,
    model::{Analysis, Context, ContextId, ModelError},
    syntax::{CallRules, Declaration, SyntaxAnalyzer, unparenthesized},
};
use tree_sitter::Node;

mod call_sites;
mod signatures;

pub(crate) const TOP_LEVEL_STATEMENTS: &str = "Top-level statements";
const FILE_NAMESPACE: &str = "file_scoped_namespace_declaration";
const CALLS: CallRules = CallRules {
    expressions: &[
        CallExpression {
            kind: "invocation_expression",
            callee_field: "function",
            callee_suffix: None,
            receiver_field: None,
            unwrap_callee: Some(callee_name),
            name_kinds: &["identifier"],
            name_fields: &[],
        },
        CallExpression {
            kind: "object_creation_expression",
            callee_field: "type",
            callee_suffix: None,
            receiver_field: None,
            unwrap_callee: Some(callee_name),
            name_kinds: &["identifier", "predefined_type"],
            name_fields: &[],
        },
    ],
    finish: None,
};

pub(crate) struct CSharpAdapter;

impl LanguageAdapter for CSharpAdapter {
    fn context(&self) -> Context {
        Context {
            language: "csharp".into(),
            description: "Tree-sitter C#, raw syntax with written-call candidates".into(),
            id: ContextId::derive(&[
                b"raw-csharp-syntax-v1",
                include_bytes!("csharp.rs"),
                include_bytes!("csharp/call_sites.rs"),
                include_bytes!("csharp/signatures.rs"),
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
                tree_sitter_c_sharp::LANGUAGE.into(),
                tree_sitter_c_sharp::HIGHLIGHTS_QUERY,
                self.context(),
                collect,
                scope,
                CALLS,
            )?
            .with_following_scope(file_namespace_scope)
            .with_entry_point(entry_point)
            .with_finish_analysis(call_sites::finish),
        ))
    }

    fn supports_written_calls(&self) -> bool {
        CALLS.supported()
    }
}

fn child<'tree>(node: Node<'tree>, kind: &str) -> Option<Node<'tree>> {
    node.named_children(&mut node.walk())
        .find(|child| child.kind() == kind)
}

fn scope(node: Node<'_>, text: &str) -> Option<(&'static str, String)> {
    let kind = match node.kind() {
        "namespace_declaration" | FILE_NAMESPACE => "namespace",
        "class_declaration" => "class",
        "struct_declaration" => "struct",
        "record_declaration" => "record",
        "interface_declaration" => "interface",
        "enum_declaration" => "enum",
        "enum_member_declaration" => "enum_member",
        "delegate_declaration" => "delegate",
        "extension_declaration" => {
            return Some(("extension", signatures::receiver_identity(node, text)?));
        }
        "property_declaration" => "property",
        "event_declaration" => "event",
        "variable_declarator" => {
            let parent = node.parent()?.parent()?;
            match parent.kind() {
                "field_declaration" if has_modifier(parent, text, "const") => "constant",
                "field_declaration" => "field",
                "event_field_declaration" => "event",
                _ => return None,
            }
        }
        "method_declaration"
        | "constructor_declaration"
        | "local_function_statement"
        | "operator_declaration" => {
            if has_function_body(node) {
                "function"
            } else {
                "signature"
            }
        }
        _ => return None,
    };
    let name = text.get(name_node(node)?.byte_range())?;
    (!name.is_empty()).then(|| {
        (
            kind,
            signatures::identity(node, text, kind, name).unwrap_or_else(|| name.into()),
        )
    })
}

fn name_node(node: Node<'_>) -> Option<Node<'_>> {
    let field = if node.kind() == "operator_declaration" {
        "operator"
    } else {
        "name"
    };
    node.child_by_field_name(field)
}

pub(crate) fn legacy_function_key(analysis: &Analysis, ordinal: usize) -> Option<String> {
    if analysis
        .facts
        .get(ordinal)?
        .lexical_key_components()?
        .iter()
        .any(|part| part.starts_with("extension:"))
    {
        return None;
    }
    let mut next = Some(ordinal);
    let mut scopes = Vec::new();
    for _ in 0..256 {
        let Some(index) = next else {
            scopes.reverse();
            let original = serde_json::to_string(&scopes).ok()?;
            return serde_json::to_string(&(original, 0)).ok();
        };
        let fact = analysis.facts.get(index)?;
        scopes.push(format!("{}:{}", fact.kind, fact.name));
        next = fact.parent;
    }
    None
}

fn collect(node: Node<'_>, text: &str, output: &mut Vec<Declaration>) {
    if let Some(name) = name_node(node)
        && let Some((kind, identity)) = scope(node, text)
        && let Some(display) = text.get(name.byte_range())
    {
        let mut declaration = Declaration::at(node, kind, display.into());
        declaration.name_span = Some(name.byte_range());
        declaration.identity = (identity != display).then_some(identity);
        output.push(declaration);
    }
}

fn file_namespace_scope(node: Node<'_>) -> Option<(Node<'_>, usize)> {
    if node.kind() != FILE_NAMESPACE {
        return None;
    }
    let parent = node.parent()?;
    let end = match parent.kind() {
        "compilation_unit" | "preproc_else" => parent.end_byte(),
        "preproc_if" | "preproc_elif" => parent
            .child_by_field_name("alternative")
            .map_or(parent.end_byte(), |alternative| alternative.start_byte()),
        _ => return None,
    };
    Some((parent, end))
}

fn callee_name(node: Node<'_>) -> Option<Node<'_>> {
    let mut node = unparenthesized(node);
    while node.kind() == "postfix_unary_expression"
        && node
            .children(&mut node.walk())
            .any(|child| child.kind() == "!")
    {
        let operand = node
            .named_children(&mut node.walk())
            .find(|child| !child.is_extra())?;
        node = unparenthesized(operand);
    }
    if node.kind() == "conditional_access_expression" {
        node = child(node, "member_binding_expression")?;
    }
    if matches!(
        node.kind(),
        "member_access_expression"
            | "member_binding_expression"
            | "qualified_name"
            | "alias_qualified_name"
    ) {
        node = node.child_by_field_name("name")?;
    }
    if node.kind() == "generic_name" {
        node = child(node, "identifier")?;
    }
    Some(node)
}

fn has_modifier(node: Node<'_>, text: &str, modifier: &str) -> bool {
    node.named_children(&mut node.walk())
        .any(|child| child.kind() == "modifier" && text.get(child.byte_range()) == Some(modifier))
}

fn has_function_body(node: Node<'_>) -> bool {
    node.child_by_field_name("body").is_some()
        || std::iter::successors(child(node, "preproc_if"), |branch| {
            branch.child_by_field_name("alternative")
        })
        .any(|branch| branch.child_by_field_name("body").is_some())
}

fn is_conditional_branch(node: Node<'_>) -> bool {
    matches!(node.kind(), "preproc_if" | "preproc_elif" | "preproc_else")
}

pub(crate) fn is_top_level_statement(node: Node<'_>) -> bool {
    let Some(mut parent) = node.parent() else {
        return false;
    };
    if node.kind() == "global_statement" {
        return parent.kind() == "compilation_unit";
    }
    if !is_conditional_branch(parent) || is_conditional_branch(node) {
        return false;
    }
    let language = node.language();
    let statement = language.id_for_node_kind("statement", true);
    if !language
        .subtypes_for_supertype(statement)
        .contains(&node.kind_id())
    {
        return false;
    }
    while is_conditional_branch(parent) {
        let Some(container) = parent.parent() else {
            return false;
        };
        parent = container;
    }
    parent.kind() == "compilation_unit"
}

pub(crate) fn entry_point(node: Node<'_>, text: &str) -> bool {
    if is_top_level_statement(node) {
        return true;
    }
    if node.kind() != "method_declaration"
        || !matches!(
            node.child_by_field_name("name")
                .and_then(|name| text.get(name.byte_range())),
            Some("Main" | "@Main")
        )
        || !has_function_body(node)
        || node.child_by_field_name("type_parameters").is_some()
        || child(node, "explicit_interface_specifier").is_some()
        || !has_modifier(node, text, "static")
    {
        return false;
    }
    let mut ancestor = node.parent();
    while let Some(owner) = ancestor {
        if child(owner, "type_parameter_list").is_some() {
            return false;
        }
        ancestor = owner.parent();
    }
    let Some(returns) = node.child_by_field_name("returns") else {
        return false;
    };
    if !main_return_type(
        &text[returns.byte_range()],
        has_modifier(node, text, "async"),
    ) {
        return false;
    }
    node.child_by_field_name("parameters")
        .is_some_and(|parameters| main_parameters(parameters, text))
}

fn main_return_type(returns: &str, is_async: bool) -> bool {
    let returns: String = returns.split_whitespace().collect();
    let returns = returns.strip_prefix("global::").unwrap_or(&returns);
    let is_int = |ty: &str| {
        matches!(
            ty.strip_prefix("global::").unwrap_or(ty),
            "int" | "Int32" | "System.Int32"
        )
    };
    let is_task = |ty: &str| matches!(ty, "Task" | "System.Threading.Tasks.Task");
    if returns == "void" || is_int(returns) {
        return !is_async;
    }
    is_task(returns)
        || returns
            .strip_suffix('>')
            .and_then(|generic| generic.split_once('<'))
            .is_some_and(|(task, result)| is_task(task) && is_int(result))
}

fn without_nullable(node: Node<'_>) -> Option<Node<'_>> {
    if node.kind() == "nullable_type" {
        node.child_by_field_name("type")
    } else {
        Some(node)
    }
}

fn main_parameters(parameters: Node<'_>, text: &str) -> bool {
    let mut cursor = parameters.walk();
    let mut ordinary = parameters
        .named_children(&mut cursor)
        .filter(|node| node.kind() == "parameter");
    let mut params_arrays = parameters.walk();
    let mut arrays = parameters.children_by_field_name("type", &mut params_arrays);
    let ty = match (
        ordinary.next(),
        ordinary.next(),
        arrays.next(),
        arrays.next(),
    ) {
        (None, None, None, None) => return true,
        (Some(parameter), None, None, None) if child(parameter, "modifier").is_none() => {
            parameter.child_by_field_name("type")
        }
        (None, None, Some(ty), None) => Some(ty),
        _ => return false,
    };
    let Some(ty) = ty
        .and_then(without_nullable)
        .filter(|ty| ty.kind() == "array_type")
    else {
        return false;
    };
    let Some(rank) = ty.child_by_field_name("rank") else {
        return false;
    };
    if rank
        .children(&mut rank.walk())
        .any(|token| !token.is_extra() && !matches!(token.kind(), "[" | "]"))
    {
        return false;
    }
    ty.child_by_field_name("type")
        .and_then(without_nullable)
        .is_some_and(|element| {
            let element: String = text[element.byte_range()].split_whitespace().collect();
            matches!(
                element.strip_prefix("global::").unwrap_or(&element),
                "string" | "String" | "System.String"
            )
        })
}
