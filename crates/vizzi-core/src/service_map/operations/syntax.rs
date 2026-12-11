//! Small, shared patterns over syntax trees. A string inside a comment or
//! documentation string cannot introduce an invocation or a route.
use std::collections::BTreeMap;
use tree_sitter::Node;

pub(super) fn visit(root: Node<'_>, mut inspect: impl FnMut(Node<'_>)) {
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

pub(super) fn part<'s>(text: &'s str, node: Node<'_>) -> &'s str {
    &text[node.byte_range()]
}

fn word(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(super) fn terminal(s: &str) -> &str {
    s.rsplit(['.', '>', ':']).next().unwrap_or_default().trim()
}

pub(super) fn literal<'s>(text: &'s str, node: Node<'_>) -> Option<&'s str> {
    let s = part(text, node);
    let quote = s.chars().next()?;
    if !matches!(quote, '"' | '\'' | '`') {
        return None;
    }
    let value = s.strip_prefix(quote)?.strip_suffix(quote)?;
    (!value.contains([quote, '\\', '\n'])).then_some(value)
}

pub(super) fn identifier(node: Node<'_>) -> bool {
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

pub(super) struct Invocation<'a, 's> {
    pub name: &'s str,
    pub args: Vec<Node<'a>>,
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
        })?;
        let args = args
            .named_children(&mut args.walk())
            .filter(|n| !n.is_extra())
            .take(6)
            .collect();
        Some(Self { name, args, node })
    }
}

#[derive(Default)]
pub(super) struct Bindings<'s> {
    pub line: Option<usize>,
    fields: BTreeMap<&'s str, usize>,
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
                        found.fields.insert(name, line);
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
                && let Some(&start) = self.fields.get(part(text, n))
                && start <= n.start_position().row + 1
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

fn http(method: &str, path: &str) -> Option<String> {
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

pub(super) fn route(text: &str, call: &Invocation<'_, '_>) -> Option<String> {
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

pub(super) fn request(
    text: &str,
    call: &Invocation<'_, '_>,
    host: &str,
    key: &str,
    bindings: &Bindings<'_>,
) -> Option<(String, Option<usize>)> {
    let arg = |i| call.args.get(i).copied();
    let (method, url) = match call.name {
        "NewRequestWithContext" => (verb(literal(text, arg(1)?)?)?, arg(2)?),
        "NewRequest" | "request" | "Request" => (verb(literal(text, arg(0)?)?)?, arg(1)?),
        "fetch" => {
            let method = if let Some(opts) = arg(1) {
                if opts.kind() != "object" {
                    return None;
                }
                let pair = opts.named_children(&mut opts.walk()).find(|n| {
                    n.child_by_field_name("key")
                        .is_some_and(|k| part(text, k).trim_matches(['\'', '"']) == "method")
                })?;
                verb(literal(text, pair.child_by_field_name("value")?)?)?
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
    if let Some(raw) = literal(text, url) {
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
    let mut expr = url;
    if expr.kind() == "argument" {
        expr = expr.named_child(0)?;
    }
    let suffix = expr.child_by_field_name("right")?;
    let base = expr.child_by_field_name("left")?;
    if text[base.end_byte()..suffix.start_byte()].trim() != "+" {
        return None;
    }
    let bound = bindings.evidence(text, base, key)?;
    Some((http(method, literal(text, suffix)?)?, Some(bound)))
}
