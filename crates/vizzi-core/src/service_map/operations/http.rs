//! Literal HTTP constraints. Unresolved expressions never shorten the path being matched.
use super::{
    Backend, Bindings, Document, Endpoint, Hit, Invocation, MAX_SITES, Peer, Sites,
    flow::{self, Address, Flow, HttpValue},
    part, syntax,
};
use crate::architecture::Routing;
use std::collections::BTreeMap;
use tree_sitter::Node;

#[derive(Ord, PartialOrd, Eq, PartialEq)]
struct Receiver {
    spelling: String,
    binding: Option<usize>,
}

impl Receiver {
    fn new<T>(name: &str, locals: &flow::Locals<'_, T>) -> Self {
        Self {
            spelling: name.into(),
            binding: locals.position(name),
        }
    }
}

struct Mount {
    app: Receiver,
    prefix: String,
    site: Endpoint,
}

#[derive(Default)]
pub(super) struct Routes {
    ports: BTreeMap<Receiver, Vec<(u16, Endpoint)>>,
    mounts: BTreeMap<Receiver, Vec<Mount>>,
    dynamic_mounts: BTreeMap<Receiver, Endpoint>,
    rewrites: Vec<Rewrite>,
    count: usize,
    truncated: bool,
    pub(super) routing_limited: bool,
}

pub(super) struct Rewrite {
    before: String,
    after: String,
    pub site: Endpoint,
    target: Option<(String, Option<u16>)>,
}
impl Rewrite {
    pub fn target_port(&self) -> Option<u16> {
        self.target.as_ref()?.1
    }
    pub fn allows(&self, backend: Option<&Backend>) -> bool {
        let Some((host, port)) = &self.target else {
            return true;
        };
        backend.is_some_and(|b| {
            b.host == *host && (port.is_none() || b.port.is_none() || b.port == *port)
        })
    }
}

fn route_key<T>(text: &str, call: &Invocation<'_, '_>, locals: &flow::Locals<'_, T>) -> Receiver {
    let name = flow::receiver(call)
        .filter(|n| n.byte_range().len() <= 256)
        .map(|n| part(text, n))
        .unwrap_or("");
    Receiver::new(name, locals)
}

fn path(text: &str, n: Node<'_>) -> Option<String> {
    let raw = syntax::literal(text, flow::argument(n))?;
    syntax::http("", raw)?;
    Some(raw.to_owned())
}

// Receiver spelling alone cannot distinguish a server from an HTTP client.
// A path followed only by request options also supplies no handler.
fn client_call(text: &str, call: &Invocation<'_, '_>, locals: &Flow<'_>) -> bool {
    if syntax::verb(call.name).is_none() {
        return false;
    }
    let kind = |node| locals.value(text, node, 0).and_then(|value| value.http);
    if flow::receiver(call).and_then(kind) == Some(HttpValue::Client) {
        return true;
    }
    !call.decorated()
        && call.args.len() > 1
        && call.args[1..]
            .iter()
            .all(|&arg| syntax::keyword(arg) || kind(arg) == Some(HttpValue::Options))
}

impl Routes {
    pub fn needs(&self, backend: &Backend) -> bool {
        self.rewrites.iter().any(|r| r.allows(Some(backend)))
    }
    pub fn missing<'a>(&'a self, backends: &'a [&Backend]) -> impl Iterator<Item = &'a Endpoint> {
        self.rewrites
            .iter()
            .filter(|rule| rule.target.is_some() && !backends.iter().any(|b| rule.allows(Some(b))))
            .map(|r| &r.site)
    }
    pub fn extend(&mut self, other: Self, limited: &mut bool) {
        let remaining = MAX_SITES - self.rewrites.len();
        *limited |= other.truncated || other.rewrites.len() > remaining || other.routing_limited;
        self.rewrites
            .extend(other.rewrites.into_iter().take(remaining));
    }
    fn admit(&mut self) -> bool {
        if self.count >= MAX_SITES {
            self.routing_limited = true;
            return false;
        }
        self.count += 1;
        true
    }

    pub fn observe(
        &mut self,
        doc: &Document,
        text: &str,
        call: &Invocation<'_, '_>,
        locals: &flow::Locals<'_, ()>,
    ) {
        if self.routing_limited {
            return;
        }
        let Some(&arg) = call.args.first() else {
            return;
        };
        let site = || Endpoint::at(doc, call.name_range(text).start);
        match call.name {
            "listen" | "Listen" | "bind" | "Bind" => {
                let raw = syntax::literal(text, arg).unwrap_or_else(|| part(text, arg));
                let port = raw.rsplit(':').next().and_then(|n| n.parse::<u16>().ok());
                let Some(port) = port.filter(|p| *p > 0) else {
                    return;
                };
                if !self.admit() {
                    return;
                }
                self.ports
                    .entry(route_key(text, call, locals))
                    .or_default()
                    .push((port, site()));
            }
            "use" | "mount" | "nest" | "Mount" => {
                let Some(router) = call.args.get(1).filter(|n| syntax::identifier(**n)) else {
                    return;
                };
                if !self.admit() {
                    return;
                }
                let key = Receiver::new(part(text, *router), locals);
                let Some(prefix) = path(text, arg) else {
                    self.dynamic_mounts.insert(key, site());
                    return;
                };
                self.mounts.entry(key).or_default().push(Mount {
                    app: route_key(text, call, locals),
                    prefix,
                    site: site(),
                });
            }
            "rewritePrefix" | "RewritePrefix" | "rewrite_prefix" | "replacePrefix"
            | "ReplacePrefix" => {
                let Some(before) = path(text, arg) else {
                    return;
                };
                let Some(after) = call.args.get(1).and_then(|n| path(text, *n)) else {
                    return;
                };
                if !self.admit() {
                    return;
                }
                self.rewrites.push(Rewrite {
                    before,
                    after,
                    site: site(),
                    target: None,
                });
            }
            "createProxyMiddleware" => {
                let Some(raw) =
                    flow::field(text, arg, &["target"]).and_then(|n| syntax::literal(text, n))
                else {
                    return;
                };
                let Some(host) = crate::architecture::address(raw) else {
                    return;
                };
                let routing = Routing::parse(raw);
                if routing.invalid || !matches!(routing.base.as_str(), "" | "/") {
                    return;
                }
                let Some(rules) = flow::field(text, arg, &["pathRewrite"]) else {
                    return;
                };
                if !self.admit() {
                    return;
                }
                for (i, pair) in rules
                    .named_children(&mut rules.walk())
                    .filter(|n| !n.is_extra())
                    .enumerate()
                {
                    if i >= 32 || self.rewrites.len() >= MAX_SITES {
                        self.truncated = true;
                        break;
                    }
                    let Some(key) = pair
                        .child_by_field_name("key")
                        .and_then(|n| syntax::literal(text, n))
                    else {
                        continue;
                    };
                    let Some(before) = key
                        .strip_prefix('^')
                        .filter(|p| syntax::http("", p).is_some())
                    else {
                        continue;
                    };
                    let Some(after) = pair
                        .child_by_field_name("value")
                        .and_then(|n| path(text, n))
                    else {
                        continue;
                    };
                    self.rewrites.push(Rewrite {
                        before: before.into(),
                        after,
                        site: Endpoint::at(doc, pair.start_byte()),
                        target: Some((host.into(), routing.port)),
                    });
                }
            }
            _ => {}
        }
    }

    pub(super) fn serves(&self, text: &str, call: &Invocation<'_, '_>, locals: &Flow<'_>) -> bool {
        let key = route_key(text, call, locals);
        self.ports.contains_key(&key)
            || self.mounts.contains_key(&key)
            || self.dynamic_mounts.contains_key(&key)
    }

    pub fn handler(
        &self,
        sites: &mut Sites,
        doc: &Document,
        text: &str,
        call: &Invocation<'_, '_>,
        locals: &Flow<'_>,
    ) {
        if self.routing_limited || client_call(text, call, locals) {
            return;
        }
        let methods = syntax::method_routes(text, call);
        if !methods.is_empty() {
            let key = route_key(text, call, locals);
            for method in methods {
                if let Some(operation) = method.operation {
                    self.register(sites, &key, operation, Hit::new(doc, method.span.start));
                } else {
                    sites.gap("dynamic_route", Endpoint::at(doc, method.span.start));
                }
            }
            return;
        }
        let Some(operation) = syntax::route(text, call) else {
            if syntax::verb(call.name).is_some()
                && let Some(arg) = call.args.first()
                && arg.byte_range().len() <= 2048
                && (call.args.len() >= 2 || call.decorated())
                && (part(text, *arg).contains("'/")
                    || part(text, *arg).contains("\"/")
                    || part(text, *arg).contains("`/"))
            {
                sites.gap(
                    "dynamic_route",
                    Endpoint::at(doc, call.name_range(text).start),
                );
            }
            return;
        };
        self.register(
            sites,
            &route_key(text, call, locals),
            operation,
            Hit::new(doc, call.name_range(text).start),
        );
    }

    fn listener(&self, key: &Receiver, hit: &mut Hit) {
        if let Some(ports) = self.ports.get(key) {
            if let [(port, site)] = ports.as_slice() {
                hit.port = Some(*port);
                hit.prove("listener_port", site.clone());
            } else {
                hit.competing_ports = ports.iter().map(|(port, _)| *port).collect();
                hit.gaps.push("ambiguous_port");
            }
        }
    }

    fn register(&self, sites: &mut Sites, root: &Receiver, operation: String, mut hit: Hit) {
        const MAX_DEPTH: usize = 16;
        let (method, route) = operation.split_once(' ').unwrap();
        if route.split('/').any(syntax::parameter) {
            hit.prove("template", hit.site.clone());
        }
        // A router can be mounted more than once. Keep each chain separate
        // and apply the listener only at the outermost application.
        let mut pending = vec![(root, route.to_owned(), Vec::<&Mount>::new())];
        let mut remaining = MAX_SITES;
        while let Some((key, route, chain)) = pending.pop() {
            if sites.count >= MAX_SITES {
                sites.limited = true;
                break;
            }
            if let Some(site) = self.dynamic_mounts.get(key) {
                sites.gap("dynamic_prefix", site.clone());
                if !self.mounts.contains_key(key) {
                    continue;
                }
            }
            if let Some(mounts) = self.mounts.get(key) {
                for mount in mounts.iter().rev() {
                    if remaining == 0 || chain.len() >= MAX_DEPTH {
                        sites.limited = true;
                        break;
                    }
                    remaining -= 1;
                    let prefix = mount.prefix.trim_end_matches('/');
                    if prefix.len() + route.len() > 512
                        || mount.app == *root
                        || chain.iter().any(|prior| prior.app == mount.app)
                    {
                        sites.gap("dynamic_prefix", mount.site.clone());
                        continue;
                    }
                    let mut next = chain.clone();
                    next.push(mount);
                    pending.push((&mount.app, format!("{prefix}{route}"), next));
                }
                continue;
            }
            let mut handler = hit.clone();
            for mount in chain {
                handler.prove("prefix", mount.site.clone());
            }
            self.listener(key, &mut handler);
            sites.add_http(format!("{method} {route}"), handler);
        }
    }

    pub fn alternatives(&self, method: &str, path: &str) -> Vec<(String, Option<&Rewrite>)> {
        let mut options = vec![];
        for rule in &self.rewrites {
            let Rewrite { before, after, .. } = rule;
            let Some(tail) = path.strip_prefix(before.trim_end_matches('/')) else {
                continue;
            };
            if !(tail.is_empty() || tail.starts_with('/')) {
                continue;
            }
            let new = format!("{}{tail}", after.trim_end_matches('/'));
            if let Some(op) = syntax::http(method, if new.is_empty() { "/" } else { &new }) {
                options.push((op, Some(rule)));
            }
        }
        if options.is_empty() {
            options.push((format!("{method} {path}"), None));
        }
        options
    }
}

pub(super) fn compatible(op: &str, route: &str) -> bool {
    if op == route {
        return true;
    }
    let Some((method, path)) = op.split_once(' ') else {
        return false;
    };
    let Some((other, pattern)) = route.split_once(' ') else {
        return false;
    };
    if method != other {
        return false;
    }
    let mut segments = path.split('/');
    for expected in pattern.split('/') {
        let Some(segment) = segments.next() else {
            return false;
        };
        if expected != segment && !(syntax::parameter(expected) && !segment.is_empty()) {
            return false;
        }
    }
    segments.next().is_none()
}

pub(super) struct AddressParts<'a> {
    pub host: &'a str,
    pub port: Option<u16>,
    pub path: &'a str,
}

pub(super) fn literal_address(combined: &str) -> Result<Option<AddressParts<'_>>, &'static str> {
    let Some(authority) = combined
        .strip_prefix("http://")
        .or_else(|| combined.strip_prefix("https://"))
    else {
        return Ok(None);
    };
    let authority = authority.split(['?', '#']).next().unwrap_or_default();
    let (server, path) = authority.split_once('/').unwrap_or((authority, ""));
    let (name, port) = if let Some((name, port)) = server.split_once(':') {
        if !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err("invalid_port");
        }
        (
            name,
            Some(
                port.parse::<u16>()
                    .ok()
                    .filter(|p| *p > 0)
                    .ok_or("invalid_port")?,
            ),
        )
    } else {
        (server, None)
    };
    Ok(Some(AddressParts {
        host: name,
        port,
        path,
    }))
}

pub(super) fn request(
    doc: &Document,
    text: &str,
    call: &Invocation<'_, '_>,
    peer: &Peer<'_>,
    bindings: &Bindings<'_>,
    flow: &Flow<'_>,
) -> Result<Option<(String, Hit)>, &'static str> {
    let Some((method, url)) = syntax::request_url(text, call) else {
        return Ok(None);
    };
    let (base, suffix) = syntax::url_parts(text, url).ok_or("dynamic_path")?;
    let mut hit = Hit::new(doc, call.name_range(text).start);
    let bound = flow.value(text, base, 0);
    let raw = syntax::literal(text, base).or_else(|| bound.and_then(|v| v.literal));
    let (path, port) = if let Some(raw) = raw {
        let combined = format!("{raw}{suffix}");
        let Some(AddressParts {
            host: name,
            port,
            path,
        }) = literal_address(&combined)?
        else {
            return Ok(None);
        };
        if name != peer.host {
            return Ok(None);
        }
        if port.is_some() && peer.routing.port.is_some() && peer.routing.port != port {
            return Err("port_mismatch");
        }
        if port.is_some() {
            hit.prove("request_port", hit.site.clone());
        }
        (format!("/{path}"), port.or(peer.routing.port))
    } else {
        let line = match bound.and_then(|v| v.source) {
            Some((Address::Setting(s), byte)) if s == peer.setting => {
                Some(Endpoint::at(doc, byte).line)
            }
            Some(_) => return Ok(None),
            None if flow.get(part(text, base)).is_some() => None,
            None if syntax::identifier(base) && part(text, base) != peer.setting => None,
            None => bindings.evidence(text, base, peer.setting),
        };
        let Some(line) = line else {
            return Ok(None);
        };
        hit.binding = Some(super::Site::at(doc, line));
        let Routing {
            base,
            port,
            path_ended,
            invalid,
        } = peer.routing;
        if *invalid {
            return Err("dynamic_base_path");
        }
        if !base.is_empty() {
            hit.prove("base_path", peer.config(&hit));
        }
        let suffix = if *path_ended {
            ""
        } else {
            suffix.split(['?', '#']).next().unwrap_or_default()
        };
        let path = format!("{base}{suffix}");
        (
            if path.is_empty() {
                "/".to_owned()
            } else {
                path
            },
            *port,
        )
    };
    if peer.routing.port.is_some() {
        hit.prove("configured_port", peer.config(&hit));
    }
    hit.port = port;
    let op = syntax::http(method, &path).ok_or("dynamic_path")?;
    Ok(Some((op, hit)))
}
