//! Kubernetes manifests are considered together only within the selected folder.
use super::{
    Error, Graph, Info, Input, Lookup, Node as Entity, Provider, Relation, Scope, Site, address,
    identifier,
    yaml::{contents, items, key, mapping, scalar},
};
use crate::{
    model::{Document, Snapshot},
    policy::is_kubernetes,
};
use std::collections::BTreeMap;
use tree_sitter::{Node, Parser};

pub(super) struct Kubernetes;

impl Provider for Kubernetes {
    fn info(&self) -> Info {
        Info {
            id: "kubernetes",
            label: "Kubernetes",
            scope_label: "Manifest folder",
            help: "Each folder is independent. Addresses reference Services by DNS name. Selectors match every written label against Pods or workload templates in the same namespace. An omitted namespace means default. Templates, generated configuration and cluster state are not evaluated.",
            empty: "No Kubernetes manifests in this capture. Look for YAML in k8s or kubernetes directories, or files named *.k8s.yaml.",
            relations: const {
                &[
                    Relation::new("selector", "Selectors", "Selects"),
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
        let mut model = Manifests::default();
        let mut remaining = 4 * 1024 * 1024;
        for (index, &doc) in input.scope.documents.iter().enumerate() {
            let bytes = doc.captured().len();
            if index >= 128 || bytes > 1024 * 1024 || bytes > remaining {
                model.graph.omissions += 1;
                continue;
            }
            remaining -= bytes;
            let Some(text) = doc.captured().read_text(1024 * 1024)? else {
                model.graph.omissions += 1;
                continue;
            };
            let tree = parser
                .parse(text.as_bytes(), None)
                .ok_or(Error::Data("YAML parsing failed"))?;
            if tree.root_node().has_error() {
                model.graph.omissions += 1;
                continue;
            }
            for document in items(tree.root_node()) {
                model.object(doc, &text, document)?;
            }
        }
        model.resolve()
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

fn sequence<'a>(text: &str, node: Node<'a>, name: &str) -> Vec<Node<'a>> {
    let Some(list) = field(text, node, name).and_then(contents) else {
        return vec![];
    };
    if matches!(list.kind(), "block_sequence" | "flow_sequence") {
        items(list)
    } else {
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
    fn object(&mut self, doc: &'a Document, text: &str, node: Node<'_>) -> Result<(), Error> {
        let value = |name| field(text, node, name).and_then(|n| scalar(text, n));
        let kind = match (value("apiVersion"), value("kind")) {
            (Some("v1"), Some("Service")) => "Service",
            (Some("v1"), Some("Pod")) => "Pod",
            (Some("apps/v1"), Some("Deployment")) => "Deployment",
            (Some("apps/v1"), Some("StatefulSet")) => "StatefulSet",
            (Some("apps/v1"), Some("DaemonSet")) => "DaemonSet",
            (Some("apps/v1"), Some("ReplicaSet")) => "ReplicaSet",
            _ => {
                self.graph.omissions += 1;
                return Ok(());
            }
        };
        let Some(meta) = field(text, node, "metadata") else {
            self.graph.omissions += 1;
            return Ok(());
        };
        let name_node = field(text, meta, "name");
        let name = name_node
            .and_then(|n| scalar(text, n))
            .filter(|n| identifier(n));
        let namespace = namespace(text, meta).filter(|n| identifier(n));
        let (Some(name), Some(namespace), Some(site)) = (name, namespace, name_node) else {
            self.graph.omissions += 1;
            return Ok(());
        };
        let id = format!("{namespace}/{kind}/{name}");
        let mut resource = Entity::new(kind, name, doc, site.start_position().row + 1);
        resource.context = Some(namespace.to_owned());
        self.graph.add_node(&id, resource)?;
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
                self.graph.omissions += 1;
            }
        }
        if let Some(spec) = pod.and_then(|p| field(text, p, "spec")) {
            for container in sequence(text, spec, "containers") {
                for env in sequence(text, container, "env") {
                    let setting = field(text, env, "name")
                        .and_then(|n| scalar(text, n))
                        .filter(|s| identifier(s));
                    let Some(value) = field(text, env, "value") else {
                        self.graph.unresolved += 1;
                        self.graph.omissions += 1;
                        continue;
                    };
                    let host = scalar(text, value)
                        .and_then(address)
                        .filter(|s| identifier(s));
                    if let (Some(setting), Some(host)) = (setting, host) {
                        if self.addresses.len() >= 4096 {
                            return Err(Error::Data("Too many configured addresses"));
                        }
                        self.addresses.push(Reference {
                            doc,
                            line: value.start_position().row + 1,
                            from: id.clone(),
                            namespace: namespace.into(),
                            host: host.into(),
                            setting: setting.into(),
                        });
                    } else {
                        self.graph.omissions += 1;
                    }
                }
            }
        }
        Ok(())
    }

    fn resolve(mut self) -> Result<Graph, Error> {
        for selector in self.selectors {
            let mut matched = false;
            for pod in &self.pods {
                if selector.namespace == pod.namespace
                    && selector
                        .labels
                        .iter()
                        .all(|(k, v)| pod.labels.get(k) == Some(v))
                {
                    let edge = self.graph.connect(
                        &selector.id,
                        &pod.id,
                        "selector",
                        "Pod labels",
                        selector.doc,
                        selector.line,
                    )?;
                    edge.target = Some(Site::at(pod.doc, pod.line));
                    matched = true;
                }
            }
            if !matched {
                self.graph.unresolved += 1;
                self.graph.omissions += 1;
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
                self.graph.omissions += 1;
                continue;
            };
            let edge = self.graph.connect(
                &reference.from,
                &to,
                "address",
                &reference.setting,
                reference.doc,
                reference.line,
            )?;
            edge.lookup = Some(Lookup {
                host: reference.host,
                setting: reference.setting,
            });
        }
        Ok(self.graph)
    }
}
