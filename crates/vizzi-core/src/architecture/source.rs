//! Discover HTTP relationships from direct source sites within one capture.
//! Roots are source-folder hypotheses. We never union these with a deployment.
use super::{
    Error, Evidence, Graph, Info, Input, Node, Operation, Provider, Reason, Relation, Scope, Site,
    Snapshot, implementation, programs,
};
use crate::{policy::is_manifest, service_map::operations::source};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Source;
const AMBIGUOUS: Reason = Reason::new(
    "ambiguous_receiver",
    "Several possible receiving folders",
    "Check the host, listener port and route. Multiple destinations are left out of the map.",
);
const PORTS: Reason = Reason::new(
    "http_ambiguous_port",
    "Several possible listener ports",
    "Check which port serves this route. A competing listener can prevent a unique loopback match.",
);
const MISSING: Reason = Reason::new(
    "no_source_route",
    "No matching local HTTP route",
    "Check the literal host, method and complete path. Loopback requests need a matching listener. External, dynamic and same-service requests do not create connections.",
);
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn parent(path: &str) -> &str {
    let (dir, _) = split(path);
    let (outer, name) = split(dir);
    if !outer.is_empty() && matches!(name, "src" | "lib" | "bin") {
        outer
    } else {
        dir
    }
}

#[derive(Default)]
struct Roots<'a> {
    projects: BTreeSet<&'a str>,
    entries: BTreeSet<&'a str>,
}
impl<'a> Roots<'a> {
    fn new(snapshot: &'a Snapshot) -> Self {
        let mut roots = Self::default();
        for doc in snapshot.documents() {
            if programs::support(doc.path()).is_some() {
                continue;
            }
            let (dir, name) = split(doc.path());
            if is_manifest(name) {
                roots.projects.insert(dir);
            } else if implementation::target(doc).is_some() {
                roots.entries.insert(parent(doc.path()));
            }
        }
        roots
    }
    fn root<'p>(&self, path: &'p str) -> Option<&'p str> {
        let folder = parent(path);
        let mut current = folder;
        // An entry point may live several packages below the service root.
        let mut entry = None;
        while !current.is_empty() {
            let (outer, _) = split(current);
            if self.projects.contains(current)
                || matches!(
                    split(outer).1,
                    "services" | "apps" | "packages" | "crates" | "cmd"
                )
            {
                return Some(current);
            }
            if self.entries.contains(current) {
                entry.get_or_insert(current);
            }
            current = outer;
        }
        // Do not split ordinary code folders within a single root application.
        entry.or_else(|| {
            (!folder.is_empty() && !self.projects.contains("") && !self.entries.contains(""))
                .then_some(folder)
        })
    }
}

impl Provider for Source {
    fn info(&self) -> Info {
        Info {
            id: "source",
            label: "HTTP in source",
            scope_label: "",
            configuration: false,
            help: "Possible HTTP calls between sibling service folders. A literal client URL must match a written route and the receiving folder name, or a loopback listener port. Tests, examples and tools are excluded. No traffic was observed.",
            empty: "No distinct service folders with supported source were found.",
            relations: const { &[Relation::new("http", "HTTP calls", "HTTP")] },
        }
    }
    fn scopes<'a>(&self, snapshot: &'a Snapshot) -> Vec<Scope<'a>> {
        let docs: Vec<_> = snapshot
            .documents()
            .iter()
            .map(AsRef::as_ref)
            .filter(|doc| source::eligible(doc) && programs::support(doc.path()).is_none())
            .collect();
        if docs.len() < 2 {
            return vec![];
        }
        vec![Scope::new("workspace", "Workspace HTTP search", docs)]
    }

    fn discover(&self, input: Input<'_>) -> Result<Graph, Error> {
        let roots = Roots::new(input.snapshot);
        let mut graph = input.graph();
        let search = source::scan(&input.scope.documents, input.coverage)?;
        let mut handlers = BTreeMap::<_, Vec<_>>::new();
        for handler in &search.handlers {
            if handler.ambiguous() {
                input.coverage.record_site(PORTS, &handler.site);
            }
            if let Some(root) = roots.root(&handler.site.path) {
                handlers
                    .entry(split(root).0)
                    .or_default()
                    .push((root, handler));
            }
        }
        for request in search.requests {
            let Some(from) = roots.root(&request.site.path) else {
                continue;
            };
            let local = matches!(request.host.as_str(), "localhost" | "127.0.0.1");
            let mut matches = handlers
                .get(split(from).0)
                .into_iter()
                .flatten()
                .filter(|(to, handler)| {
                    (local
                        || (!request.host.contains('.')
                            && split(to).1.eq_ignore_ascii_case(&request.host)))
                        && handler.accepts(&request, local)
                })
                .collect::<Vec<_>>();
            let Some(&&(to, _)) = matches.first() else {
                input.coverage.record_site(MISSING, &request.site);
                graph.unresolved += 1;
                continue;
            };
            if matches.iter().any(|(role, _)| *role != to) {
                input.coverage.record_site(AMBIGUOUS, &request.site);
                graph.unresolved += 1;
                continue;
            }
            // A local handler must be considered when checking uniqueness,
            // but a call within one root never supplies a service link.
            if from == to {
                continue;
            }
            // An uncertain listener competes for the destination, but
            // cannot establish a connection on its own.
            matches.retain(|(_, handler)| !handler.ambiguous());
            if matches.is_empty() {
                input.coverage.record_site(MISSING, &request.site);
                graph.unresolved += 1;
                continue;
            }
            for &(_, handler) in matches {
                let document = |site: &Site| {
                    input
                        .snapshot
                        .file_by_path(&site.path)
                        .expect("captured source site")
                        .as_ref()
                };
                for (role, site) in [(from, &request.site), (to, &handler.site)] {
                    if !graph.nodes.contains_key(role) {
                        let mut node =
                            Node::new("HTTP participant", split(role).1, document(site), site.line);
                        node.root = Some(role.into());
                        node.root_reason = Some("Folder containing HTTP evidence");
                        graph.add_node(role, node)?;
                    }
                }
                let link = graph.connect(
                    from,
                    to,
                    "http",
                    &handler.operation,
                    document(&request.site),
                    request.site.line,
                )?;
                link.target = Some(handler.site.site.clone());
                link.operation = Some(Operation {
                    client: request.site.clone(),
                    server: handler.site.clone(),
                });
                if let Some(origin) = &request.binding {
                    link.evidence.push(Evidence {
                        label: "Client address",
                        site: origin.site.clone(),
                    });
                }
                for item in &handler.evidence {
                    let label = match item.kind {
                        "prefix" => "Route prefix",
                        "listener_port" => "Listener port",
                        _ => continue,
                    };
                    link.evidence.push(Evidence {
                        label,
                        site: item.site.site.clone(),
                    });
                }
            }
        }
        let mut callers = BTreeSet::new();
        let mut receivers = BTreeSet::new();
        for link in &graph.links {
            callers.insert(&link.from);
            receivers.insert(&link.to);
        }
        let mut labels = BTreeMap::new();
        for node in graph.nodes.values() {
            *labels.entry(node.label.clone()).or_insert(0) += 1;
        }
        for (id, node) in &mut graph.nodes {
            node.kind = match (callers.contains(id), receivers.contains(id)) {
                (true, true) => "HTTP caller and handler",
                (true, false) => "HTTP caller",
                _ => "HTTP handler",
            };
            if labels[&node.label] > 1 {
                let parent = split(id).0;
                node.context = Some(if parent.is_empty() { "." } else { parent }.to_owned());
            }
        }
        graph.omissions = input.coverage.total();
        Ok(graph)
    }
}
