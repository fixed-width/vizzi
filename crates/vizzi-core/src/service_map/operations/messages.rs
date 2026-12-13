//! Publications and subscriptions meet only at a transport identity and a literal topic.
use super::{
    Endpoint, Invocation, MAX_SITES, contains,
    flow::{self, Address, Flow},
    part, scan, scan_matching, syntax, visit,
};
use crate::{
    architecture::{Graph, Link, Routing, identifier},
    model::{Snapshot, SourceReadError},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;

struct Channel {
    publishers: Vec<Value>,
    subscribers: Vec<Value>,
}

fn matches(binding: Address<'_>, literal: Option<&str>, link: &Link) -> bool {
    let Some(hint) = &link.transport else {
        return false;
    };
    match binding {
        Address::Setting(key) => key == hint.setting,
        Address::Host(host, _) => {
            host == hint.host
                && literal.is_none_or(|s| {
                    let port = Routing::parse(s).port;
                    port.is_none() || link.routing.port.is_none() || port == link.routing.port
                })
        }
    }
}

fn payload<'s>(text: &'s str, node: Node<'_>) -> Option<&'s str> {
    let node = flow::argument(node);
    let name = node
        .child_by_field_name("type")
        .or_else(|| node.child_by_field_name("constructor"))
        .or_else(|| node.child_by_field_name("function"))?;
    Some(syntax::terminal(part(text, name)))
}

pub(crate) fn discover(
    snapshot: &Snapshot,
    graph: &Graph,
    roots: &BTreeMap<String, String>,
) -> Result<Value, SourceReadError> {
    let mut contracts = BTreeMap::new();
    let mut limited = false;
    let mut definitions = 0;
    let schemas = scan(snapshot, None, |doc, text, root| {
        visit(root, |n| {
            if n.kind() != "message_name" || !identifier(part(text, n)) {
                return;
            }
            if definitions >= MAX_SITES {
                limited = true;
                return;
            }
            definitions += 1;
            contracts
                .entry(part(text, n).to_owned())
                .and_modify(|v| *v = None)
                .or_insert_with(|| Some(Endpoint::at(doc, n.start_byte())));
        });
    })?;
    let mut by_role = BTreeMap::<_, Vec<_>>::new();
    let mut unmapped = BTreeSet::new();
    for link in &graph.links {
        if link.transport.is_none() {
            continue;
        }
        if let Some(root) = roots.get(&link.from) {
            by_role.entry((&link.from, root)).or_default().push(link);
        } else {
            unmapped.insert(&link.from);
        }
    }
    let mut channels = BTreeMap::new();
    let mut gaps = vec![];
    let mut total = 0;
    let coverage = scan_matching(
        snapshot,
        false,
        |d| by_role.keys().any(|(_, root)| contains(root, d.path())),
        |doc, text, root| {
            let roles: Vec<_> = by_role
                .iter()
                .filter(|((_, dir), _)| contains(dir, doc.path()))
                .collect();
            let mut flow = Flow::default();
            visit(root, |node| {
                if total >= MAX_SITES {
                    limited = true;
                    return;
                }
                flow.record(text, node);
                let Some(call) = Invocation::new(text, node) else {
                    return;
                };
                let publisher = match super::normal(call.name).trim_end_matches("async") {
                    "publish" | "publishmessage" | "produce" | "sendmessage" | "writemessages"
                    | "enqueue" | "send" => true,
                    _ if syntax::subscription(text, &call) => false,
                    _ => return,
                };
                let mut args = call.args.iter().copied();
                let mut receiver = flow::receiver(&call).and_then(|r| flow.value(text, r, 0));
                if receiver.is_none()
                    && let Some(&first) = call.args.first()
                    && !syntax::keyword(first)
                    && let Some(value) = flow.value(text, first, 0)
                    && value.source.is_some()
                    && call.args.len() >= 2
                {
                    receiver = Some(value);
                    args.next();
                }
                // Bind by argument name first. A payload or group keyword
                // never supplies a positional topic, even when it comes first.
                const TOPICS: &[&str] = &["topic", "channel", "queue"];
                let named = args.clone().find_map(|n| flow::named(text, n, TOPICS));
                let first = args.clone().next().filter(|n| !syntax::keyword(*n));
                let topic = named
                    .or_else(|| first.and_then(|n| flow::field(text, n, TOPICS)))
                    .or_else(|| {
                        first
                            .filter(|_| !publisher || args.len() >= 2)
                            .map(flow::argument)
                    });
                let Some(topic) = topic else {
                    return;
                };
                let name = flow
                    .value(text, topic, 0)
                    .and_then(|v| v.literal)
                    .filter(|s| identifier(s));
                let Some(value) = receiver else {
                    if !matches!(call.name, "send" | "listen") && gaps.len() < 64 {
                        gaps.push(json!({"reason":"unknown_broker","site":Endpoint::at(doc,call.name_range(text).start)}));
                    }
                    return;
                };
                let Some((origin, byte)) = value.source else {
                    return;
                };
                let mut group = value.group;
                let mut contract = None;
                for (index, arg) in args.enumerate() {
                    if flow::argument(arg) == topic {
                        continue;
                    }
                    if publisher {
                        if let Some(name) = payload(text, arg) {
                            contract = contracts.get(name).and_then(Option::as_ref);
                        }
                    } else {
                        let group_node = flow::named(text, arg, flow::GROUPS)
                            .or_else(|| flow::field(text, arg, flow::GROUPS))
                            .or_else(|| {
                                (index == 1
                                    && named.is_none()
                                    && call.args.len() >= 3
                                    && !syntax::keyword(arg))
                                .then_some(flow::argument(arg))
                            });
                        if let Some(v) = group_node
                            .and_then(|n| syntax::literal(text, n).map(|v| (v, n.start_byte())))
                        {
                            group = Some(v);
                        }
                    }
                }
                let site = Endpoint::at(doc, call.name_range(text).start);
                for &((role, _), links) in &roles {
                    let mut candidates = links.iter().filter(|l| matches(origin, value.literal, l));
                    let Some(link) = candidates.next() else {
                        continue;
                    };
                    let reason = if name.is_none() {
                        Some("dynamic_topic")
                    } else if candidates.any(|c| c.to != link.to) {
                        Some("ambiguous_broker")
                    } else {
                        None
                    };
                    if let Some(reason) = reason {
                        if gaps.len() < 64 {
                            gaps.push(json!({"reason":reason,"site":site,"role":role}));
                        }
                        continue;
                    }
                    if total >= MAX_SITES {
                        limited = true;
                        break;
                    }
                    total += 1;
                    let channel = channels
                        .entry((&link.to, name.unwrap().to_string()))
                        .or_insert_with(|| Channel {
                            publishers: vec![],
                            subscribers: vec![],
                        });
                    let group = group.filter(|(s, _)| !publisher && identifier(s));
                    let item = json!({"role":role,"site":site,"topic_site":Endpoint::at(doc,topic.start_byte()),
                    "address":link.source,"binding":Endpoint::at(doc,byte),
                    "group":group.map(|g|g.0),"group_site":group.map(|g|Endpoint::at(doc,g.1)),"contract":contract});
                    if publisher {
                        channel.publishers.push(item);
                    } else {
                        channel.subscribers.push(item);
                    }
                }
            });
        },
    )?;
    let rows: Vec<_> = channels
        .into_iter()
        .map(|((broker, topic), c)| {
            json!({
                "broker":broker,"topic":topic,"publishers":c.publishers,"subscribers":c.subscribers,
                "declaration":graph.nodes[broker].source
            })
        })
        .collect();
    Ok(
        json!({"channels":rows,"gaps":gaps,"limited":limited,"coverage":coverage,"schemas":schemas,
        "unmapped":unmapped.len(),"roles":by_role.len()}),
    )
}
