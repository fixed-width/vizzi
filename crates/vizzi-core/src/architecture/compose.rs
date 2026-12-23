//! Deployment evidence from explicitly selected Compose inputs.

mod builds;
mod extends;
use super::{
    Coverage, Reason, address, coverage, identifier,
    yaml::{contents, items, key, mapping, scalar, sequence_items},
};
use super::{Evidence, Site};
mod variables;

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use tree_sitter::{Node, Parser};
use variables::Variables;

/// Admission limit before loading a whole file or allocating a syntax tree.
pub const MAX_BYTES: usize = 1024 * 1024;
/// Maximum byte length for explicitly supplied dotenv bindings.
pub const MAX_VARIABLE_BYTES: usize = 256 * 1024;
const ENV_FILE: Reason = Reason::new(
    "indirect_settings",
    "Compose env_file is not read",
    "Check the service's env_file separately. Only direct environment entries can supply addresses.",
);
const DECLARATION: Reason = Reason::new(
    "unsupported_declaration",
    "Unsupported Compose declaration",
    "Use direct declarations and literal service names in depends_on. Named extends definitions use captured files only. Includes and YAML aliases are not expanded.",
);
const MAPPING: Reason = Reason::new(
    "services_mapping",
    "Missing or invalid services mapping",
    "Choose a single Compose document with a services mapping.",
);
const BINDINGS: Reason = Reason::new(
    "invalid_bindings",
    "Variables file could not be used",
    "Check for duplicate names, unsupported assignments and expansion limits. Try a smaller sanitised file.",
);

/// A location in this manifest, with one-based line numbers.
#[derive(Debug, Serialize)]
pub struct Link {
    /// Service containing the declaration.
    pub from: String,
    /// Exact service key in the same mapping.
    pub to: String,
    /// Line of the dependency or environment entry.
    pub line: usize,
    /// Environment variable for a configured address, absent for `depends_on`.
    pub setting: Option<String>,
    /// Whether the reference was written in the selected overlay.
    pub overlay: bool,
    /// Lines used from the explicitly supplied variables file, without values.
    pub variable_lines: Vec<usize>,
    /// A fallback expression supplied at least part of this address.
    pub used_default: bool,
}

/// Facts for one selection. The caller owns its capture and version identities.
#[derive(Debug, Default, Serialize)]
pub struct ServiceMap {
    /// Service names and their one-based declaration lines, including isolated roles.
    pub services: BTreeMap<String, usize>,
    /// Written occurrences in source order.
    pub links: Vec<Link>,
    /// Skipped constructs and entries without a local match.
    pub omissions: usize,
    /// Subset of omissions due to settings that could not be expanded.
    pub unresolved: usize,
    /// Service names first declared by the overlay.
    pub overlay_services: BTreeSet<String>,
    /// Overlay declaration lines for keys already present in the base.
    #[serde(skip)]
    pub shared_services: BTreeMap<String, usize>,
    /// Suggested folders from build declarations, restricted to captured source directories.
    pub source_roots: BTreeMap<String, String>,
    /// Evidence for suggested folders, separate from the legacy response.
    #[serde(skip)]
    pub root_reasons: BTreeMap<String, &'static str>,
}

// A later setting shadows the original even if its new value is external or unresolved.
#[derive(Clone, Ord, PartialOrd, Eq, PartialEq)]
enum Field<'a> {
    Prerequisite(&'a str),
    Setting(&'a str),
}

const OVERRIDE_LIMIT: Reason = Reason::new(
    "override_limit",
    "Older Compose overrides omitted",
    "Only the 16 most recent distinct replaced locations are shown for each setting. The effective setting is still checked.",
);

#[derive(Default)]
struct History {
    // At most one inheritance chain per layer, each bounded by the resolver.
    via: Vec<Evidence>,
    replaced: VecDeque<Site>,
    limited: bool,
}

impl History {
    fn replace(&mut self, doc: &Document, line: usize) {
        const LIMIT: usize = 16;
        if let Some(i) = self
            .replaced
            .iter()
            .position(|s| s.file == *doc.id() && s.line == line)
        {
            self.replaced.remove(i);
        } else if self.replaced.len() == LIMIT {
            self.replaced.pop_back();
            self.limited = true;
        }
        self.replaced.push_front(Site::at(doc, line));
    }

    fn evidence(mut self) -> Vec<Evidence> {
        self.via
            .extend(self.replaced.into_iter().map(|site| Evidence {
                label: "Overridden setting",
                site,
            }));
        self.via
    }
}

// Keep only the last base value across any further overrides in the overlay.
// Startup rules are keyed by destination, addresses by variable name.
enum BaseReference<'a> {
    Prerequisite,
    Setting(&'a str, Option<&'a str>),
}

impl BaseReference<'_> {
    fn points_to(&self, target: &str, variables: &Variables) -> bool {
        match self {
            Self::Prerequisite => true,
            Self::Setting(name, raw) => variables
                .resolve(name, *raw)
                .is_ok_and(|value| address(&value.text) == Some(target)),
        }
    }
}

struct Declaration<'a> {
    doc: Option<&'a Document>,
    history: History,
    base: Option<BaseReference<'a>>,
    overlay: bool,
    offset: usize,
    line: usize,
    value: Option<&'a str>,
}

struct Origin {
    site: Site,
    evidence: Vec<Evidence>,
    also_in_base: bool,
}

struct Sources<'a> {
    routing: &'a mut Vec<super::Routing>,
    origins: &'a mut Vec<Origin>,
    definitions: &'a mut BTreeMap<String, Vec<Evidence>>,
    library: &'a extends::Library<'a>,
    base: &'a Document,
    overlay: Option<&'a Document>,
    coverage: &'a mut Coverage,
}

#[derive(Default)]
struct Model<'a> {
    inherited: Option<&'a Document>,
    chain: Vec<Evidence>,
    limits: super::Limits,
    sources: Option<Sources<'a>>,
    map: ServiceMap,
    declarations: BTreeMap<(&'a str, Field<'a>), Declaration<'a>>,
    builds: BTreeMap<&'a str, builds::Build<'a>>,
}

fn entry<'a>(
    text: &'a str,
    node: Node<'_>,
    environment: bool,
    sequence: bool,
) -> Option<(Field<'a>, Option<&'a str>)> {
    if !environment {
        let target = if sequence {
            scalar(text, node)?
        } else {
            key(text, node)?
        };
        return identifier(target).then_some((Field::Prerequisite(target), None));
    }
    let (name, raw) = if sequence {
        let item = scalar(text, node)?;
        item.split_once('=')
            .map_or((item, None), |(name, v)| (name, Some(v)))
    } else {
        let name = key(text, node)?;
        let raw = match node.child_by_field_name("value") {
            None => None,
            Some(value) if matches!(&text[value.byte_range()], "null" | "Null" | "NULL" | "~") => {
                None
            }
            Some(value) => Some(scalar(text, value)?),
        };
        (name, raw)
    };
    identifier(name).then_some((Field::Setting(name), raw))
}

impl<'a> Model<'a> {
    fn document(&self, overlay: bool) -> Option<&'a Document> {
        let sources = self.sources.as_ref()?;
        self.inherited.or(if overlay {
            sources.overlay
        } else {
            Some(sources.base)
        })
    }
    fn record(&mut self, reason: Reason, overlay: bool, line: Option<usize>) {
        if let (Some(doc), Some(sources)) = (self.document(overlay), &mut self.sources) {
            sources.coverage.record(reason, doc, line);
        }
    }

    fn omit(&mut self, overlay: bool, node: Node<'_>) -> Result<(), &'static str> {
        self.record(DECLARATION, overlay, Some(node.start_position().row + 1));
        if overlay {
            return Err("Unsupported overlay entry. Choose a file with direct declarations");
        }
        self.map.omissions += 1;
        Ok(())
    }

    fn inspect(
        &mut self,
        text: &'a str,
        from: &'a str,
        field: Node<'_>,
        overlay: bool,
    ) -> Result<(), &'static str> {
        let environment = match key(text, field) {
            Some("build") => {
                self.builds.entry(from).or_default().apply(
                    text,
                    field,
                    self.inherited.map(Document::path),
                );
                return Ok(());
            }
            Some("env_file") => {
                let Some(value) = field.child_by_field_name("value") else {
                    return self.omit(overlay, field);
                };
                let entries = if let Some(list) = sequence_items(value) {
                    list
                } else if scalar(text, value).is_some() {
                    vec![value]
                } else {
                    return self.omit(overlay, field);
                };
                for item in entries {
                    self.record(ENV_FILE, overlay, Some(item.start_position().row + 1));
                    self.map.omissions += 1;
                }
                return Ok(());
            }
            Some("environment") => true,
            Some("depends_on") => false,
            Some("extends") if self.sources.is_some() => return Ok(()),
            Some("extends" | "<<") | None => return self.omit(overlay, field),
            _ => return Ok(()),
        };
        let Some(value) = field.child_by_field_name("value").and_then(contents) else {
            return self.omit(overlay, field);
        };
        let sequence = match value.kind() {
            "block_sequence" | "flow_sequence" => true,
            "block_mapping" | "flow_mapping" => false,
            _ => return self.omit(overlay, field),
        };
        for node in items(value) {
            let Some((field, value)) = entry(text, node, environment, sequence) else {
                // A readable key still replaces the parent's setting when
                // its new value uses unsupported YAML (e.g. an alias).
                if environment
                    && !sequence
                    && let Some(name) = key(text, node)
                {
                    self.declarations.remove(&(from, Field::Setting(name)));
                }
                self.omit(overlay, node)?;
                continue;
            };
            let doc = self.document(overlay);
            let mut history = History::default();
            let mut base = None;
            if let Some(previous) = self.declarations.remove(&(from, field.clone())) {
                base = if overlay && !previous.overlay {
                    Some(match field {
                        Field::Prerequisite(_) => BaseReference::Prerequisite,
                        Field::Setting(name) => BaseReference::Setting(name, previous.value),
                    })
                } else {
                    previous.base
                };
                history = previous.history;
                if let Some(doc) = previous.doc {
                    history.replace(doc, previous.line);
                }
            }
            for item in &self.chain {
                if !history
                    .via
                    .iter()
                    .any(|e| e.site.file == item.site.file && e.site.line == item.site.line)
                {
                    history.via.push(item.clone());
                }
            }
            self.declarations.insert(
                (from, field),
                Declaration {
                    doc,
                    history,
                    base,
                    overlay,
                    offset: node.start_byte(),
                    line: node.start_position().row + 1,
                    value,
                },
            );
        }
        Ok(())
    }

    fn layer(&mut self, text: &'a str, overlay: bool) -> Result<(), &'static str> {
        if text.len() > MAX_BYTES {
            return Err("Compose file exceeds 1 MiB");
        }
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_yaml::LANGUAGE.into())
            .map_err(|_| "YAML parser unavailable")?;
        let tree = parser.parse(text, None).ok_or("YAML parsing failed")?;
        let root = tree.root_node();
        if root.has_error() {
            self.record(coverage::YAML, overlay, None);
            return Err("Invalid YAML syntax");
        }
        let mut services = None;
        for pair in mapping(root).ok_or_else(|| {
            self.record(MAPPING, overlay, None);
            "Expected a single YAML mapping"
        })? {
            match key(text, pair) {
                Some("services") => {
                    let line = pair.start_position().row + 1;
                    if let Some((previous, _)) = services {
                        self.record(coverage::CONFLICT, overlay, Some(previous));
                        self.record(coverage::CONFLICT, overlay, Some(line));
                        return Err("Duplicate services mapping");
                    }
                    services = Some((
                        line,
                        pair.child_by_field_name("value")
                            .and_then(mapping)
                            .ok_or_else(|| {
                                self.record(MAPPING, overlay, Some(line));
                                "Expected a services mapping"
                            })?,
                    ));
                }
                Some("include" | "<<") => self.omit(overlay, pair)?,
                _ => {}
            }
        }
        let (_, services) = services.ok_or_else(|| {
            self.record(MAPPING, overlay, None);
            "No services mapping in this file"
        })?;
        let mut names = BTreeMap::new();
        for pair in services {
            let Some(name) = key(text, pair).filter(|name| identifier(name)) else {
                self.omit(overlay, pair)?;
                continue;
            };
            let line = pair.start_position().row + 1;
            if let Some(previous) = names.insert(name, line) {
                self.record(coverage::CONFLICT, overlay, Some(previous));
                self.record(coverage::CONFLICT, overlay, Some(line));
                return Err("Duplicate service name");
            }
            if !self.map.services.contains_key(name) {
                if self.map.services.len() >= self.limits.nodes {
                    self.record(coverage::GRAPH_LIMIT, overlay, Some(line));
                    return Err(self.limits.node_limit());
                }
                self.map.services.insert(name.into(), line);
                if overlay {
                    self.map.overlay_services.insert(name.into());
                }
            } else if overlay {
                self.map.shared_services.insert(name.into(), line);
            }
            let Some(fields) = pair.child_by_field_name("value").and_then(mapping) else {
                self.omit(overlay, pair)?;
                continue;
            };
            if let Some(library) = self.sources.as_ref().map(|s| s.library) {
                library.apply(overlay, name, |doc, text, pair, chain| {
                    let sources = self.sources.as_mut().unwrap();
                    let definitions = sources.definitions.entry(name.into()).or_default();
                    definitions.push(Evidence {
                        label: "Inherited service",
                        site: Site::at(doc, pair.start_position().row + 1),
                    });
                    self.inherited = Some(doc);
                    self.chain = chain;
                    let fields = pair
                        .child_by_field_name("value")
                        .and_then(mapping)
                        .ok_or("Missing inherited definition")?;
                    for field in fields {
                        self.inspect(text, name, field, overlay)?;
                    }
                    self.inherited = None;
                    self.chain.clear();
                    Ok(())
                })?;
            }
            for field in fields {
                self.inspect(text, name, field, overlay)?;
            }
        }
        Ok(())
    }

    fn project(mut self, variables: &Variables) -> Result<ServiceMap, &'static str> {
        let mut declarations: Vec<_> = std::mem::take(&mut self.declarations).into_iter().collect();
        declarations.sort_unstable_by_key(|(_, d)| (d.overlay, d.offset));
        for ((from, key), declaration) in declarations {
            self.inherited = declaration.doc;
            let value;
            let (target, setting) = match key {
                Field::Prerequisite(name) => {
                    value = variables::Value::default();
                    (Some(name), None)
                }
                Field::Setting(name) => {
                    value = match variables.resolve(name, declaration.value) {
                        Ok(resolved) => resolved,
                        Err(reason) => {
                            self.record(reason, declaration.overlay, Some(declaration.line));
                            self.map.omissions += 1;
                            self.map.unresolved += 1;
                            continue;
                        }
                    };
                    (address(&value.text), Some(name))
                }
            };
            let Some(to) = target.filter(|to| self.map.services.contains_key(*to)) else {
                if let (None, Some(name)) = (target, setting) {
                    if let (Some(doc), Some(sources)) =
                        (self.document(declaration.overlay), &mut self.sources)
                    {
                        sources.coverage.non_address(doc, declaration.line, name);
                    }
                } else {
                    self.record(
                        coverage::UNKNOWN,
                        declaration.overlay,
                        Some(declaration.line),
                    );
                }
                self.map.omissions += 1;
                continue;
            };
            if self.map.links.len() >= self.limits.links {
                self.record(
                    coverage::GRAPH_LIMIT,
                    declaration.overlay,
                    Some(declaration.line),
                );
                return Err(self.limits.link_limit());
            }
            if let (Some(sources), Some(_)) = (&mut self.sources, setting) {
                sources.routing.push(super::Routing::parse(&value.text));
            }
            if declaration.history.limited {
                self.record(OVERRIDE_LIMIT, declaration.overlay, Some(declaration.line));
                self.map.omissions += 1;
            }
            if let (Some(sources), Some(doc)) = (&mut self.sources, declaration.doc) {
                sources.origins.push(Origin {
                    site: Site::at(doc, declaration.line),
                    evidence: declaration.history.evidence(),
                    also_in_base: declaration
                        .base
                        .is_some_and(|base| base.points_to(to, variables)),
                });
            }
            self.map.links.push(Link {
                from: from.into(),
                to: to.into(),
                line: declaration.line,
                setting: setting.map(str::to_owned),
                overlay: declaration.overlay,
                variable_lines: value.lines.into_iter().collect(),
                used_default: value.used_default,
            });
        }
        Ok(self.map)
    }
}

/// Project one descriptor with no external variable bindings.
pub fn compose(text: &str) -> Result<ServiceMap, &'static str> {
    configured(text, None, "")
}

/// Project direct declarations from a base and an optional overlay with explicit
/// dotenv bindings. Neither the process environment nor the filesystem participates.
pub fn configured(
    base: &str,
    overlay: Option<&str>,
    bindings: &str,
) -> Result<ServiceMap, &'static str> {
    configured_in(base, overlay, bindings, None)
}

/// Resolve optional source-directory hints relative to the primary Compose file.
pub fn configured_in(
    base: &str,
    overlay: Option<&str>,
    bindings: &str,
    workspace: Option<(&crate::model::Snapshot, &str)>,
) -> Result<ServiceMap, &'static str> {
    project(
        base,
        overlay,
        &Variables::parse(bindings)?,
        workspace,
        None,
        Default::default(),
    )
}

fn project(
    base: &str,
    overlay: Option<&str>,
    variables: &Variables,
    workspace: Option<(&Snapshot, &str)>,
    sources: Option<Sources<'_>>,
    limits: super::Limits,
) -> Result<ServiceMap, &'static str> {
    let mut model = Model {
        limits,
        sources,
        ..Model::default()
    };
    model.layer(base, false)?;
    if let Some(overlay) = overlay {
        model.layer(overlay, true)?;
    }
    if let Some((snapshot, path)) = workspace {
        for (name, folder, reason) in builds::roots(&model.builds, variables, snapshot, path) {
            model.map.source_roots.insert(name.into(), folder);
            model.map.root_reasons.insert(name.into(), reason);
        }
    }
    model.project(variables)
}

use super::{Error, Graph, Info, Input, Node as Entity, Provider, Relation, Scope};
use crate::{
    model::{Document, Snapshot},
    policy::is_compose,
};
use std::sync::Arc;

pub(super) struct Compose;

fn read<'a>(
    doc: &'a Document,
    coverage: &mut Coverage,
) -> Result<std::borrow::Cow<'a, str>, Error> {
    if doc.captured().len() > MAX_BYTES {
        coverage.record(coverage::FILE_SIZE, doc, None);
        return Err(Error::Data("Compose file exceeds 1 MiB"));
    }
    doc.captured().read_text(MAX_BYTES)?.ok_or_else(|| {
        coverage.record(coverage::ENCODING, doc, None);
        Error::Data("Compose file is not UTF-8")
    })
}

impl Provider for Compose {
    fn info(&self) -> Info {
        Info {
            id: "compose",
            label: "Docker Compose",
            scope_label: "Compose file",
            help: "Service dependencies follow depends_on. Addresses follow environment settings matching a service key. Unresolved references count settings that could not be expanded. Unmatched destinations count as other omissions. Named extends definitions use captured files only. Includes and YAML aliases are not expanded.",
            empty: "No Compose files in this capture. Look for compose.yaml, docker-compose.yml or a named variant.",
            relations: const {
                &[
                    Relation::new("startup", "Dependencies", "Dependency"),
                    Relation::new("address", "Addresses", "Address"),
                ]
            },
            configuration: true,
        }
    }
    fn scopes<'a>(&self, snapshot: &'a Snapshot) -> Vec<Scope<'a>> {
        let mut scopes: Vec<_> = snapshot
            .documents()
            .iter()
            .filter(|d| is_compose(d.path()))
            .map(Arc::as_ref)
            .map(|doc| Scope::new(doc.id().as_str(), doc.path(), vec![doc]))
            .collect();
        scopes.sort_by_key(|scope| {
            !matches!(
                scope.label.as_str(),
                "compose.yaml" | "compose.yml" | "docker-compose.yaml" | "docker-compose.yml"
            )
        });
        scopes
    }
    fn discover(&self, input: Input<'_>) -> Result<Graph, Error> {
        let doc = input.scope.documents[0];
        let overlay = input.overlay.map(|s| s.documents[0]);
        let base = read(doc, input.coverage)?;
        let extra = overlay.map(|d| read(d, input.coverage)).transpose()?;
        let variables = Variables::parse(input.bindings).map_err(|message| {
            input.coverage.note(BINDINGS);
            Error::Data(message)
        })?;
        let library = extends::Library::prepare(
            input.snapshot,
            (doc, &base),
            overlay.zip(extra.as_deref()),
            input.coverage,
        )?;
        let mut origins = vec![];
        let mut definitions = BTreeMap::new();
        let mut routing = vec![];
        let mut map = project(
            &base,
            extra.as_deref(),
            &variables,
            Some((input.snapshot, doc.path())),
            Some(Sources {
                routing: &mut routing,
                origins: &mut origins,
                definitions: &mut definitions,
                library: &library,
                base: doc,
                overlay,
                coverage: input.coverage,
            }),
            input.limits,
        )
        .map_err(Error::Data)?;
        let origin = |added| {
            if added {
                overlay.expect("overlay evidence requires overlay")
            } else {
                doc
            }
        };
        let mut graph = Graph {
            omissions: map.omissions + library.omissions,
            unresolved: map.unresolved,
            ..input.graph()
        };
        for doc in library.documents() {
            graph.inputs.insert(doc.id().clone(), doc.version().clone());
        }
        for (id, line) in map.services {
            let mut node = Entity::new(
                "Service",
                &id,
                origin(map.overlay_services.contains(&id)),
                line,
            );
            node.evidence = definitions.remove(&id).unwrap_or_default();
            if let Some(overlay) = overlay {
                use super::DeclarationLayer;
                node.layer = Some(if let Some(line) = map.shared_services.get(&id) {
                    node.evidence.push(Evidence {
                        label: "Overlay declaration",
                        site: Site::at(overlay, *line),
                    });
                    DeclarationLayer::Both
                } else if map.overlay_services.contains(&id) {
                    DeclarationLayer::Overlay
                } else {
                    DeclarationLayer::Base
                });
            }
            node.root = map.source_roots.remove(&id);
            node.root_reason = map.root_reasons.remove(&id);
            graph.add_node(id, node)?;
        }
        let mut routing = routing.into_iter();
        for (reference, source) in map.links.into_iter().zip(origins) {
            let kind = if reference.setting.is_some() {
                "address"
            } else {
                "startup"
            };
            let link = graph.connect(
                &reference.from,
                &reference.to,
                kind,
                reference.setting.as_deref().unwrap_or("depends_on"),
                origin(reference.overlay),
                reference.line,
            )?;
            link.overlay = reference.overlay;
            link.also_in_base = source.also_in_base;
            link.source = source.site;
            link.evidence = source.evidence;
            if let Some(setting) = reference.setting {
                link.address(
                    setting,
                    reference.to,
                    routing.next().expect("one route per address"),
                );
            }
            link.variable_lines = reference.variable_lines;
            link.used_default = reference.used_default;
        }
        Ok(graph)
    }
}
