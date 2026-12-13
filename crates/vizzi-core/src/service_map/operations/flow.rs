//! Scoped source bindings shared by network exits and operation matching.
use super::syntax::{self, Invocation, part};
use crate::{architecture::address, syntax::unparenthesized};
use std::collections::BTreeMap;
use tree_sitter::Node;
#[derive(Clone, Copy)]
pub(crate) enum Address<'a> {
    Host(&'a str, bool),
    Setting(&'a str),
}

pub(crate) fn ruby_env_fetch(text: &str, call: &Invocation<'_, '_>) -> bool {
    call.name == "fetch"
        && call
            .node
            .child_by_field_name("receiver")
            .is_some_and(|n| part(text, n) == "ENV")
}

pub(crate) fn direct<'a>(text: &'a str, node: Node<'_>) -> Option<Address<'a>> {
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
        return address(literal).map(|host| Address::Host(host, http));
    }
    let expr = part(text, node);
    if let Some(key) = expr.strip_prefix("process.env.")
        && crate::architecture::identifier(key)
        && !key.contains('.')
    {
        return Some(Address::Setting(key));
    }
    for prefix in ["ENV[", "os.environ[", "process.env["] {
        if let Some(index) = expr.strip_prefix(prefix).and_then(|s| s.strip_suffix(']')) {
            let key = index
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| index.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))?;
            return Some(Address::Setting(key));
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
    syntax::literal(text, key).map(Address::Setting)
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

struct Scope<'s, T> {
    end: usize,
    function: bool,
    // Keep a binding's position even if its value cannot be resolved.
    bindings: BTreeMap<&'s str, (usize, Option<T>)>,
}

pub(crate) struct Locals<'s, T> {
    scopes: Vec<Scope<'s, T>>,
}

impl<T> Default for Locals<'_, T> {
    fn default() -> Self {
        Self { scopes: vec![] }
    }
}

impl<'s, T> Locals<'s, T> {
    fn binding(&self, key: &str) -> Option<&(usize, Option<T>)> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.bindings.get(key))
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Option<T>> {
        self.binding(key).map(|(_, value)| value)
    }

    pub(super) fn position(&self, key: &str) -> Option<usize> {
        self.binding(key)
            .or_else(|| self.binding(key.split_once('.')?.0))
            .map(|&(byte, _)| byte)
    }

    pub(crate) fn observe(
        &mut self,
        text: &'s str,
        node: Node<'_>,
        resolve: impl FnOnce(&Self, Node<'_>) -> Option<T>,
        uncertain: impl FnOnce(&T) -> Option<T>,
    ) {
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
                    scope.bindings.insert(name, (params.start_byte(), None));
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
            "augmented_assignment"
            | "augmented_assignment_expression"
            | "operator_assignment"
            | "compound_assignment_expr" => (field("left"), None, false),
            "assignment" | "assignment_expression" | "assignment_statement" => {
                let plain = field("operator").is_none_or(|op| part(text, op) == "=");
                (field("left"), field("right").filter(|_| plain), false)
            }
            _ => return,
        };
        let Some(key) = key
            .map(|mut n| {
                if n.kind() == "expression_list"
                    && n.named_child_count() == 2
                    && value.is_some_and(|v| v.named_child_count() == 1)
                    && let Some(first) = n.named_child(0)
                {
                    n = first;
                }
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
                resolve(self, inner)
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
                    let previous = ancestor
                        .bindings
                        .get(key)
                        .and_then(|(_, value)| value.as_ref())
                        .and_then(uncertain);
                    ancestor.bindings.insert(key, (node.start_byte(), previous));
                    break;
                }
            }
        }
        scope.bindings.insert(key, (node.start_byte(), endpoint));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HttpValue {
    Client,
    Options,
}

#[derive(Default, Clone, Copy)]
pub(super) struct Value<'s> {
    pub source: Option<(Address<'s>, usize)>,
    pub literal: Option<&'s str>,
    pub channel: Option<usize>,
    pub constructor: Option<(&'s str, usize)>,
    pub group: Option<(&'s str, usize)>,
    pub field: Option<&'s str>,
    pub conditional: bool,
    pub http: Option<HttpValue>,
}

pub(super) type Flow<'s> = Locals<'s, Value<'s>>;

pub(super) fn argument(node: Node<'_>) -> Node<'_> {
    if matches!(node.kind(), "argument" | "keyword_argument") {
        node.child_by_field_name("value")
            .or_else(|| node.named_child(0))
            .unwrap_or(node)
    } else {
        node
    }
}

pub(super) fn receiver<'a>(call: &Invocation<'a, '_>) -> Option<Node<'a>> {
    let n = call.callee;
    call.node
        .child_by_field_name("receiver")
        .or_else(|| call.node.child_by_field_name("object"))
        .or_else(|| n.child_by_field_name("object"))
        .or_else(|| n.child_by_field_name("operand"))
        .or_else(|| n.child_by_field_name("argument"))
        .or_else(|| n.child_by_field_name("value"))
        .or_else(|| n.child_by_field_name("expression"))
        .or_else(|| {
            (n.named_child_count() > 1)
                .then(|| n.named_child(0))
                .flatten()
        })
}

pub(crate) fn named<'a>(text: &str, node: Node<'a>, names: &[&str]) -> Option<Node<'a>> {
    let key = node
        .child_by_field_name("key")
        .or_else(|| node.child_by_field_name("name"))?;
    let spelling = syntax::literal(text, key).unwrap_or_else(|| part(text, key));
    if !names.contains(&spelling) {
        return None;
    }
    node.child_by_field_name("value").or_else(|| {
        (node.kind() == "argument" && node.named_child_count() == 2)
            .then(|| node.named_child(1))
            .flatten()
    })
}

pub(super) fn field<'a>(text: &str, node: Node<'a>, names: &[&str]) -> Option<Node<'a>> {
    node.named_children(&mut node.walk())
        .take(32)
        .find_map(|child| named(text, child, names))
}

pub(super) fn service_name(raw: &str) -> Option<&str> {
    let raw = raw
        .trim_end_matches("::new")
        .trim_end_matches(".new")
        .trim_end_matches("::connect");
    let name = if let Some(name) = raw
        .strip_suffix("::NewStub")
        .or_else(|| raw.strip_suffix("::Stub"))
        .or_else(|| raw.strip_suffix(".newBlockingStub"))
        .or_else(|| raw.strip_suffix(".newFutureStub"))
        .or_else(|| raw.strip_suffix(".newStub"))
    {
        name.trim_end_matches("Grpc")
    } else {
        raw.strip_suffix("BlockingStub")
            .or_else(|| raw.strip_suffix("Stub"))
            .or_else(|| raw.strip_suffix("Client"))?
    };
    let name = syntax::terminal(name);
    let name = name.strip_prefix("New").unwrap_or(name);
    (!name.is_empty() && name.len() <= 256 && crate::architecture::identifier(name)).then_some(name)
}

pub(super) const GROUPS: &[&str] = &["group", "groupId", "group_id", "consumerGroup", "group.id"];

impl<'s> Flow<'s> {
    pub fn record(&mut self, text: &'s str, node: Node<'_>) {
        self.observe(
            text,
            node,
            |flow, inner| flow.value(text, inner, 0),
            |old| {
                // A field copied before a conditional override remains a possible
                // receiver. Never keep an address as a definite binding.
                Some(Value {
                    field: Some(old.field?),
                    conditional: true,
                    ..Default::default()
                })
            },
        );
        if let Some(call) = Invocation::new(text, node)
            && let [first, second, ..] = call.args.as_slice()
            && let Some(out) = part(text, *first)
                .strip_prefix('&')
                .filter(|s| crate::architecture::identifier(s))
            && let Some(key) =
                syntax::literal(text, *second).filter(|s| crate::architecture::identifier(s))
            && let Some(scope) = self.scopes.last_mut()
        {
            scope.bindings.insert(
                out,
                (
                    node.start_byte(),
                    Some(Value {
                        source: Some((Address::Setting(key), second.start_byte())),
                        ..Default::default()
                    }),
                ),
            );
        }
    }

    pub fn value(&self, text: &'s str, node: Node<'_>, depth: u8) -> Option<Value<'s>> {
        if depth > 10 || node.byte_range().len() > 2048 {
            return None;
        }
        let node = unparenthesized(argument(node));
        if matches!(node.kind(), "object" | "dictionary" | "hash") {
            return Some(Value {
                http: Some(HttpValue::Options),
                ..Default::default()
            });
        }
        let raw = part(text, node);
        if let Some(address) = direct(text, node) {
            return Some(Value {
                source: Some((address, node.start_byte())),
                literal: syntax::literal(text, node),
                ..Default::default()
            });
        }
        if let Some(literal) = syntax::literal(text, node) {
            return Some(Value {
                literal: Some(literal),
                ..Default::default()
            });
        }
        if let Some(value) = self.get(raw) {
            return *value;
        }
        if raw.contains('.') && crate::architecture::identifier(raw) {
            return Some(Value {
                field: Some(syntax::terminal(raw)),
                ..Default::default()
            });
        }
        let call = Invocation::new(text, node);
        let (mut constructor, args) = if let Some(ref call) = call {
            let mut ty = part(text, call.callee);
            if matches!(ty, "newStub" | "newBlockingStub" | "newFutureStub")
                && node.kind() == "method_invocation"
            {
                ty = text.get(node.start_byte()..call.callee.end_byte())?;
            }
            if ty == "new"
                && let Some(r) = receiver(call)
            {
                ty = part(text, r);
            }
            if matches!(
                call.name,
                "unwrap"
                    | "expect"
                    | "build"
                    | "usePlaintext"
                    | "useTransportSecurity"
                    | "producer"
                    | "consumer"
                    | "createProducer"
                    | "createConsumer"
            ) && let Some(receiver) = receiver(call)
                && let Some(mut value) = self.value(text, receiver, depth + 1)
            {
                if let Some(group) = call.args.first().and_then(|n| field(text, *n, GROUPS)) {
                    value.group = syntax::literal(text, group).map(|s| (s, group.start_byte()));
                }
                return Some(value);
            }
            (ty, call.args.clone())
        } else if matches!(node.kind(), "new_expression" | "object_creation_expression") {
            let ty = node
                .child_by_field_name("constructor")
                .or_else(|| node.child_by_field_name("type"))?;
            let list = node.child_by_field_name("arguments")?;
            (
                part(text, ty),
                list.named_children(&mut list.walk())
                    .filter(|n| !n.is_extra())
                    .take(6)
                    .collect(),
            )
        } else {
            return None;
        };
        constructor = constructor.trim();
        let name = syntax::terminal(constructor);
        if matches!(
            constructor,
            "axios.create"
                | "axios"
                | "requests.Session"
                | "requests.session"
                | "httpx.Client"
                | "httpx.AsyncClient"
                | "reqwest::Client::new"
                | "reqwest::Client::builder"
                | "http.Client"
                | "HttpClient.newHttpClient"
                | "Net::HTTP"
        ) || name == "HttpClient"
        {
            return Some(Value {
                http: Some(HttpValue::Client),
                ..Default::default()
            });
        }
        let factory = service_name(constructor).is_some();
        let channel = name.ends_with("CreateClient")
            || name == "createClient"
            || matches!(
                name,
                "connect"
                    | "Connect"
                    | "Dial"
                    | "DialContext"
                    | "NewClient"
                    | "CreateChannel"
                    | "insecure_channel"
                    | "secure_channel"
                    | "forAddress"
                    | "ForAddress"
                    | "forTarget"
                    | "ForTarget"
                    | "Kafka"
                    | "KafkaProducer"
                    | "KafkaConsumer"
                    | "Producer"
                    | "Consumer"
                    | "Bus"
                    | "Client"
                    | "broker"
                    | "NewProducer"
                    | "NewConsumer"
                    | "NewPublisher"
                    | "NewSubscriber"
                    | "NewConsumerGroup"
                    | "NewWriter"
                    | "NewReader"
            );
        if !factory && !channel {
            return None;
        }
        let mut input = args.get(usize::from(name == "DialContext")).copied();
        let mut group = None;
        for &n in &args {
            let fields = [
                "brokers",
                "bootstrap_servers",
                "bootstrap.servers",
                "url",
                "target",
                "address",
                "servers",
                "host",
            ];
            if let Some(addr) = named(text, n, &fields).or_else(|| field(text, n, &fields)) {
                input = Some(addr);
            }
            if let Some(v) = named(text, n, GROUPS).or_else(|| field(text, n, GROUPS)) {
                group = syntax::literal(text, v).map(|s| (s, v.start_byte()));
            }
        }
        let mut value = input
            .and_then(|mut n| {
                if matches!(n.kind(), "array" | "list") && n.named_child_count() == 1 {
                    n = n.named_child(0)?;
                }
                self.value(text, n, depth + 1)
            })
            .unwrap_or_default();
        if factory {
            value.constructor = Some((constructor, node.start_byte()));
        }
        if channel {
            value.channel = Some(node.start_byte());
        }
        value.group = group.or(value.group);
        Some(value)
    }
}
