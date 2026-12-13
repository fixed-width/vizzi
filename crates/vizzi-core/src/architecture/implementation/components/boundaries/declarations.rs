use super::{BTreeMap, Destination, File, Inventory, Node, Point, Role, Site, key, syntax};
use crate::model::Fact;
use crate::{c_family, csharp, ecmascript, go, java, python, ruby, rust};
use syntax::{Invocation, part, terminal};

pub(super) fn command(language: &str, node: Node<'_>, text: &str) -> bool {
    let rule = match language {
        "python" => python::entry_point,
        "ruby" => ruby::entry_point,
        "rust" => rust::entry_point,
        "go" => go::entry_point,
        "java" => java::entry_point,
        "csharp" => csharp::entry_point,
        "c" | "cpp" => c_family::entry_point,
        "javascript" | "typescript" | "tsx" => ecmascript::entry_point,
        _ => return false,
    };
    rule(node, text)
}

fn has(node: Node<'_>, text: &str, token: &str) -> bool {
    node.children(&mut node.walk()).any(|n| {
        part(text, n) == token
            || n.kind() == "modifiers" && n.children(&mut n.walk()).any(|c| part(text, c) == token)
    })
}

fn public(
    language: &str,
    node: Node<'_>,
    text: &str,
    fact: &Fact,
    analysis: &crate::model::Analysis,
    visibility: &RubyVisibility,
) -> Option<&'static str> {
    let top = fact.parent.is_none();
    if std::iter::successors(fact.parent, |&i| analysis.facts[i].parent)
        .any(|i| analysis.facts[i].kind == "function")
    {
        return None;
    }
    match language {
        "go" if fact.name.chars().next().is_some_and(char::is_uppercase) => {
            Some("Exported Go identifier")
        }
        "rust" if has(node, text, "pub") => Some("Unrestricted pub visibility"),
        "java" | "csharp" if has(node, text, "public") => Some("Explicit public modifier"),
        "javascript" | "typescript" | "tsx"
            if std::iter::successors(node.parent(), |n| n.parent())
                .take_while(|p| {
                    matches!(
                        p.kind(),
                        "lexical_declaration" | "variable_declaration" | "export_statement"
                    )
                })
                .any(|p| p.kind() == "export_statement") =>
        {
            Some("Function in an export declaration")
        }
        "typescript" | "tsx" if has(node, text, "public") => Some("Explicit public modifier"),
        "python" if !fact.name.starts_with('_') => Some("Public by Python naming convention"),
        "ruby" if visibility.public(node) => Some("Public by Ruby method visibility convention"),
        "c" | "cpp"
            if node.kind() == "function_definition"
                && top
                && fact.unqualified_name_start.is_none()
                && !has(node, text, "static")
                && node
                    .parent()
                    .is_some_and(|n| n.kind() == "translation_unit") =>
        {
            Some("File-scope definition without static. External linkage is possible.")
        }
        _ => None,
    }
}

#[derive(Default)]
pub(super) struct RubyVisibility(BTreeMap<usize, bool>);

impl RubyVisibility {
    pub fn observe(&mut self, node: Node<'_>, text: &str) {
        if node.kind() == "identifier"
            && let Some(parent) = node.parent()
        {
            let public = match part(text, node) {
                "private" | "protected" => false,
                "public" => true,
                _ => return,
            };
            self.0.insert(parent.id(), public);
        }
    }
    fn public(&self, node: Node<'_>) -> bool {
        if node.kind() == "singleton_method" {
            return true;
        }
        node.parent().is_some_and(|p| {
            p.kind() != "argument_list"
                && self
                    .0
                    .get(&p.id())
                    .copied()
                    .unwrap_or(p.kind() != "program")
        })
    }
}

fn markers<'a>(node: Node<'a>, language: &str) -> Vec<Node<'a>> {
    let mut out = Vec::new();
    let parent = node.parent();
    let holder = parent
        .filter(|p| p.kind() == "decorated_definition")
        .unwrap_or(node);
    for child in holder.named_children(&mut holder.walk()) {
        match child.kind() {
            "decorator" => out.push(child),
            "modifiers" | "attribute_list" => {
                out.extend(child.named_children(&mut child.walk()).filter(|n| {
                    matches!(n.kind(), "attribute" | "annotation" | "marker_annotation")
                }))
            }
            _ => {}
        }
    }
    // Rust attributes precede the function in the item list.
    if language == "rust" {
        for prev in std::iter::successors(node.prev_named_sibling(), |n| n.prev_named_sibling())
            .filter(|n| !n.is_extra() && !matches!(n.kind(), "line_comment" | "block_comment"))
            .take_while(|n| n.kind() == "attribute_item")
        {
            out.push(prev);
        }
    }
    out
}

impl Inventory<'_> {
    pub(super) fn declaration(
        &mut self,
        file: &File,
        language: &str,
        text: &str,
        node: Node<'_>,
        dest: Destination,
        visibility: &RubyVisibility,
    ) {
        let analysis = &file.doc.analyses()[dest.member.analysis];
        let fact = &analysis.facts[dest.member.ordinal];
        let mut marked = false;
        for marker in markers(node, language) {
            let expr = if matches!(marker.kind(), "decorator" | "attribute_item") {
                marker.named_child(0).unwrap_or(marker)
            } else {
                marker
            };
            let call = Invocation::new(text, expr);
            let name = call.as_ref().map(|c| c.name).unwrap_or_else(|| {
                terminal(part(text, expr.child_by_field_name("name").unwrap_or(expr)))
            });
            let normal = name.to_ascii_lowercase();
            let source = || {
                Site::Written(
                    file.index,
                    marker.byte_range(),
                    format!(
                        "{} · {}",
                        name,
                        fact.name.chars().take(128).collect::<String>()
                    ),
                )
            };
            if matches!(
                normal.as_str(),
                "hookspec" | "hookimpl" | "hook_spec" | "hook_impl"
            ) {
                let contract = normal.contains("spec");
                let alias = call.as_ref().and_then(|c| {
                    c.args.iter().find(|a| {
                        a.child_by_field_name("name")
                            .is_some_and(|n| part(text, n) == "specname")
                    })
                });
                let hook = match alias {
                    Some(arg) => arg
                        .child_by_field_name("value")
                        .and_then(|n| syntax::literal(text, n)),
                    None => Some(fact.name.as_str()),
                };
                let (kind, role, peer) = if contract {
                    ("hook_contract", Role::Contract, Role::Implementation)
                } else {
                    ("hook_implementation", Role::Implementation, Role::Contract)
                };
                let lookup = hook.filter(|n| !n.is_empty() && n.len() <= 128).map(|n| {
                    self.names
                        .entry(key(role, language, n))
                        .or_default()
                        .push(dest);
                    key(peer, language, n)
                });
                let point = Point::new(
                    kind,
                    "Hook marker. Matching declarations may participate depending on the active plugins.",
                    source(),
                );
                self.record(dest.group, true, point.owned(Some(dest.member)), lookup);
                if let Some(call) = &call {
                    self.classify(file, text, call);
                }
                marked = true;
                continue;
            }
            let kind = match normal.as_str() {
                _ if call.as_ref().is_some_and(|c| syntax::subscription(text, c)) => "subscriber",
                "subscribe" | "subscriber" | "kafkalistener" | "rabbitlistener"
                | "eventlistener" | "messagelistener" => "subscriber",
                "callback" | "eventhandler" => "callback",
                "route" | "requestmapping" | "httpget" | "httppost" | "getmapping"
                | "postmapping" => "handler",
                _ if call.as_ref().and_then(|c| syntax::route(text, c)).is_some() => "handler",
                _ => continue,
            };
            let mut point = Point::new(kind, "Registration marker on this declaration", source());
            if matches!(kind, "handler" | "subscriber") {
                point.operation = call.as_ref().map(|c| c.name_range(text).start);
            }
            point
                .choices
                .push(("implementation", Site::Declaration(dest.member)));
            self.record(dest.group, true, point.owned(Some(dest.member)), None);
            if let Some(call) = &call {
                self.classify(file, text, call);
            }
            marked = true;
        }
        if !marked
            && !command(language, node, text)
            && let Some(reason) = public(language, node, text, fact, analysis, visibility)
        {
            self.record(
                dest.group,
                true,
                Point::new("public_function", reason, Site::Declaration(dest.member)),
                None,
            );
        }
    }
}
