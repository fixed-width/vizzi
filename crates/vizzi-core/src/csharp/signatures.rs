//! Lexical keys for C# overloads, independent of parameter names and body text.

use super::child;
use tree_sitter::Node;

pub(super) fn identity(node: Node<'_>, text: &str, kind: &str, name: &str) -> Option<String> {
    let own_parameters = type_parameters(node, text)?;
    if !matches!(kind, "function" | "signature") {
        return (!own_parameters.is_empty()).then(|| format!("{name}`{}", own_parameters.len()));
    }
    let arity = own_parameters.len();
    let mut generics = vec![own_parameters];
    let mut parent = node.parent();
    for _ in 0..64 {
        let Some(scope) = parent else { break };
        if matches!(
            scope.kind(),
            "class_declaration"
                | "struct_declaration"
                | "interface_declaration"
                | "record_declaration"
                | "extension_declaration"
                | "method_declaration"
                | "local_function_statement"
        ) {
            let parameters = type_parameters(scope, text)?;
            if !parameters.is_empty() {
                generics.push(parameters);
            }
        }
        parent = scope.parent();
    }
    if parent.is_some() {
        return None;
    }
    let parameters = node.child_by_field_name("parameters")?;
    if parameters.has_error() {
        return None;
    }
    let mut cursor = parameters.walk();
    let mut types = Vec::new();
    for parameter in parameters
        .named_children(&mut cursor)
        .filter(|node| node.kind() == "parameter")
    {
        let ty = parameter.child_by_field_name("type")?;
        types.push((ty, by_reference(parameter, text)));
    }
    for ty in parameters.children_by_field_name("type", &mut cursor) {
        types.push((ty, false));
    }
    types.sort_by_key(|(ty, _)| ty.start_byte());
    let parameters = types
        .into_iter()
        .map(|(ty, by_ref)| Some((by_ref, tokens(ty, text, &generics)?)))
        .collect::<Option<Vec<_>>>()?;
    let interface = child(node, "explicit_interface_specifier")
        .and_then(|qualifier| tokens(qualifier, text, &generics));
    let checked = node.kind() == "operator_declaration"
        && node
            .children(&mut node.walk())
            .any(|token| token.kind() == "checked");
    serde_json::to_string(&(name, arity, interface, parameters, checked)).ok()
}

pub(super) fn receiver_identity(node: Node<'_>, text: &str) -> Option<String> {
    let receiver = child(node, "receiver_parameter")?;
    if receiver.has_error() {
        return None;
    }
    let ty = receiver.child_by_field_name("type")?;
    let parameters = type_parameters(node, text)?;
    let arity = parameters.len();
    let ty = tokens(ty, text, &[parameters])?;
    serde_json::to_string(&(arity, by_reference(receiver, text), ty)).ok()
}

fn by_reference(parameter: Node<'_>, text: &str) -> bool {
    parameter
        .named_children(&mut parameter.walk())
        .filter(|node| node.kind() == "modifier")
        .any(|node| matches!(text.get(node.byte_range()), Some("ref" | "in" | "out")))
}

fn type_parameters<'a>(node: Node<'_>, text: &'a str) -> Option<Vec<&'a str>> {
    let Some(parameters) = child(node, "type_parameter_list") else {
        return Some(vec![]);
    };
    parameters
        .named_children(&mut parameters.walk())
        .filter(|node| node.kind() == "type_parameter")
        .map(|node| {
            text.get(node.child_by_field_name("name")?.byte_range())
                .map(|name| name.trim_start_matches('@'))
        })
        .collect()
}

fn tokens(root: Node<'_>, text: &str, generics: &[Vec<&str>]) -> Option<Vec<String>> {
    let mut pending = vec![root];
    let mut output = Vec::new();
    while let Some(node) = pending.pop() {
        if node.is_extra() || is_tuple_label(node) {
            continue;
        }
        if node.kind() == "identifier" || node.child_count() == 0 {
            let spelling = text.get(node.byte_range())?;
            let generic = node.kind() == "identifier"
                && node.parent().is_none_or(|parent| {
                    !matches!(
                        parent.kind(),
                        "qualified_name" | "alias_qualified_name" | "generic_name"
                    )
                });
            let index = if generic {
                generics.iter().enumerate().find_map(|(scope, names)| {
                    names
                        .iter()
                        .position(|name| *name == spelling.trim_start_matches('@'))
                        .map(|index| (scope, index))
                })
            } else {
                None
            };
            output.push(index.map_or_else(
                || spelling.to_owned(),
                |(scope, index)| format!("type-parameter:{scope}:{index}"),
            ));
        } else {
            for index in (0..node.child_count()).rev() {
                pending.push(node.child(index)?);
            }
        }
    }
    Some(output)
}

fn is_tuple_label(node: Node<'_>) -> bool {
    node.parent().is_some_and(|parent| {
        parent.kind() == "tuple_element" && parent.child_by_field_name("name") == Some(node)
    })
}
