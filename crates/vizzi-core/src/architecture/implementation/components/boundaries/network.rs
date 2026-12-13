//! Match the address expression only. Neither URLs nor setting values leave the scan.
use super::{
    BTreeMap, Lookup, Node,
    syntax::{self, Invocation, part},
};
use crate::{architecture::address, syntax::unparenthesized};

#[derive(Clone, Copy)]
enum Endpoint<'a> {
    Host(&'a str, bool),
    Setting(&'a str),
}

fn ruby_env_fetch(text: &str, call: &Invocation<'_, '_>) -> bool {
    call.name == "fetch"
        && call
            .node
            .child_by_field_name("receiver")
            .is_some_and(|n| part(text, n) == "ENV")
}

fn direct<'a>(text: &'a str, node: Node<'_>) -> Option<Endpoint<'a>> {
    let node = unparenthesized(node);
    if let Some(literal) = syntax::literal(text, node) {
        if literal.contains(['$', '{', '#']) {
            return None;
        }
        let http = literal.starts_with("http://") || literal.starts_with("https://");
        let authority = literal
            .split_once("://")
            .map_or(literal, |(_, tail)| tail)
            .split(['/', '?'])
            .next()?;
        if let Some((_, port)) = authority.split_once(':') {
            port.parse::<u16>().ok()?;
        }
        return address(literal).map(|host| Endpoint::Host(host, http));
    }
    let expr = part(text, node);
    if let Some(key) = expr.strip_prefix("process.env.")
        && crate::architecture::identifier(key)
        && !key.contains('.')
    {
        return Some(Endpoint::Setting(key));
    }
    for prefix in ["ENV[", "os.environ[", "process.env["] {
        if let Some(index) = expr.strip_prefix(prefix).and_then(|s| s.strip_suffix(']')) {
            let key = index
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| index.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))?;
            return Some(Endpoint::Setting(key));
        }
    }
    let mut call = Invocation::new(text, node)?;
    if matches!(call.name, "unwrap" | "expect") {
        call = Invocation::new(text, call.callee.child_by_field_name("value")?)?;
    }
    if !ruby_env_fetch(text, &call)
        && !matches!(call.name, "getenv" | "Getenv" | "GetEnvironmentVariable")
        && !matches!(
            part(text, call.callee),
            "std::env::var" | "env::var" | "os.environ.get"
        )
    {
        return None;
    }
    let mut key = *call.args.first()?;
    if key.kind() == "argument" {
        key = key.named_child(0)?;
    }
    syntax::literal(text, key).map(Endpoint::Setting)
}

fn is_scope(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "block"
            | "statement_block"
            | "compound_statement"
            | "body_statement"
            | "method"
            | "singleton_method"
            | "program"
            | "module"
            | "source_file"
            | "compilation_unit"
            | "translation_unit"
            | "class_body"
    )
}

// C and C++ put the parameter list on a declarator, outside the body.
// Bind its names to the function definition that contains both.
fn parameters(node: Node<'_>) -> Option<Node<'_>> {
    match node.kind() {
        "function_declarator" => None,
        "function_definition" | "lambda_expression"
            if node.child_by_field_name("declarator").is_some() =>
        {
            let mut decl = node.child_by_field_name("declarator")?;
            loop {
                if let Some(params) = decl.child_by_field_name("parameters") {
                    return Some(params);
                }
                decl = decl.child_by_field_name("declarator")?;
            }
        }
        _ => node
            .child_by_field_name("parameters")
            .or_else(|| node.child_by_field_name("parameter")),
    }
}

fn parameter_names<'s>(params: Node<'_>, text: &'s str, mut bind: impl FnMut(&'s str)) {
    if syntax::identifier(params) {
        bind(part(text, params));
        return;
    }
    // Follow only binding positions. Types, default values and destructuring
    // keys may reference an outer variable without introducing a new one.
    let mut pending: Vec<_> = params.named_children(&mut params.walk()).collect();
    while let Some(param) = pending.pop() {
        let field = |name| param.child_by_field_name(name);
        match param.kind() {
            "identifier" | "shorthand_property_identifier_pattern" => bind(part(text, param)),
            "parameter_declaration" if field("name").is_some() => {
                // Go can declare several parameters with the same type.
                for name in param.children_by_field_name("name", &mut param.walk()) {
                    bind(part(text, name));
                }
            }
            "object_pattern" | "array_pattern" | "tuple_pattern" => {
                pending.extend(param.named_children(&mut param.walk()));
            }
            "pair_pattern" => pending.extend(field("value")),
            "reference_declarator"
            | "parenthesized_declarator"
            | "typed_parameter"
            | "list_splat_pattern"
            | "dictionary_splat_pattern"
            | "rest_pattern" => {
                pending.extend(param.named_child(0));
            }
            _ => pending.extend(
                field("declarator")
                    .or_else(|| field("pattern"))
                    .or_else(|| field("name"))
                    .or_else(|| field("left")),
            ),
        }
    }
}

struct Scope<'s> {
    end: usize,
    function: bool,
    bindings: BTreeMap<&'s str, Option<Endpoint<'s>>>,
}

#[derive(Default)]
pub(super) struct Addresses<'s> {
    scopes: Vec<Scope<'s>>,
}

impl<'s> Addresses<'s> {
    pub fn observe(&mut self, text: &'s str, node: Node<'_>) {
        while self
            .scopes
            .last()
            .is_some_and(|scope| scope.end <= node.start_byte())
        {
            self.scopes.pop();
        }
        let field = |name| node.child_by_field_name(name);
        let params = parameters(node);
        if params.is_some() || is_scope(node) {
            let mut scope = Scope {
                end: node.end_byte(),
                function: params.is_some() || matches!(node.kind(), "method" | "singleton_method"),
                bindings: BTreeMap::new(),
            };
            if let Some(params) = params {
                parameter_names(params, text, |name| {
                    scope.bindings.insert(name, None);
                });
            }
            self.scopes.push(scope);
        }
        let (key, value, declare) = match node.kind() {
            "variable_declarator" | "init_declarator" | "let_declaration" | "var_spec" => (
                field("name")
                    .or_else(|| field("pattern"))
                    .or_else(|| field("declarator")),
                field("value").or_else(|| node.named_child(1)),
                true,
            ),
            "short_var_declaration" => (field("left"), field("right"), true),
            "assignment" | "assignment_expression" | "assignment_statement" => {
                (field("left"), field("right"), false)
            }
            _ => return,
        };
        let Some(key) = key
            .map(|mut n| {
                while let Some(inner) = n.child_by_field_name("declarator") {
                    n = inner;
                }
                part(text, n)
            })
            .filter(|k| crate::architecture::identifier(k))
        else {
            return;
        };
        let endpoint = value
            .filter(|n| n.byte_range().len() <= 2048)
            .and_then(|n| {
                let inner = if n.kind() == "expression_list" && n.named_child_count() == 1 {
                    n.named_child(0)?
                } else {
                    n
                };
                direct(text, inner)
            });
        let Some((scope, outer)) = self.scopes.split_last_mut() else {
            return;
        };
        if !declare && !scope.function && !scope.bindings.contains_key(key) {
            // A branch may or may not run. Do not retain either URL after it.
            for ancestor in outer.iter_mut().rev() {
                // A write that crosses a function boundary shadows any outer
                // value for this function only. Its siblings are independent.
                if ancestor.function || ancestor.bindings.contains_key(key) {
                    ancestor.bindings.insert(key, None);
                    break;
                }
            }
        }
        scope.bindings.insert(key, endpoint);
    }

    pub fn matches(
        &self,
        text: &str,
        call: &Invocation<'_, '_>,
        peers: &[Lookup],
    ) -> Option<Vec<usize>> {
        if ruby_env_fetch(text, call) {
            return None;
        }
        let channel = matches!(
            call.name,
            "Dial"
                | "DialContext"
                | "CreateChannel"
                | "insecure_channel"
                | "secure_channel"
                | "connect"
        );
        let mut url = if channel {
            *call.args.get(usize::from(call.name == "DialContext"))?
        } else if call.name == "fetch" {
            // Unlike operation pairing, address evidence needs no HTTP method.
            *call.args.first()?
        } else {
            syntax::request_url(text, call)?.1
        };
        if url.byte_range().len() > 2048 {
            return None;
        }
        if url.kind() == "argument" {
            url = url.named_child(0)?;
        }
        let (base, suffix) = syntax::url_parts(text, url)?;
        let base = unparenthesized(base);
        let mut endpoint = direct(text, base);
        if syntax::identifier(base) {
            let name = part(text, base);
            endpoint = self
                .scopes
                .iter()
                .rev()
                .find_map(|scope| scope.bindings.get(name))
                .copied()
                .flatten();
        }
        if !suffix.is_empty() && !suffix.starts_with('/') {
            endpoint = None;
        }
        if matches!(endpoint, Some(Endpoint::Host(_, false))) && !channel {
            endpoint = None;
        }
        if endpoint.is_none()
            && !matches!(call.name, "fetch" | "NewRequest" | "NewRequestWithContext")
            && !syntax::literal(text, base)
                .is_some_and(|s| s.starts_with("http://") || s.starts_with("https://"))
        {
            return None;
        }
        Some(
            peers
                .iter()
                .enumerate()
                .filter_map(|(i, p)| match endpoint {
                    Some(Endpoint::Host(host, _)) if p.host == host => Some(i),
                    Some(Endpoint::Setting(key)) if p.setting == key => Some(i),
                    _ => None,
                })
                .collect(),
        )
    }
}
