//! Kubernetes manifests are considered together only within the selected folder.
use super::{
    Coverage, Error, Graph, Info, Input, Node as Entity, Provider, Reason, Relation, Scope, Site,
    address, coverage, identifier,
    yaml::{items, key, mapping, scalar, sequence_items},
};
use crate::{
    model::{Document, Snapshot},
    policy::is_kubernetes,
};
use std::collections::BTreeMap;
use tree_sitter::{Node, Parser};

pub(super) struct Kubernetes;

const FILE_LIMIT: Reason = Reason::new(
    "file_limit",
    "Folder exceeds 128 files",
    "Select a smaller manifest folder for one environment.",
);
const BYTE_LIMIT: Reason = Reason::new(
    "byte_limit",
    "Folder exceeds 4 MiB",
    "Reduce the combined size of the manifests in the selected folder.",
);
const RESOURCE: Reason = Reason::new(
    "unsupported_resource",
    "Unsupported Kubernetes resource",
    "Check the API version and kind. Use v1 Services or Pods, or supported apps/v1 workloads.",
);
const METADATA: Reason = Reason::new(
    "invalid_metadata",
    "Missing or ambiguous resource identity",
    "Check metadata.name and specify the namespace directly when using YAML merges.",
);
const LABELS: Reason = Reason::new(
    "invalid_labels",
    "Empty or unsupported labels or selector",
    "Check for direct, unique label keys and literal values.",
);
const INDIRECT: Reason = Reason::new(
    "indirect_value",
    "No literal environment value",
    "Check the container configuration. References to ConfigMaps and Secrets are not expanded.",
);
const ENV_FROM: Reason = Reason::new(
    "indirect_settings",
    "Kubernetes envFrom is not expanded",
    "Check the referenced configuration separately. Only literal environment entries can supply addresses.",
);
const ENVIRONMENT: Reason = Reason::new(
    "unsupported_environment",
    "Unsupported container or environment entry",
    "Use direct lists for containers, env and envFrom. Supply literal values in env for address matching.",
);
const NO_SELECTOR_MATCH: Reason = Reason::new(
    "unmatched_selector",
    "Selector has no matching workload",
    "Check all selector labels against Pods and workload templates in the same namespace and folder.",
);

impl Provider for Kubernetes {
    fn grouping(&self) -> Option<&'static str> {
        Some("Namespace")
    }
    fn info(&self) -> Info {
        Info {
            id: "kubernetes",
            label: "Kubernetes",
            scope_label: "Manifest folder",
            help: "Each folder is independent. Addresses reference Services by DNS name. A selector can match several Pods or workload templates in the same namespace. The map keeps every match. An omitted namespace means default. Templates and live cluster state are not evaluated.",
            empty: "No Kubernetes manifests in this capture. Look for YAML in k8s or kubernetes directories, or files named *.k8s.yaml.",
            relations: const {
                &[
                    Relation::new("selector", "Selectors", "Selects").with_implementations(),
                    Relation::new("address", "Addresses", "Address"),
                ]
            },
            configuration: false,
        }
    }

    fn scopes<'a>(&self, snapshot: &'a Snapshot) -> Vec<Scope<'a>> {
        let mut folders = BTreeMap::new();
        for doc in snapshot
            .documents()
            .iter()
            .filter(|doc| is_kubernetes(doc.path()))
        {
            let folder = doc
                .path()
                .rsplit_once('/')
                .map_or(".", |(parent, _)| parent);
            folders
                .entry(folder)
                .or_insert_with(Vec::new)
                .push(doc.as_ref());
        }
        folders
            .into_iter()
            .map(|(path, docs)| Scope::new(path, path, docs))
            .collect()
    }

    fn discover(&self, input: Input<'_>) -> Result<Graph, Error> {
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_yaml::LANGUAGE.into())
            .map_err(|_| Error::Data("YAML parser unavailable"))?;
        let mut model = Manifests {
            graph: input.graph(),
            ..Default::default()
        };
        let mut remaining = 4 * 1024 * 1024;
        for (index, &doc) in input.scope.documents.iter().enumerate() {
            let bytes = doc.captured().len();
            let skip = if index >= 128 {
                Some(FILE_LIMIT)
            } else if bytes > 1024 * 1024 {
                Some(coverage::FILE_SIZE)
            } else if bytes > remaining {
                Some(BYTE_LIMIT)
            } else {
                None
            };
            if let Some(reason) = skip {
                input.coverage.record(reason, doc, None);
                continue;
            }
            remaining -= bytes;
            let Some(text) = doc.captured().read_text(1024 * 1024)? else {
                input.coverage.record(coverage::ENCODING, doc, None);
                continue;
            };
            let tree = parser
                .parse(text.as_bytes(), None)
                .ok_or(Error::Data("YAML parsing failed"))?;
            if tree.root_node().has_error() {
                input.coverage.record(coverage::YAML, doc, None);
                continue;
            }
            for document in items(tree.root_node()) {
                // A trailing YAML separator can introduce an empty document.
                if items(document).is_empty() {
                    continue;
                }
                model.object(doc, &text, document, input.coverage)?;
            }
        }
        model.resolve(input.coverage)
    }
}

fn field<'a>(text: &str, node: Node<'a>, name: &str) -> Option<Node<'a>> {
    let pair = mapping(node)?
        .into_iter()
        .find(|&item| key(text, item) == Some(name))?;
    pair.child_by_field_name("value")
}

fn namespace<'a>(text: &'a str, metadata: Node<'_>) -> Option<&'a str> {
    let mut merged = false;
    for pair in mapping(metadata)? {
        match key(text, pair)? {
            "namespace" => return scalar(text, pair.child_by_field_name("value")?),
            "<<" => merged = true,
            _ => {}
        }
    }
    // A merge may set the namespace, but cannot override a direct declaration.
    (!merged).then_some("default")
}

fn sequence<'a>(
    text: &str,
    node: Node<'a>,
    name: &str,
    doc: &Document,
    coverage: &mut Coverage,
) -> Vec<Node<'a>> {
    let Some(value) = field(text, node, name) else {
        return vec![];
    };
    if let Some(entries) = sequence_items(value) {
        entries
    } else {
        coverage.record(ENVIRONMENT, doc, Some(value.start_position().row + 1));
        vec![]
    }
}

type Labels = BTreeMap<String, String>;

fn labels(text: &str, node: Node<'_>) -> Option<Labels> {
    let mut result = Labels::new();
    for item in mapping(node)? {
        let name = key(text, item)?;
        let value = scalar(text, item.child_by_field_name("value")?)?;
        if name == "<<" || result.insert(name.into(), value.into()).is_some() {
            return None;
        }
    }
    (!result.is_empty()).then_some(result)
}

struct LabelSet<'a> {
    doc: &'a Document,
    line: usize,
    namespace: String,
    id: String,
    labels: Labels,
}

struct Reference<'a> {
    routing: super::Routing,
    doc: &'a Document,
    line: usize,
    from: String,
    namespace: String,
    host: String,
    setting: String,
}

#[derive(Default)]
struct Manifests<'a> {
    graph: Graph,
    selectors: Vec<LabelSet<'a>>,
    pods: Vec<LabelSet<'a>>,
    addresses: Vec<Reference<'a>>,
}

impl<'a> Manifests<'a> {
    fn object(
        &mut self,
        doc: &'a Document,
        text: &str,
        node: Node<'_>,
        coverage: &mut Coverage,
    ) -> Result<(), Error> {
        let value = |name| field(text, node, name).and_then(|n| scalar(text, n));
        let kind = match (value("apiVersion"), value("kind")) {
            (Some("v1"), Some("Service")) => "Service",
            (Some("v1"), Some("Pod")) => "Pod",
            (Some("apps/v1"), Some("Deployment")) => "Deployment",
            (Some("apps/v1"), Some("StatefulSet")) => "StatefulSet",
            (Some("apps/v1"), Some("DaemonSet")) => "DaemonSet",
            (Some("apps/v1"), Some("ReplicaSet")) => "ReplicaSet",
            _ => {
                let site = field(text, node, "kind").unwrap_or(node);
                coverage.record(RESOURCE, doc, Some(site.start_position().row + 1));
                return Ok(());
            }
        };
        let Some(meta) = field(text, node, "metadata") else {
            coverage.record(METADATA, doc, Some(node.start_position().row + 1));
            return Ok(());
        };
        let name_node = field(text, meta, "name");
        let name = name_node
            .and_then(|n| scalar(text, n))
            .filter(|n| identifier(n));
        let namespace = namespace(text, meta).filter(|n| identifier(n));
        let (Some(name), Some(namespace), Some(site)) = (name, namespace, name_node) else {
            coverage.record(METADATA, doc, Some(meta.start_position().row + 1));
            return Ok(());
        };
        let id = format!("{namespace}/{kind}/{name}");
        let mut resource = Entity::new(kind, name, doc, site.start_position().row + 1);
        resource.context = Some(namespace.to_owned());
        if let Some(first) = self.graph.nodes.get(&id) {
            coverage.record_site(coverage::CONFLICT, &first.source);
            coverage.record_site(coverage::CONFLICT, &resource.source);
            return Err(Error::Data("Duplicate architecture identifier"));
        }
        self.graph.add_node(&id, resource).inspect_err(|_| {
            coverage.record(
                coverage::GRAPH_LIMIT,
                doc,
                Some(site.start_position().row + 1),
            );
        })?;
        let spec = field(text, node, "spec");
        let pod = match kind {
            "Service" => None,
            "Pod" => Some(node),
            _ => spec.and_then(|s| field(text, s, "template")),
        };
        let metadata = pod.and_then(|p| field(text, p, "metadata"));
        let set = if kind == "Service" {
            spec.and_then(|s| field(text, s, "selector"))
        } else {
            metadata.and_then(|m| field(text, m, "labels"))
        };
        if let Some(n) = set {
            if let Some(labels) = labels(text, n) {
                let target = LabelSet {
                    doc,
                    line: n.start_position().row + 1,
                    namespace: namespace.into(),
                    id: id.clone(),
                    labels,
                };
                if kind == "Service" {
                    self.selectors.push(target);
                } else {
                    self.pods.push(target);
                }
            } else {
                coverage.record(LABELS, doc, Some(n.start_position().row + 1));
            }
        }
        if let Some(spec) = pod.and_then(|p| field(text, p, "spec")) {
            for container in sequence(text, spec, "containers", doc, coverage) {
                for config in sequence(text, container, "envFrom", doc, coverage) {
                    coverage.record(ENV_FROM, doc, Some(config.start_position().row + 1));
                }
                for env in sequence(text, container, "env", doc, coverage) {
                    let setting = field(text, env, "name")
                        .and_then(|n| scalar(text, n))
                        .filter(|s| identifier(s));
                    let Some(value) = field(text, env, "value") else {
                        self.graph.unresolved += 1;
                        coverage.record(INDIRECT, doc, Some(env.start_position().row + 1));
                        continue;
                    };
                    let line = value.start_position().row + 1;
                    if let (Some(setting), Some(raw)) = (setting, scalar(text, value)) {
                        let Some(host) = address(raw).filter(|s| identifier(s)) else {
                            coverage.record(coverage::NON_ADDRESS, doc, Some(line));
                            continue;
                        };
                        if self.addresses.len() >= self.graph.limits.links {
                            coverage.record(coverage::GRAPH_LIMIT, doc, Some(line));
                            return Err(Error::Data("Too many configured addresses"));
                        }
                        self.addresses.push(Reference {
                            routing: super::Routing::parse(raw),
                            doc,
                            line,
                            from: id.clone(),
                            namespace: namespace.into(),
                            host: host.into(),
                            setting: setting.into(),
                        });
                    } else {
                        coverage.record(ENVIRONMENT, doc, Some(line));
                    }
                }
            }
        }
        Ok(())
    }

    fn resolve(mut self, coverage: &mut Coverage) -> Result<Graph, Error> {
        for selector in self.selectors {
            let mut matched = false;
            for pod in &self.pods {
                if selector.namespace == pod.namespace
                    && selector
                        .labels
                        .iter()
                        .all(|(k, v)| pod.labels.get(k) == Some(v))
                {
                    let edge = self
                        .graph
                        .connect(
                            &selector.id,
                            &pod.id,
                            "selector",
                            "Pod labels",
                            selector.doc,
                            selector.line,
                        )
                        .inspect_err(|_| {
                            coverage.record(
                                coverage::GRAPH_LIMIT,
                                selector.doc,
                                Some(selector.line),
                            )
                        })?;
                    edge.target = Some(Site::at(pod.doc, pod.line));
                    matched = true;
                }
            }
            if !matched {
                self.graph.unresolved += 1;
                coverage.record(NO_SELECTOR_MATCH, selector.doc, Some(selector.line));
            }
        }
        for reference in self.addresses {
            let parts: Vec<_> = reference.host.trim_end_matches('.').split('.').collect();
            let target = match parts.as_slice() {
                [name] => Some(format!("{}/Service/{name}", reference.namespace)),
                [name, ns] | [name, ns, "svc"] | [name, ns, "svc", "cluster", "local"] => {
                    Some(format!("{ns}/Service/{name}"))
                }
                _ => None,
            };
            let Some(to) = target.filter(|id| self.graph.nodes.contains_key(id)) else {
                self.graph.unresolved += 1;
                coverage.record(coverage::UNKNOWN, reference.doc, Some(reference.line));
                continue;
            };
            let edge = self
                .graph
                .connect(
                    &reference.from,
                    &to,
                    "address",
                    &reference.setting,
                    reference.doc,
                    reference.line,
                )
                .inspect_err(|_| {
                    coverage.record(coverage::GRAPH_LIMIT, reference.doc, Some(reference.line))
                })?;
            edge.address(reference.setting, reference.host, reference.routing);
        }
        self.graph.omissions = coverage.total();
        Ok(self.graph)
    }
}
