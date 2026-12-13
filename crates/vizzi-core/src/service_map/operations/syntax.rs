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

    fn evidence(&self, text: &str, root: Node<'_>, key: &str) -> Option<usize> {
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

fn verb(name: &str) -> Option<&'static str> {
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

pub(crate) fn route(text: &str, call: &Invocation<'_, '_>) -> Option<String> {
    let first = literal(text, *call.args.first()?)?;
    if matches!(call.name, "Handle" | "HandleFunc") {
        let (method, path) = first.split_once(' ')?;
        return http(verb(method)?, path);
    }
    if matches!(
        call.name,
        "route" | "Route" | "request" | "register_route" | "add_route"
    ) && let Some(method) = verb(first)
    {
        return http(method, literal(text, *call.args.get(1)?)?);
    }
    let decorated = matches!(call.node.kind(), "annotation" | "attribute")
        || call.node.parent().is_some_and(|p| p.kind() == "decorator")
        || call.node.child_by_field_name("block").is_some();
    if !decorated && call.args.len() < 2 {
        return None;
    }
    http(verb(call.name)?, first)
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

pub(super) fn request(
    text: &str,
    call: &Invocation<'_, '_>,
    host: &str,
    key: &str,
    bindings: &Bindings<'_>,
) -> Option<(String, Option<usize>)> {
    let (method, url) = request_url(text, call)?;
    let (base, suffix) = url_parts(text, url)?;
    if let Some(raw) = literal(text, base) {
        let raw = format!("{raw}{suffix}");
        let authority = raw
            .strip_prefix("http://")
            .or_else(|| raw.strip_prefix("https://"))?;
        let (server, path) = authority.split_once('/')?;
        if let Some((name, port)) = server.split_once(':') {
            if name != host
                || !port.bytes().all(|b| b.is_ascii_digit())
                || port.parse::<u16>().is_err()
            {
                return None;
            }
        } else if server != host {
            return None;
        }
        let path = path.split(['?', '#']).next()?;
        return Some((http(method, &format!("/{path}"))?, None));
    }
    let bound = bindings.evidence(text, base, key)?;
    Some((http(method, &suffix)?, Some(bound)))
}
