//! Site-specific RPC evidence. A known incompatible receiver always rules a call out.
use super::{
    Document, Endpoint, Hit, Invocation, Peer, Rpc,
    flow::{self, Address, Flow},
    normal, part, syntax,
};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;

pub(super) struct Method<'s> {
    pub byte: usize,
    receiver: Option<&'s str>,
    value: Option<flow::Value<'s>>,
    blocked: bool,
    owner: Option<String>,
    qualified: Option<String>,
    registration: Option<usize>,
}

fn owner(text: &str, n: Node<'_>) -> Option<String> {
    let parent = std::iter::successors(n.parent(), |p| p.parent())
        .take(8)
        .find(|p| {
            matches!(
                p.kind(),
                "class_definition"
                    | "class_specifier"
                    | "class_declaration"
                    | "class"
                    | "impl_item"
                    | "struct_specifier"
            )
        })?;
    let body = parent.child_by_field_name("body")?;
    let declared = parent.child_by_field_name("name");
    let start = declared.map_or(parent.start_byte(), |name| name.end_byte());
    let header = text.get(start..body.start_byte())?;
    if header.len() > 1024 {
        return None;
    }
    // Check inherited service markers before conventional implementation
    // names. For example MyServer can implement BankServicer.
    let tokens = header.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != ':');
    for token in tokens.chain(declared.map(|name| part(text, name))) {
        let token = token.trim_end_matches(':');
        let name = token
            .strip_suffix("::Service")
            .map(syntax::terminal)
            .or_else(|| {
                ["ImplBase", "Servicer", "Server", "Base"]
                    .iter()
                    .find_map(|end| token.strip_suffix(end))
            });
        if let Some(name) = name.filter(|n| !n.is_empty()) {
            return Some(normal(name.trim_end_matches("Grpc")));
        }
    }
    declared.map(|name| normal(part(text, name)))
}

// A qualifier can be an import alias. Narrow only when it actually names
// one of the captured protobuf services.
fn qualified(raw: &str, service: &str) -> Option<String> {
    let raw = raw.replace("::", ".");
    let mut parts = raw.split('.').collect::<Vec<_>>();
    while let Some(segment) = parts.pop() {
        if normal(segment).starts_with(service)
            || normal(segment).starts_with(&format!("new{service}"))
        {
            parts.push(service);
            return Some(normal(&parts.join(".")));
        }
    }
    None
}

impl<'s> Method<'s> {
    pub fn client(text: &'s str, call: &Invocation<'_, '_>, flow: &Flow<'s>) -> Option<Self> {
        let receiver = flow::receiver(call)?;
        let spelling = part(text, receiver);
        if spelling.len() > 512 {
            return None;
        }
        let value = flow.value(text, receiver, 0);
        let blocked = flow.get(spelling).is_some() && value.is_none();
        Some(Self {
            byte: call.name_range(text).start,
            receiver: Some(spelling),
            value,
            blocked,
            owner: None,
            qualified: None,
            registration: None,
        })
    }
    pub fn server(text: &str, node: Node<'_>) -> Self {
        let mut registration = None;
        let mut service = owner(text, node);
        let mut qualified_name = None;
        if matches!(node.kind(), "pair" | "method_definition")
            && let Some(parent) = node
                .parent()
                .and_then(|n| n.parent())
                .and_then(|n| n.parent())
            && let Some(call) = Invocation::new(text, parent)
            && call.name == "addService"
            && let Some(arg) = call.args.first()
        {
            let ty = part(text, *arg).trim_end_matches(".service");
            qualified_name = Some(normal(ty));
            service = Some(normal(syntax::terminal(ty)));
            registration = Some(call.name_range(text).start);
        }
        Self {
            byte: node.start_byte(),
            receiver: None,
            value: None,
            blocked: false,
            owner: service,
            qualified: qualified_name,
            registration,
        }
    }
}

#[derive(Default)]
pub(super) struct Markers<'s> {
    words: BTreeSet<String>,
    registered: BTreeMap<String, Vec<usize>>,
    clients: BTreeMap<String, BTreeSet<String>>,
    fields: BTreeMap<&'s str, Option<flow::Value<'s>>>,
}
impl<'s> Markers<'s> {
    pub fn observe(
        &mut self,
        text: &'s str,
        node: Node<'_>,
        call: Option<&Invocation<'_, '_>>,
        flow: &Flow<'s>,
    ) {
        if matches!(
            node.kind(),
            "assignment" | "assignment_statement" | "assignment_expression"
        ) && let Some(left) = node.child_by_field_name("left")
            && let field = part(text, left)
            && field.contains('.')
            && crate::architecture::identifier(field)
            && let Some(Some(value)) = flow.get(field)
            && value.constructor.is_some()
        {
            self.fields
                .entry(syntax::terminal(field))
                .and_modify(|v| *v = None)
                .or_insert(Some(*value));
        }
        if syntax::identifier(node) && node.byte_range().len() <= 256 {
            let name = part(text, node);
            self.words.insert(normal(name));
            if let Some(Some(value)) = flow.get(name)
                && let Some((ctor, _)) = value.constructor
                && let Some(service) = flow::service_name(ctor)
            {
                self.clients
                    .entry(normal(service))
                    .or_default()
                    .insert(name.into());
            }
        }
        if let Some((owner, member)) = syntax::qualified_marker(text, node) {
            self.words.insert(format!("{}::{member}", normal(owner)));
        }
        let Some(call) = call else {
            return;
        };
        let name = normal(call.name);
        let service = name
            .strip_prefix("register")
            .and_then(|s| s.strip_suffix("server"))
            .or_else(|| {
                name.strip_prefix("add")
                    .and_then(|s| s.strip_suffix("servicertoserver"))
            });
        if let Some(service) = service.filter(|s| !s.is_empty()) {
            self.registered
                .entry(service.to_string())
                .or_default()
                .push(call.name_range(text).start);
        }
    }

    fn supports(&self, s: &str, client: bool) -> bool {
        if client {
            [
                "client",
                "stub",
                "blockingstub",
                "grpc",
                "::Stub",
                "::NewStub",
            ]
            .iter()
            .any(|tail| self.words.contains(&format!("{s}{tail}")))
                || self.words.contains(&format!("new{s}client"))
        } else {
            self.words.contains(s)
                || self.words.contains(&format!("{s}::Service"))
                || self.registered.contains_key(s)
                || self.words.contains(&format!("unimplemented{s}server"))
                || ["server", "servicer", "base", "implbase"]
                    .iter()
                    .any(|tail| self.words.contains(&format!("{s}{tail}")))
        }
    }

    pub fn resolve(
        &self,
        doc: &Document,
        rpc: &Rpc,
        method: &Method<'_>,
        peer: Option<&Peer<'_>>,
        setting_line: Option<usize>,
        names: &BTreeSet<String>,
    ) -> Option<Hit> {
        let service = &rpc.service;
        let compatible = |mut qualifier: Option<&str>| {
            while let Some(name) = qualifier {
                if names.contains(name) {
                    return name == rpc.qualified;
                }
                qualifier = name.split_once('.').map(|(_, rest)| rest);
            }
            true
        };
        let mut hit = Hit::new(doc, method.byte);
        if let Some(peer) = peer {
            if method.blocked {
                return None;
            }
            let mut value = method.value.unwrap_or_default();
            if let Some(field) = value.field
                && value.constructor.is_none()
            {
                if value.conditional {
                    hit.gaps.push("conditional_receiver");
                }
                if let Some(candidates) = self.fields.get(field) {
                    value = (*candidates)?;
                    hit.gaps.push("field_receiver");
                }
            }
            if let Some((ctor, byte)) = value.constructor {
                if normal(flow::service_name(ctor)?) != *service
                    || !compatible(qualified(ctor, service).as_deref())
                {
                    return None;
                }
                hit.prove("construction", Endpoint::at(doc, byte));
            } else {
                if !self.supports(service, true) {
                    return None;
                }
                let receiver = method.receiver?;
                if let Some(names) = self.clients.get(service) {
                    if !names.contains(syntax::terminal(receiver)) {
                        return None;
                    }
                } else if !normal(receiver).contains(service) && !receiver.contains('.') {
                    return None;
                }
                hit.gaps.push("unverified_receiver");
            }
            if let Some(channel) = value.channel {
                hit.prove("channel", Endpoint::at(doc, channel));
            }
            let binding = match value.source {
                Some((Address::Setting(name), byte)) if name == peer.setting => {
                    Some(Endpoint::at(doc, byte).line)
                }
                Some((Address::Host(name, _), byte)) if name == peer.host => {
                    if let Some(raw) = value.literal
                        && let Some(port) = crate::architecture::Routing::parse(raw).port
                        && peer.routing.port.is_some_and(|p| p != port)
                    {
                        return None;
                    }
                    hit.prove("literal_target", Endpoint::at(doc, byte));
                    None
                }
                Some(_) => return None,
                None => {
                    hit.gaps.push("unverified_target");
                    Some(setting_line?)
                }
            };
            hit.binding = binding.map(|n| super::Site::at(doc, n));
        } else {
            if !compatible(method.qualified.as_deref()) {
                return None;
            }
            if let Some(ty) = &method.owner {
                if ty != service {
                    return None;
                }
            } else if !self.supports(service, false) {
                return None;
            }
            let registration =
                method
                    .registration
                    .or_else(|| match self.registered.get(service)?.as_slice() {
                        [only] => Some(*only),
                        _ => None,
                    });
            if let Some(byte) = registration {
                hit.prove("registration", Endpoint::at(doc, byte));
                if method.registration.is_none() {
                    hit.gaps.push("registration_target_unverified");
                }
            } else {
                hit.gaps.push("registration_missing");
            }
        }
        Some(hit)
    }
}
