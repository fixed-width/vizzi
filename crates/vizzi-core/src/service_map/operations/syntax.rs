//! Small, shared patterns over syntax trees. A string inside a comment or
//! documentation string cannot introduce an invocation or a route.
use std::collections::BTreeMap;
use tree_sitter::Node;

pub(crate) fn visit(root: Node<'_>, mut inspect: impl FnMut(Node<'_>)) {
    let mut cursor = root.walk();
    loop {
        let node = cursor.node();
        if !node.is_extra() {
            inspect(node);
            if cursor.goto_first_child() {
                continue;
            }
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

pub(crate) fn part<'s>(text: &'s str, node: Node<'_>) -> &'s str {
    &text[node.byte_range()]
}

fn word(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(crate) fn terminal(s: &str) -> &str {
    s.rsplit(['.', '>', ':']).next().unwrap_or_default().trim()
}

pub(crate) fn keyword(node: Node<'_>) -> bool {
    matches!(node.kind(), "keyword_argument" | "pair")
        || (node.kind() == "argument" && node.child_by_field_name("name").is_some())
}

pub(crate) fn subscription(text: &str, call: &Invocation<'_, '_>) -> bool {
    let normalized = call.name.replace('_', "").to_ascii_lowercase();
    match normalized.trim_end_matches("async") {
        "subscribe" | "subscribeconsumer" | "registersubscriber" | "addsubscriber"
        | "onsubscribe" => true,
        // A bare consume(event) inside a handler is not a subscription.
        "consume" => call.args.len() > 1 || super::flow::receiver(call).is_some(),
        // An HTTP listener's port is not a channel registration.
        "listen" => call.args.first().is_some_and(|n| {
            let raw = part(text, *n);
            raw.parse::<u16>().is_err()
                && literal(text, *n).is_none_or(crate::architecture::identifier)
        }),
        _ => false,
    }
}

/// The key in a JavaScript or TypeScript addService implementation object.
pub(crate) fn rpc_property<'tree>(text: &str, node: Node<'tree>) -> Option<Node<'tree>> {
    if node.kind() != "pair" {
        return None;
    }
    let registration = node.parent()?.parent()?.parent()?;
    if Invocation::new(text, registration)?.name != "addService" {
        return None;
    }
    node.child_by_field_name("key")
}

pub(crate) fn literal<'s>(text: &'s str, node: Node<'_>) -> Option<&'s str> {
    let s = part(text, node);
    let quote = s.chars().next()?;
    if !matches!(quote, '"' | '\'' | '`') {
        return None;
    }
    if node
        .named_children(&mut node.walk())
        .any(|part| matches!(part.kind(), "interpolation" | "template_substitution"))
    {
        return None;
    }
    let value = s.strip_prefix(quote)?.strip_suffix(quote)?;
    (!value.contains([quote, '\\', '\n'])).then_some(value)
}

pub(crate) fn identifier(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "identifier"
            | "field_identifier"
            | "property_identifier"
            | "type_identifier"
            | "constant"
            | "simple_identifier"
    )
}

/// C++ nests a qualified name on the right, Ruby nests the scope on the left.
pub(super) fn qualified_marker<'s>(text: &'s str, node: Node<'_>) -> Option<(&'s str, &'s str)> {
    if !matches!(node.kind(), "qualified_identifier" | "scope_resolution") {
        return None;
    }
    let member = part(text, node.child_by_field_name("name")?);
    if !matches!(member, "Stub" | "NewStub" | "Service") {
        return None;
    }
    let mut scope = node.child_by_field_name("scope")?;
    if scope.kind() == "scope_resolution" {
        scope = scope.child_by_field_name("name")?;
    }
    let owner = part(text, scope);
    word(owner).then_some((owner, member))
}

pub(crate) struct Invocation<'a, 's> {
    pub name: &'s str,
    pub args: Vec<Node<'a>>,
    pub callee: Node<'a>,
    pub truncated: bool,
    pub node: Node<'a>,
}

impl<'a, 's> Invocation<'a, 's> {
    pub fn new(text: &'s str, node: Node<'a>) -> Option<Self> {
        if !matches!(
            node.kind(),
            "call"
                | "call_expression"
                | "invocation_expression"
                | "method_invocation"
                | "annotation"
                | "attribute"
        ) || node.has_error()
        {
            return None;
        }
        let field = |key| node.child_by_field_name(key);
        let target = field("function")
            .or_else(|| field("method"))
            .or_else(|| field("name"))
            .or_else(|| node.named_child(0))?;
        let name = terminal(part(text, target));
        if !word(name) {
            return None;
        }
        let args = field("arguments").or_else(|| {
            node.named_children(&mut node.walk())
                .find(|n| matches!(n.kind(), "attribute_argument_list" | "token_tree"))
        });
        let mut args: Vec<_> = match args {
            Some(list) => list
                .named_children(&mut list.walk())
                .filter(|n| !n.is_extra())
                .take(7)
                .collect(),
            None if node.kind() == "call" && field("block").is_some() => Vec::new(),
            None => return None,
        };
        let truncated = args.len() > 6;
        args.truncate(6);
        Some(Self {
            name,
            args,
            node,
            callee: target,
            truncated,
        })
    }

    pub(super) fn decorated(&self) -> bool {
        matches!(self.node.kind(), "annotation" | "attribute")
            || self.node.parent().is_some_and(|p| p.kind() == "decorator")
            || self.node.child_by_field_name("block").is_some()
    }

    pub fn name_range(&self, text: &str) -> std::ops::Range<usize> {
        let end = self.callee.start_byte() + part(text, self.callee).trim_end().len();
        end - self.name.len()..end
    }
}

#[derive(Default)]
pub(super) struct Bindings<'s> {
    pub line: Option<usize>,
    fields: BTreeMap<&'s str, BTreeMap<usize, usize>>,
}

impl<'s> Bindings<'s> {
    pub fn read(text: &'s str, root: Node<'_>, key: &str) -> Self {
        let mut found = Self::default();
        visit(root, |node| {
            if !(identifier(node) && part(text, node) == key || literal(text, node) == Some(key)) {
                return;
            }
            let line = node.start_position().row + 1;
            found.line.get_or_insert(line);
            // Follow simple assignments and helpers taking an output pointer.
            for parent in std::iter::successors(node.parent(), |n| n.parent()).take(6) {
                if parent.end_byte() - parent.start_byte() > 1024 {
                    break;
                }
                let dest = match parent.kind() {
                    "argument_list" | "arguments" => parent
                        .named_child(0)
                        .and_then(|n| part(text, n).strip_prefix('&')),
                    "short_var_declaration"
                    | "assignment"
                    | "assignment_expression"
                    | "assignment_statement" => {
                        parent.child_by_field_name("left").map(|n| part(text, n))
                    }
                    "variable_declarator" | "init_declarator" | "let_declaration" | "var_spec" => {
                        parent.named_child(0).map(|n| part(text, n))
                    }
                    _ => None,
                };
                if let Some(dest) = dest {
                    let name = terminal(dest);
                    if word(name) {
                        found
                            .fields
                            .entry(name)
                            .or_default()
                            .insert(node.start_byte(), line);
                    }
                    break;
                }
            }
        });
        found
    }

    pub(super) fn evidence(&self, text: &str, root: Node<'_>, key: &str) -> Option<usize> {
        let mut line = None;
        visit(root, |n| {
            if literal(text, n) == Some(key) || (identifier(n) && part(text, n) == key) {
                line = Some(n.start_position().row + 1);
            } else if identifier(n)
                && let Some(positions) = self.fields.get(part(text, n))
                && let Some((_, &start)) = positions.range(..n.start_byte()).next_back()
            {
                line = Some(start);
            }
        });
        line
    }
}

pub(super) fn verb(name: &str) -> Option<&'static str> {
    match name
        .trim_end_matches("Async")
        .to_ascii_lowercase()
        .trim_start_matches("http_")
    {
        "get" | "httpget" | "getmapping" | "mapget" => Some("GET"),
        "post" | "httppost" | "postmapping" | "mappost" => Some("POST"),
        "put" | "httpput" | "putmapping" | "mapput" => Some("PUT"),
        "patch" | "httppatch" | "patchmapping" | "mappatch" => Some("PATCH"),
        "delete" | "httpdelete" | "deletemapping" | "mapdelete" => Some("DELETE"),
        "head" => Some("HEAD"),
        "options" => Some("OPTIONS"),
        _ => None,
    }
}

pub(crate) fn http(method: &str, path: &str) -> Option<String> {
    if !path.starts_with('/')
        || path.len() > 512
        || path.contains("//")
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/-._~".contains(&b))
    {
        return None;
    }
    Some(format!("{method} {path}"))
}

pub(super) fn parameter(segment: &str) -> bool {
    let name = segment
        .strip_prefix(':')
        .or_else(|| segment.strip_prefix('{')?.strip_suffix('}'))
        .or_else(|| segment.strip_prefix('<')?.strip_suffix('>'));
    name.is_some_and(word)
}

fn pattern(method: &str, path: &str) -> Option<String> {
    if path.len() > 512 || !path.starts_with('/') || path.contains("//") {
        return None;
    }
    path.split('/')
        .all(|s| {
            parameter(s)
                || s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        })
        .then(|| format!("{method} {path}"))
}

pub(crate) fn route(text: &str, call: &Invocation<'_, '_>) -> Option<String> {
    let first = literal(text, *call.args.first()?)?;
    if matches!(call.name, "Handle" | "HandleFunc") {
        let (method, path) = first.split_once(' ')?;
        return pattern(verb(method)?, path);
    }
    if matches!(
        call.name,
        "route" | "Route" | "request" | "register_route" | "add_route"
    ) && let Some(method) = verb(first)
    {
        return pattern(method, literal(text, *call.args.get(1)?)?);
    }
    if !call.decorated() && call.args.len() < 2 {
        return None;
    }
    pattern(verb(call.name)?, first)
}

pub(crate) struct MethodRoute<'tree, 's> {
    pub call: Invocation<'tree, 's>,
    pub operation: Option<String>,
    pub span: std::ops::Range<usize>,
}

// Only known method and layer calls preserve a method router in their receiver.
pub(crate) fn method_routes<'tree, 's>(
    text: &'s str,
    route: &Invocation<'tree, 's>,
) -> Vec<MethodRoute<'tree, 's>> {
    let mut found = Vec::new();
    if route.name != "route" || route.args.len() != 2 {
        return found;
    }
    let Some(path) = literal(text, route.args[0]).filter(|path| path.starts_with('/')) else {
        return found;
    };
    let mut next = Some(route.args[1]);
    while let Some(call) =
        next.and_then(|node| Invocation::new(text, crate::syntax::unparenthesized(node)))
    {
        next = call
            .callee
            .child_by_field_name("value")
            .or_else(|| call.callee.child_by_field_name("object"))
            .or_else(|| call.node.child_by_field_name("receiver"));
        match call.name {
            "layer" | "route_layer" => continue,
            "get" | "post" | "put" | "delete" | "patch" | "head" | "options" | "trace" => {}
            _ => break,
        }
        let operation = pattern(&call.name.to_ascii_uppercase(), path);
        let span = call.name_range(text);
        found.push(MethodRoute {
            call,
            operation,
            span,
        });
    }
    // A single registration belongs to route(). Chained verbs each need
    // their own name span, including when written on the same line.
    if let [single] = found.as_mut_slice() {
        single.span = route.name_range(text);
    }
    found
}

fn fetch_method(text: &str, options: Node<'_>) -> Option<&'static str> {
    if options.kind() != "object" {
        return None;
    }
    let mut method = "GET";
    for item in options
        .named_children(&mut options.walk())
        .filter(|n| !n.is_extra())
    {
        let key = match item.kind() {
            "pair" => item.child_by_field_name("key")?,
            "shorthand_property_identifier" => item,
            _ => return None, // Spreads and accessors could override the method.
        };
        let name = match key.kind() {
            "property_identifier" | "shorthand_property_identifier" | "number" => part(text, key),
            "string" => literal(text, key)?,
            _ => return None,
        };
        if name.contains('\\') || name == "__proto__" {
            return None;
        }
        if name == "method" {
            method = verb(literal(text, item.child_by_field_name("value")?)?)?;
        }
    }
    Some(method)
}

// The first operand can be an address expression. Every subsequent operand
// must be literal, including inside parenthesised additions.
pub(crate) fn url_parts<'a>(text: &str, url: Node<'a>) -> Option<(Node<'a>, String)> {
    let mut pending = vec![url];
    let mut base = None;
    let mut suffix = String::new();
    while let Some(node) = pending.pop() {
        let node = crate::syntax::unparenthesized(node);
        if let (Some(left), Some(right)) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) {
            if text.get(left.end_byte()..right.start_byte())?.trim() != "+" {
                return None;
            }
            pending.extend([right, left]);
        } else if base.is_none() {
            base = Some(node);
        } else {
            suffix.push_str(literal(text, node)?);
        }
    }
    Some((base?, suffix))
}

pub(crate) fn request_url<'tree>(
    text: &str,
    call: &Invocation<'tree, '_>,
) -> Option<(&'static str, Node<'tree>)> {
    let arg = |i| call.args.get(i).copied();
    let (method, url) = match call.name {
        "NewRequestWithContext" => (verb(literal(text, arg(1)?)?)?, arg(2)?),
        "NewRequest" | "request" | "Request" => (verb(literal(text, arg(0)?)?)?, arg(1)?),
        "fetch" => {
            let method = if let Some(opts) = arg(1) {
                fetch_method(text, opts)?
            } else {
                "GET"
            };
            (method, arg(0)?)
        }
        _ => (verb(call.name)?, arg(0)?),
    };
    if url.end_byte() - url.start_byte() > 2048 {
        return None;
    }
    let url = if url.kind() == "argument" {
        url.named_child(0)?
    } else {
        url
    };
    Some((method, url))
}
