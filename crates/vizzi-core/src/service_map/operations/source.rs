//! Read each admitted document once for both sides of a possible HTTP call.
//! Share URL, lexical binding, route and mount rules with configured searches.
use super::{
    Document, Endpoint, Invocation, MAX_FILE_BYTES, MAX_SITES, Sites, flow, http, part, syntax,
    visit,
};
use crate::architecture::{Coverage, Error, Reason};
use tree_sitter::Parser;

const FILES: usize = 1024;
const BYTES: usize = 16 * 1024 * 1024;
const LIMIT: Reason = Reason::new(
    "http_limit",
    "Source search limited",
    "Narrow the capture. HTTP discovery admits 1,024 files and 16 MiB, up to 256 KiB per file and 512 sites per side.",
);
const ROUTE: Reason = Reason::new(
    "http_dynamic_route",
    "Unsupported HTTP route",
    "Inspect the registration for a dynamic or unsupported route pattern.",
);
const PREFIX: Reason = Reason::new(
    "http_dynamic_prefix",
    "Unresolved router mount",
    "Check the prefix and mounting application. A route needs a complete path without cycles.",
);
const PARTIAL: Reason = Reason::new(
    "http_syntax",
    "Incomplete source syntax",
    "Some expressions or routes may be missing. Inspect this file in Browse.",
);
const SKIPPED: Reason = Reason::new(
    "http_skipped",
    "Source unavailable for HTTP discovery",
    "Check the file's encoding or language support.",
);

pub(crate) struct Request {
    pub site: Endpoint,
    pub binding: Option<Endpoint>,
    pub host: String,
    pub port: Option<u16>,
    default_port: u16,
    pub operation: String,
}
pub(crate) struct Handler {
    pub site: Endpoint,
    pub operation: String,
    ports: Vec<u16>,
    pub evidence: Vec<super::Evidence>,
}
impl Handler {
    pub fn ambiguous(&self) -> bool {
        self.ports.len() > 1
    }
    pub fn accepts(&self, request: &Request, loopback: bool) -> bool {
        if loopback && (request.port.is_none() || self.ports.is_empty()) {
            return false;
        }
        let port = request.port.unwrap_or(request.default_port);
        (self.ports.is_empty() || self.ports.contains(&port))
            && http::compatible(&request.operation, &self.operation)
    }
}
#[derive(Default)]
pub(crate) struct Search {
    pub requests: Vec<Request>,
    pub handlers: Vec<Handler>,
}

// Without a deployment binding a generic get() on a dictionary is too weak.
fn http_client(text: &str, call: &Invocation<'_, '_>) -> bool {
    if call.name == "fetch" {
        return flow::receiver(call)
            .is_none_or(|r| matches!(part(text, r), "window" | "globalThis" | "self"));
    }
    if matches!(call.name, "NewRequest" | "NewRequestWithContext") || call.name.starts_with("http_")
    {
        return true;
    }
    let Some(receiver) = flow::receiver(call).filter(|n| n.byte_range().len() <= 256) else {
        return false;
    };
    let name = syntax::terminal(part(text, receiver)).to_ascii_lowercase();
    matches!(
        name.as_str(),
        "http"
            | "https"
            | "requests"
            | "request"
            | "session"
            | "axios"
            | "reqwest"
            | "httpx"
            | "rest"
            | "client"
            | "got"
    ) || name.ends_with("client")
}
fn http_handler(text: &str, call: &Invocation<'_, '_>) -> bool {
    if matches!(
        call.name,
        "HandleFunc" | "Handle" | "register_route" | "route" | "Route" | "add_route"
    ) || call.decorated()
    {
        return true;
    }
    if syntax::verb(call.name).is_none() {
        return false;
    }
    let Some(receiver) = flow::receiver(call).filter(|r| r.byte_range().len() <= 256) else {
        return false;
    };
    let name = syntax::terminal(part(text, receiver)).to_ascii_lowercase();
    matches!(
        name.as_str(),
        "app" | "api" | "server" | "routes" | "router" | "mux" | "http" | "web" | "fastify"
    ) || name.ends_with("router")
        || name.ends_with("app")
}

fn request(
    doc: &Document,
    text: &str,
    call: &Invocation<'_, '_>,
    locals: &flow::Flow<'_>,
) -> Option<Request> {
    let (method, url) = syntax::request_url(text, call)?;
    if !http_client(text, call) {
        return None;
    }
    let (base, suffix) = syntax::url_parts(text, url)?;
    let value = locals.value(text, base, 0)?;
    if value.conditional {
        return None;
    }
    let raw = format!("{}{suffix}", value.literal?);
    let address = http::literal_address(&raw).ok()??;
    let host = address.host;
    if host.len() > 253
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    {
        return None;
    }
    Some(Request {
        site: Endpoint::at(doc, call.name_range(text).start),
        binding: value
            .source
            .and_then(|(_, byte)| (byte != base.start_byte()).then(|| Endpoint::at(doc, byte))),
        host: host.to_ascii_lowercase(),
        port: address.port,
        default_port: if raw.starts_with("https://") { 443 } else { 80 },
        operation: syntax::http(method, &format!("/{}", address.path))?,
    })
}

pub(crate) fn eligible(doc: &Document) -> bool {
    !super::generated_path(doc.path()) && crate::dependency_matrix::source_grammar(doc).is_some()
}

// When the capture exceeds the scan budget, spend it first on files
// with plausible client or registration calls in the existing analysis.
// This ordering is only a hint. Every reported link still needs both sites.
fn priority(doc: &Document) -> bool {
    doc.analyses()
        .iter()
        .filter_map(|a| a.calls.as_ref())
        .flat_map(|calls| &calls.sites)
        .take(256)
        .filter_map(|site| site.name.as_deref())
        .any(|name| {
            syntax::verb(name).is_some()
                || matches!(
                    name,
                    "fetch"
                        | "request"
                        | "Request"
                        | "NewRequest"
                        | "NewRequestWithContext"
                        | "route"
                        | "Route"
                        | "Handle"
                        | "HandleFunc"
                        | "register_route"
                        | "add_route"
                )
        })
}

pub(crate) fn scan(docs: &[&Document], coverage: &mut Coverage) -> Result<Search, Error> {
    let mut parser = Parser::new();
    let mut bytes = BYTES;
    let mut search = Search::default();
    let mut servers = Sites::default();
    let mut routes_to_check = vec![];
    let mut ordered = docs.to_vec();
    if docs.len() > FILES || docs.iter().map(|d| d.captured().len()).sum::<usize>() > BYTES {
        ordered.sort_by_cached_key(|doc| !priority(doc));
    }
    for (index, doc) in ordered.into_iter().enumerate() {
        let size = doc.captured().len();
        if index >= FILES || size > MAX_FILE_BYTES || size > bytes {
            coverage.record(LIMIT, doc, None);
            continue;
        }
        bytes -= size;
        let Some(text) = doc.captured().read_text(MAX_FILE_BYTES)? else {
            coverage.record(SKIPPED, doc, None);
            continue;
        };
        if super::generated_header(&text) {
            continue;
        }
        // A lexical prefilter can skip parsing, never establish a match.
        // In particular a workspace with no literal HTTP clients does not
        // need a second parse of all potential server files.
        let client_file = text.contains("http://") || text.contains("https://");
        if client_file {
            let Some(tree) = parse(&mut parser, doc, &text, coverage) else {
                continue;
            };
            if tree.root_node().has_error() {
                coverage.record(PARTIAL, doc, None);
            }
            let mut locals = flow::Flow::default();
            let mut limited = false;
            visit(tree.root_node(), |node| {
                locals.record(&text, node);
                if let Some(call) = Invocation::new(&text, node)
                    && let Some(request) = request(doc, &text, &call, &locals)
                {
                    if search.requests.len() < MAX_SITES {
                        search.requests.push(request)
                    } else {
                        limited = true
                    }
                }
            });
            if limited {
                coverage.record(LIMIT, doc, None)
            }
        }
        if [
            "\"/",
            "'/",
            "`/",
            "GET /",
            "POST /",
            "PUT /",
            "PATCH /",
            "DELETE /",
            "HEAD /",
            "OPTIONS /",
        ]
        .iter()
        .any(|s| text.contains(s))
        {
            routes_to_check.push((doc, text, client_file));
        }
    }
    if search.requests.is_empty() {
        return Ok(search);
    }
    for (doc, text, client_file) in routes_to_check {
        let Some(tree) = parse(&mut parser, doc, &text, coverage) else {
            continue;
        };
        let root = tree.root_node();
        if !client_file && root.has_error() {
            coverage.record(PARTIAL, doc, None);
        }
        let mut routes = http::Routes::default();
        let mut bindings = flow::Locals::<()>::default();
        visit(root, |node| {
            bindings.observe(&text, node, |_, _| None, |_| None);
            if let Some(call) = Invocation::new(&text, node) {
                routes.observe(doc, &text, &call, &bindings);
            }
        });
        if routes.routing_limited {
            coverage.record(LIMIT, doc, None);
            continue;
        }
        let mut locals = flow::Flow::default();
        visit(root, |node| {
            locals.record(&text, node);
            if let Some(call) = Invocation::new(&text, node)
                && (http_handler(&text, &call) || routes.serves(&text, &call, &locals))
            {
                if servers.count < MAX_SITES {
                    routes.handler(&mut servers, doc, &text, &call, &locals);
                } else {
                    servers.limited = true;
                }
            }
        });
        let mut reported = std::collections::BTreeSet::new();
        for gap in servers.gaps.drain(..) {
            if reported.insert((gap.site.line, gap.site.column)) {
                let reason = if gap.kind == "dynamic_prefix" {
                    PREFIX
                } else {
                    ROUTE
                };
                coverage.record(reason, doc, Some(gap.site.line));
            }
        }
        if servers.limited {
            coverage.record(LIMIT, doc, None);
            servers.limited = false;
        }
    }
    for (operation, hits) in servers.http {
        for hit in hits {
            if hit.gaps.is_empty() || !hit.competing_ports.is_empty() {
                search.handlers.push(Handler {
                    operation: operation.clone(),
                    site: hit.site,
                    ports: hit.port.into_iter().chain(hit.competing_ports).collect(),
                    evidence: hit.evidence,
                });
            }
        }
    }
    Ok(search)
}

fn parse(
    parser: &mut Parser,
    doc: &Document,
    text: &str,
    coverage: &mut Coverage,
) -> Option<tree_sitter::Tree> {
    let Some(tree) = crate::dependency_matrix::source_grammar(doc)
        .and_then(|g| parser.set_language(&g).ok())
        .and_then(|()| parser.parse(text, None))
    else {
        coverage.record(SKIPPED, doc, None);
        return None;
    };
    Some(tree)
}
