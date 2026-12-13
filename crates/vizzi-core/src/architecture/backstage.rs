//! A local catalogue of explicit entities. Never follow Location URLs or substitutions.
use super::{
    Document, Error, Graph, Info, Input, Node, Provider, Reason, Relation, Scope, Site, Snapshot,
    coverage, identifier,
    yaml::{field, namespace, scalar, sequence_items, visit},
};
use crate::policy::is_catalogue;

pub(super) struct Backstage;
const INVALID: Reason = Reason::new(
    "catalogue_entity",
    "Unsupported catalogue entity",
    "Check apiVersion, kind, name and namespace. Locations and substitutions are not followed.",
);
const REFERENCE: Reason = Reason::new(
    "catalogue_reference",
    "Invalid entity reference",
    "Use a literal reference with a supported kind, namespace and name.",
);
const MISSING: Reason = Reason::new(
    "catalogue_missing",
    "Referenced entity is absent",
    "Check the kind and namespace in the captured catalogue descriptors.",
);

fn kind(raw: &str) -> Option<&'static str> {
    ["System", "Component", "API", "Group", "User", "Resource"]
        .into_iter()
        .find(|k| k.eq_ignore_ascii_case(raw))
}
struct RelationField {
    name: &'static str,
    relation: &'static str,
    kinds: &'static [&'static str],
    list: bool,
}
const FIELDS: &[RelationField] = &[
    RelationField {
        name: "owner",
        relation: "owner",
        kinds: &["Group", "User"],
        list: false,
    },
    RelationField {
        name: "system",
        relation: "system",
        kinds: &["System"],
        list: false,
    },
    RelationField {
        name: "providesApis",
        relation: "provides",
        kinds: &["API"],
        list: true,
    },
    RelationField {
        name: "consumesApis",
        relation: "consumes",
        kinds: &["API"],
        list: true,
    },
];
impl RelationField {
    fn destination(&self, raw: &str, ns: &str) -> Option<String> {
        let (kind, rest) = raw.split_once(':').unwrap_or((self.kinds[0], raw));
        let (namespace, name) = rest.split_once('/').unwrap_or((ns, rest));
        (self.kinds.iter().any(|k| k.eq_ignore_ascii_case(kind))
            && identifier(namespace)
            && identifier(name))
        .then(|| format!("{kind}:{namespace}/{name}").to_ascii_lowercase())
    }
}
struct Reference<'a> {
    from: String,
    to: String,
    doc: &'a Document,
    line: usize,
    field: &'static RelationField,
}
impl Provider for Backstage {
    fn grouping(&self) -> Option<&'static str> {
        Some("System")
    }
    fn info(&self) -> Info {
        Info {
            id: "backstage",
            label: "Backstage catalogue",
            scope_label: "Catalogue",
            configuration: false,
            relations: const {
                &[
                    Relation::new("system", "Membership", "Part of"),
                    Relation::new("owner", "Ownership", "Owned by"),
                    Relation::new("provides", "Provides API", "Provides"),
                    Relation::new("consumes", "Consumes API", "Consumes"),
                ]
            },
            help: "Declared systems, components, resources, owners and APIs in captured descriptors. API use is a catalogue declaration. It does not establish a call or a deployment.",
            empty: "No catalogue descriptors. Look for catalog-info.yaml or a file ending in .backstage.yaml.",
        }
    }
    fn scopes<'a>(&self, snapshot: &'a Snapshot) -> Vec<Scope<'a>> {
        let docs: Vec<_> = snapshot
            .documents()
            .iter()
            .filter(|d| is_catalogue(d.path()))
            .map(AsRef::as_ref)
            .collect();
        if docs.is_empty() {
            vec![]
        } else {
            vec![Scope::new("catalogue", "Workspace catalogue", docs)]
        }
    }
    fn discover(&self, input: Input<'_>) -> Result<Graph, Error> {
        let mut graph = input.graph();
        let mut refs = vec![];
        visit(
            &input.scope.documents,
            input.coverage,
            |doc, text, node, coverage| {
                let identity = || {
                    let version = scalar(text, field(text, node, "apiVersion")?)?;
                    if !matches!(version, "backstage.io/v1alpha1" | "backstage.io/v1beta1") {
                        return None;
                    }
                    let kind = kind(scalar(text, field(text, node, "kind")?)?)?;
                    let meta = field(text, node, "metadata")?;
                    let name_node = field(text, meta, "name")?;
                    let name = scalar(text, name_node)?;
                    let ns = namespace(text, meta)?;
                    (identifier(name) && identifier(ns)).then_some((
                        kind,
                        ns,
                        name,
                        name_node.start_position().row + 1,
                    ))
                };
                let Some((kind, ns, name, line)) = identity() else {
                    coverage.record(INVALID, doc, Some(node.start_position().row + 1));
                    return Ok(());
                };
                let qualified = format!("{ns}/{name}").to_ascii_lowercase();
                let id = format!("{kind}:{qualified}").to_ascii_lowercase();
                if let Some(first) = graph.nodes.get(&id) {
                    coverage.record_site(coverage::CONFLICT, &first.source);
                    coverage.record(coverage::CONFLICT, doc, Some(line));
                    return Err(Error::Data("Duplicate catalogue identity"));
                }
                let mut entity = Node::new(kind, &qualified, doc, line);
                if kind == "System" {
                    entity.context = Some(qualified)
                }
                if let Some(spec) = field(text, node, "spec") {
                    for f in FIELDS {
                        let applicable = match f.relation {
                            "owner" => matches!(kind, "System" | "Component" | "API" | "Resource"),
                            "system" => matches!(kind, "Component" | "API" | "Resource"),
                            _ => kind == "Component",
                        };
                        if !applicable {
                            continue;
                        }
                        let Some(value) = field(text, spec, f.name) else {
                            continue;
                        };
                        let sites = if f.list {
                            sequence_items(value)
                        } else {
                            Some(vec![value])
                        };
                        let Some(sites) = sites else {
                            coverage.record(REFERENCE, doc, Some(value.start_position().row + 1));
                            continue;
                        };
                        for site in sites {
                            let line = site.start_position().row + 1;
                            let Some(to) = scalar(text, site).and_then(|r| f.destination(r, ns))
                            else {
                                coverage.record(REFERENCE, doc, Some(line));
                                continue;
                            };
                            if f.relation == "owner" {
                                entity.evidence.push(super::Evidence {
                                    label: "Declared owner",
                                    site: Site::at(doc, line),
                                });
                            }
                            if f.relation == "system" {
                                entity.context = Some(to["system:".len()..].into())
                            }
                            if refs.len() >= graph.limits.links {
                                coverage.record(coverage::GRAPH_LIMIT, doc, Some(line));
                                return Err(Error::Data(graph.limits.link_limit()));
                            }
                            refs.push(Reference {
                                from: id.clone(),
                                to,
                                doc,
                                line,
                                field: f,
                            });
                        }
                    }
                }
                graph
                    .add_node(id, entity)
                    .inspect_err(|_| coverage.record(coverage::GRAPH_LIMIT, doc, Some(line)))
            },
        )?;
        for r in refs {
            if graph.nodes.contains_key(&r.to) {
                graph.connect(
                    &r.from,
                    &r.to,
                    r.field.relation,
                    r.field.name,
                    r.doc,
                    r.line,
                )?;
            } else {
                graph.unresolved += 1;
                input
                    .coverage
                    .record_site(MISSING, &Site::at(r.doc, r.line));
            }
        }
        graph.omissions = input.coverage.total();
        Ok(graph)
    }
}
