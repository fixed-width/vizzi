use super::{
    Lookup, Node,
    network::Addresses,
    syntax::{self, Invocation, part},
};
use std::ops::Range;

pub(super) enum Callback<'a> {
    Name(&'a str),
    Inline(Range<usize>),
}
pub(super) struct Action<'a> {
    pub kind: &'static str,
    pub explanation: &'static str,
    pub label: String,
    pub entry: bool,
    pub peers: Vec<usize>,
    pub callback: Option<Callback<'a>>,
}

fn callback<'a>(text: &'a str, mut node: Node<'_>) -> Option<Callback<'a>> {
    if node.kind() == "keyword_argument" {
        node = node.child_by_field_name("value")?;
    }
    if node.kind() == "argument" {
        node = node.named_child(0)?;
    }
    let node = crate::syntax::unparenthesized(node);
    if matches!(
        node.kind(),
        "lambda"
            | "lambda_expression"
            | "arrow_function"
            | "function_expression"
            | "func_literal"
            | "closure_expression"
            | "block"
            | "do_block"
            | "anonymous_method_expression"
    ) {
        return Some(Callback::Inline(node.byte_range()));
    }
    if node.byte_range().len() > 512 {
        return None;
    }
    let raw = part(text, node).trim_start_matches(['&', ':']);
    let name = syntax::terminal(raw);
    if name.is_empty()
        || name.len() > 128
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.$:->".contains(&b))
    {
        return None;
    }
    Some(Callback::Name(name))
}

pub(super) fn rpc<'a>(text: &'a str, node: Node<'_>) -> Option<(Range<usize>, Action<'a>)> {
    let key = syntax::rpc_property(text, node)?;
    if key.kind() != "property_identifier" || key.byte_range().len() > 256 {
        return None;
    }
    Some((
        key.byte_range(),
        Action {
            kind: "handler",
            explanation: "Method in a gRPC service registration",
            label: format!("gRPC · {}", part(text, key)),
            entry: true,
            peers: vec![],
            callback: callback(text, node.child_by_field_name("value")?),
        },
    ))
}

// Only known method and layer calls preserve a method router in their receiver.
pub(super) fn methods<'tree, 's>(
    text: &'s str,
    route: &Invocation<'tree, 's>,
) -> Vec<(Invocation<'tree, 's>, Action<'s>)> {
    let mut found = Vec::new();
    if route.name != "route" || route.args.len() != 2 {
        return found;
    }
    let Some(path) = syntax::literal(text, route.args[0]).filter(|path| path.starts_with('/'))
    else {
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
        let label =
            syntax::http(&call.name.to_ascii_uppercase(), path).unwrap_or_else(|| call.name.into());
        let handler = call.args.first().and_then(|&node| callback(text, node));
        found.push((
            call,
            Action {
                kind: "handler",
                explanation: "HTTP method on a route registration",
                label,
                entry: true,
                peers: vec![],
                callback: handler,
            },
        ));
    }
    found
}

pub(super) fn recognise<'a>(
    text: &'a str,
    call: &Invocation<'_, '_>,
    addresses: &Addresses<'_>,
    peers: &[Lookup],
) -> Option<Action<'a>> {
    if matches!(call.node.kind(), "attribute" | "annotation")
        || call.node.parent().is_some_and(|p| p.kind() == "decorator")
    {
        return None;
    }
    let normalized = call.name.replace('_', "").to_ascii_lowercase();
    let name = normalized.strip_suffix("async").unwrap_or(&normalized);
    let mut handler = call.node.child_by_field_name("block").or_else(|| {
        if call.truncated {
            None
        } else {
            call.args.last().copied()
        }
    });
    let mut network = vec![];
    let mut route = syntax::route(text, call);
    let (kind, explanation, entry) = match name {
        "subscribe" | "addsubscriber" | "registersubscriber" | "onsubscribe" => (
            "subscriber",
            "Subscription call. The callback can be supplied at runtime.",
            true,
        ),
        "on" | "once" | "addeventlistener" | "addlistener" | "setcallback" | "registercallback"
        | "addcallback" | "registerhook" | "addhook" | "settimeout" | "setinterval" => {
            if matches!(name, "settimeout" | "setinterval") {
                handler = call.args.first().copied();
            } else if name == "addeventlistener" {
                handler = call.args.get(1).copied();
            }
            (
                "callback",
                "Callback registration. Named targets are spelling matches in this selection.",
                true,
            )
        }
        "registerhandler" | "addhandler" | "handlefunc" | "registerroute" | "addroute" => {
            ("handler", "Handler registration by call spelling", true)
        }
        "route" if call.args.len() >= 2 => {
            if let Some(path) = syntax::literal(text, call.args[0])
                && path.starts_with('/')
            {
                route = syntax::http("Route", path);
            }
            ("handler", "Route registration by call spelling", true)
        }
        "publish" | "publishmessage" | "publishmessages" | "sendmessage" | "writemessages"
        | "produce" | "rdkafkaproduce" | "enqueue" => (
            "publication",
            "Possible message publication from a written call. Delivery is unknown.",
            false,
        ),
        "query" | "queryrow" | "querycontext" | "queryrowcontext" | "execute" | "executequery"
        | "executesql" | "executenonquery" | "executemany" | "executebatch" | "sqlite3exec"
        | "sqlite3step" | "pqexec" => (
            "data_access",
            "Possible data access from a written query or execution method.",
            false,
        ),
        _ if route.is_some() => ("handler", "HTTP registration with a literal route", true),
        _ => {
            network = addresses.matches(text, call, peers)?;
            (
                "network",
                "Request or channel syntax. A configured address suggests a possible peer.",
                false,
            )
        }
    };
    Some(Action {
        kind,
        explanation,
        entry,
        label: route.unwrap_or_else(|| call.name.into()),
        peers: network,
        callback: if entry {
            handler.and_then(|n| callback(text, n))
        } else {
            None
        },
    })
}
