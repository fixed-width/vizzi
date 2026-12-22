//! Architecture discovery over immutable source captures.
mod backstage;
pub mod compose;
mod coverage;
mod programs;
mod source;
pub use coverage::{Coverage, Reason};
pub mod implementation;
mod kubernetes;
pub mod paging;
pub mod relationships;
mod yaml;

use crate::model::{Document, DocumentVersion, FileId, Snapshot, SnapshotId, SourceReadError};
use regex::Regex;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

/// Identity and line of a captured source fragment.
#[derive(Clone, Debug, Serialize)]
pub struct Site {
    /// Captured document identity.
    pub file: FileId,
    /// Immutable version of the document.
    pub version: DocumentVersion,
    /// Workspace-relative path for display.
    pub path: String,
    /// One-based position.
    pub line: usize,
}
impl Site {
    /// Bind a one-based line to this document.
    pub fn at(doc: &Document, line: usize) -> Self {
        Self {
            file: doc.id().clone(),
            version: doc.version().clone(),
            path: doc.path().to_owned(),
            line,
        }
    }
}

// Resolve only names in the capture, without consulting a live filesystem.
fn relative_file(base: &str, path: &str) -> Option<String> {
    if path.len() > 4096
        || path.starts_with('/')
        || path.contains(['\\', ':', '$'])
        || matches!(path.rsplit('/').next()?, "" | "." | "..")
    {
        return None;
    }
    let mut parts: Vec<_> = base.split('/').collect();
    parts.pop()?;
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    Some(parts.join("/"))
}

pub(crate) fn identifier(name: &str) -> bool {
    name.len() <= 256
        && name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

pub(crate) fn address(value: &str) -> Option<&str> {
    static ENDPOINT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A(?:[a-zA-Z][a-zA-Z0-9+.-]*://([a-zA-Z0-9_.-]+)(?::[0-9]+)?(?:[/?#][^\s]*)?|([a-zA-Z0-9_.-]+):[0-9]+)\z").unwrap()
    });
    let parts = ENDPOINT.captures(value)?;
    Some(parts.get(1).or_else(|| parts.get(2))?.as_str())
}

/// A provider declares the meaning of an edge once, for all map views.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Relation {
    /// Stable key within this provider.
    pub id: &'static str,
    /// Name of the relationship filter.
    pub filter: &'static str,
    /// Short directional label for an arrow.
    pub label: &'static str,
    /// The destination is a possible implementation of the source role.
    pub implementation: bool,
}

impl Relation {
    /// Define a filter and arrow label for the same evidence.
    pub const fn new(id: &'static str, filter: &'static str, label: &'static str) -> Self {
        Self {
            id,
            filter,
            label,
            implementation: false,
        }
    }

    /// Offer all matching destinations when choosing a role's implementation.
    pub const fn with_implementations(mut self) -> Self {
        self.implementation = true;
        self
    }
}

/// Describes a discovery method independently of its parser and active snapshot.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Info {
    /// Stable provider identifier.
    pub id: &'static str,
    /// Display name.
    pub label: &'static str,
    /// What a scope means, or empty for a workspace-wide search.
    pub scope_label: &'static str,
    /// How to interpret the evidence and its limitations.
    pub help: &'static str,
    /// Guidance for captures with no eligible inputs.
    pub empty: &'static str,
    /// Available kinds of directed relationships.
    pub relations: &'static [Relation],
    /// Accepts an optional overlay scope and explicit variable bindings.
    pub configuration: bool,
}

/// A provider-defined selection, such as a directory, a document or a workspace.
#[derive(Debug, Clone, Serialize)]
pub struct Scope<'a> {
    /// Stable within the provider. Used to retain the selection on refresh.
    pub id: String,
    /// Reader-facing name, independent of identity.
    pub label: String,
    /// Captured inputs for this scope. Contents never enter the inventory response.
    #[serde(skip)]
    pub documents: Vec<&'a Document>,
}

/// Additional source evidence, in resolution order. Labels never contain values.
#[derive(Debug, Clone, Serialize)]
pub struct Evidence {
    /// How this location contributes to the finding.
    pub label: &'static str,
    /// Captured origin.
    pub site: Site,
}

impl<'a> Scope<'a> {
    /// Group documents without inferring relationships from folder membership.
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        documents: Vec<&'a Document>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            documents,
        }
    }
}

/// Files that declare a participant in an explicitly layered configuration.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DeclarationLayer {
    /// Only the base file declares this participant.
    Base,
    /// Only the overlay declares this participant.
    Overlay,
    /// The same key occurs in both selected files.
    Both,
}

/// A source-backed participant, keyed separately from its label in a graph.
#[derive(Debug, Serialize)]
pub struct Node {
    /// Provider-defined role or resource kind.
    pub kind: &'static str,
    /// Name shown to the reader.
    pub label: String,
    /// Qualifier for names reused across groups, such as a namespace.
    pub context: Option<String>,
    /// Present only when an overlay is selected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<DeclarationLayer>,
    /// Where this participant is declared.
    pub source: Site,
    /// Suggest the exact source file in the implementation picker.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub suggest_file: bool,
    /// Supporting declarations such as project metadata.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<Evidence>,
    /// Optional suggested search scope for operation matching.
    pub root: Option<String>,
    /// Static explanation of the source folder suggestion.
    pub root_reason: Option<&'static str>,
}

impl Node {
    /// Make a node without assuming source ownership.
    pub fn new(kind: &'static str, label: impl Into<String>, doc: &Document, line: usize) -> Self {
        Self {
            kind,
            label: label.into(),
            context: None,
            layer: None,
            source: Site::at(doc, line),
            suggest_file: false,
            evidence: Vec::new(),
            root: None,
            root_reason: None,
        }
    }
}

/// Optional code-search evidence. A graph key need not be a DNS hostname.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lookup {
    /// Host referenced by the application.
    pub host: String,
    /// Setting used by the client.
    pub setting: String,
}

/// A possible transport endpoint. A channel also requires a written topic
/// and a publication or subscription associated with this binding.
#[derive(Debug)]
pub struct Transport {
    /// The setting read by the application.
    pub setting: String,
    /// The host spelling in this deployment.
    pub host: String,
}

// These constraints can originate in an uploaded file. Never echo their
// values into a graph, diagnostic or operation label.
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub(crate) struct Routing {
    pub port: Option<u16>,
    pub base: String,
    pub path_ended: bool,
    pub invalid: bool,
}

impl Routing {
    pub(crate) fn parse(value: &str) -> Self {
        let rest = value.split_once("://").map_or(value, |(_, r)| r);
        let bare = rest.split(['?', '#']).next().unwrap_or_default();
        let (host, base) = bare.split_at(bare.find('/').unwrap_or(bare.len()));
        let raw = host.split_once(':').map(|(_, p)| p);
        let port = raw.and_then(|p| p.parse::<u16>().ok()).filter(|&n| n > 0);
        let invalid =
            raw.is_some() && port.is_none() || base.len() > 512 || base.contains(['$', '{', '}']);
        Self {
            port,
            path_ended: bare.len() != rest.len(),
            base: if invalid {
                String::new()
            } else {
                base.to_owned()
            },
            invalid,
        }
    }
}

/// Exact call and handler positions when the provider has already matched both.
#[derive(Debug, Serialize)]
pub struct Operation {
    /// Request site in the calling service.
    pub client: crate::service_map::operations::Endpoint,
    /// Route or handler in the receiving service.
    pub server: crate::service_map::operations::Endpoint,
}

/// A single written relationship. Parallel occurrences remain distinct.
#[derive(Debug, Serialize)]
pub struct Link {
    /// Source node key.
    pub from: String,
    /// Destination node key.
    pub to: String,
    /// One of the provider's declared relation IDs.
    pub kind: &'static str,
    /// Short description of the specific observation.
    pub label: String,
    /// Source of this relationship, potentially in a third document.
    pub source: Site,
    /// Whether the effective declaration came through the overlay.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub overlay: bool,
    /// The overlay replaces a base reference to the same participant.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub also_in_base: bool,
    /// Indirection or overridden declarations contributing to this occurrence.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<Evidence>,
    /// Destination evidence when more specific than the declaration.
    pub target: Option<Site>,
    /// Direct source evidence can supply a trace without a deployment setting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation: Option<Operation>,
    /// Only address evidence with a usable hostname and setting supports code lookup.
    pub lookup: Option<Lookup>,
    /// A possible channel binding independent of request lookup.
    #[serde(skip)]
    pub transport: Option<Transport>,
    #[serde(skip)]
    pub(crate) routing: Routing,
    /// Contributing lines of any explicit bindings, without their contents.
    pub variable_lines: Vec<usize>,
    /// Whether resolving this reference used a fallback.
    pub used_default: bool,
}

impl Link {
    pub(super) fn address(&mut self, setting: String, host: String, routing: Routing) {
        self.transport = Some(Transport {
            setting: setting.clone(),
            host: host.clone(),
        });
        self.lookup = Some(Lookup { setting, host });
        self.routing = routing;
    }
}

#[derive(Clone, Copy, Debug)]
struct Limits {
    nodes: usize,
    links: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            nodes: 512,
            links: 4096,
        }
    }
}

impl Limits {
    fn node_limit(self) -> &'static str {
        if self.nodes == Self::default().nodes {
            "Map exceeds 512 nodes"
        } else {
            "Index exceeds 4096 nodes"
        }
    }

    fn link_limit(self) -> &'static str {
        if self.links == Self::default().links {
            "Map exceeds 4096 references"
        } else {
            "Index exceeds 32768 references"
        }
    }
}

/// All facts belong to one provider, selection and immutable capture.
#[derive(Debug, Default, Serialize)]
pub struct Graph {
    // Provider inputs reached indirectly from the selected scope.
    #[serde(skip)]
    inputs: BTreeMap<FileId, DocumentVersion>,
    #[serde(skip)]
    limits: Limits,
    /// Keys are opaque and local to this selection.
    pub nodes: BTreeMap<String, Node>,
    /// Ordered observations behind the rendered connections.
    pub links: Vec<Link>,
    /// Inputs or constructs not included in the result.
    pub omissions: usize,
    /// References that could not be resolved within the scope.
    pub unresolved: usize,
}

impl Graph {
    /// Reject duplicate identities instead of silently adopting one declaration.
    pub fn add_node(&mut self, id: impl Into<String>, node: Node) -> Result<(), Error> {
        let id = id.into();
        if id.is_empty() || self.nodes.contains_key(&id) {
            return Err(Error::Data("Duplicate or empty architecture identifier"));
        }
        if self.nodes.len() >= self.limits.nodes {
            return Err(Error::Data(self.limits.node_limit()));
        }
        self.nodes.insert(id, node);
        Ok(())
    }

    /// Record one evidence site. Endpoints can be added later, before publication.
    pub fn connect(
        &mut self,
        from: &str,
        to: &str,
        kind: &'static str,
        label: &str,
        doc: &Document,
        line: usize,
    ) -> Result<&mut Link, Error> {
        if self.links.len() >= self.limits.links {
            return Err(Error::Data(self.limits.link_limit()));
        }
        self.links.push(Link {
            from: from.into(),
            to: to.into(),
            kind,
            label: label.into(),
            source: Site::at(doc, line),
            evidence: Vec::new(),
            target: None,
            overlay: false,
            also_in_base: false,
            operation: None,
            lookup: None,
            transport: None,
            routing: Routing::default(),
            variable_lines: Vec::new(),
            used_default: false,
        });
        Ok(self.links.last_mut().expect("just inserted link"))
    }

    fn validate(&self, snapshot: &Snapshot, info: Info, limits: Limits) -> Result<(), Error> {
        let document = |site: &Site| {
            snapshot.file_by_path(&site.path).filter(|doc| {
                doc.id() == &site.file
                    && doc.version() == &site.version
                    && (1..=doc.captured().line_count()).contains(&site.line)
            })
        };
        let endpoint = |at: &crate::service_map::operations::Endpoint, site: &Site| {
            at.file == site.file
                && at.version == site.version
                && at.line == site.line
                && at.path == site.path
                && document(site)
                    .and_then(|d| d.captured().line_range(site.line))
                    .is_some_and(|line| at.column < line.len())
        };
        let supported = |items: &[Evidence]| {
            items
                .iter()
                .all(|item| !item.label.is_empty() && document(&item.site).is_some())
        };
        if self.nodes.len() > limits.nodes
            || self.links.len() > limits.links
            || self.nodes.iter().any(|(id, node)| {
                id.is_empty()
                    || !supported(&node.evidence)
                    || document(&node.source).is_none_or(|doc| {
                        node.suggest_file && implementation::source_language(doc).is_none()
                    })
            })
            || self.links.iter().any(|link| {
                !self.nodes.contains_key(&link.from)
                    || !self.nodes.contains_key(&link.to)
                    || !info.relations.iter().any(|r| r.id == link.kind)
                    || document(&link.source).is_none()
                    || !supported(&link.evidence)
                    || link.operation.as_ref().is_some_and(|op| {
                        !endpoint(&op.client, &link.source)
                            || !link
                                .target
                                .as_ref()
                                .is_some_and(|site| endpoint(&op.server, site))
                    })
                    || link
                        .target
                        .as_ref()
                        .is_some_and(|site| document(site).is_none())
            })
        {
            return Err(Error::Data(
                "Invalid architecture evidence for this capture",
            ));
        }
        Ok(())
    }
}

/// Provider input after scope selection and capability checks.
pub struct Input<'a> {
    limits: Limits,
    /// Report omitted or rejected inputs independently of the graph.
    pub coverage: &'a mut Coverage,
    /// All available evidence is bound to this snapshot.
    pub snapshot: &'a Snapshot,
    /// Selected input set from the provider's inventory.
    pub scope: &'a Scope<'a>,
    /// Optional secondary selection from the same inventory.
    pub overlay: Option<&'a Scope<'a>>,
    /// Request-local bindings. Never serialised.
    pub bindings: &'a str,
}

impl Input<'_> {
    /// Start a graph respecting the caller's projection budget.
    pub fn graph(&self) -> Graph {
        Graph {
            limits: self.limits,
            ..Default::default()
        }
    }
}

/// A discovery adapter needs no access to the host, browser or filesystem.
pub trait Provider: Sync {
    /// When context represents a declared grouping, name its basis.
    fn grouping(&self) -> Option<&'static str> {
        None
    }
    /// Stable identity, capabilities and relationship semantics.
    fn info(&self) -> Info;
    /// List independently selectable scopes in default order without reading contents.
    fn scopes<'a>(&self, snapshot: &'a Snapshot) -> Vec<Scope<'a>>;
    /// Produce evidence for just the selected scope.
    fn discover(&self, input: Input<'_>) -> Result<Graph, Error>;
}

/// Errors retained separately from a successful empty projection.
#[derive(Debug)]
pub enum Error {
    /// Invalid selection or incompatible settings.
    Invalid(&'static str),
    /// Unknown provider or an input no longer present.
    Missing(&'static str),
    /// Unusable input. Preserve the inventory so another selection remains possible.
    Data(&'static str),
    /// Failed to read immutable captured bytes.
    Read(SourceReadError),
}
impl From<SourceReadError> for Error {
    fn from(error: SourceReadError) -> Self {
        Self::Read(error)
    }
}

/// Transport-independent request. Omitted provider selects the first available one.
#[derive(Default)]
pub struct Query<'a> {
    /// Provider ID, if selected.
    pub provider: Option<&'a str>,
    /// Scope ID, if selected.
    pub scope: Option<&'a str>,
    /// Optional overlay scope ID.
    pub overlay: Option<&'a str>,
    /// Explicit, transient settings.
    pub bindings: &'a str,
}

/// One response for the inventory, selection and graph.
#[derive(Debug, Serialize)]
pub struct View<'a> {
    /// The grouping basis for node contexts, when declared by the provider.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grouping: Option<&'static str>,
    /// Bounded examples grouped by reason, including rejected selections.
    pub coverage: Coverage,
    /// Stable root identity for reader groups across captures.
    pub workspace: crate::model::WorkspaceId,
    /// Source capture shared by all sites.
    pub snapshot: SnapshotId,
    /// Available discovery methods, including ones with an empty inventory.
    pub providers: Vec<Info>,
    /// Selected discovery method.
    pub provider: &'static str,
    /// Available scopes for this provider.
    pub scopes: Vec<Scope<'a>>,
    /// Primary scope.
    pub selected: Option<Scope<'a>>,
    /// Secondary scope.
    pub overlay: Option<Scope<'a>>,
    /// Absent for empty inventories or invalid input.
    pub map: Option<Graph>,
    /// Diagnostic for a rejected input.
    pub error: Option<&'static str>,
}

/// Built-in adapters in default selection order.
pub fn providers() -> &'static [&'static dyn Provider] {
    static ALL: [&dyn Provider; 4] = [
        &compose::Compose,
        &kubernetes::Kubernetes,
        &backstage::Backstage,
        &source::Source,
    ];
    &ALL
}

/// Select a provider and scope before reading data. Validation is shared by all adapters.
pub fn discover<'a>(
    snapshot: &'a Snapshot,
    registry: &[&dyn Provider],
    query: Query<'_>,
) -> Result<View<'a>, Error> {
    project(snapshot, registry, query, Limits::default())
}

/// Whether automatic opening can show a relationship between distinct
/// participants. Use the adaptive map's limits, including paged systems.
pub fn available(snapshot: &Snapshot) -> Result<bool, Error> {
    let view = project(snapshot, providers(), Query::default(), paging::INDEX)?;
    Ok(connected(view.map.as_ref()))
}

fn project<'a>(
    snapshot: &'a Snapshot,
    registry: &[&dyn Provider],
    query: Query<'_>,
    limits: Limits,
) -> Result<View<'a>, Error> {
    let auto = query.provider.is_none() && query.scope.is_none();
    let first = selection(snapshot, registry, query, limits, auto)?;
    if auto && !connected(first.map.as_ref()) {
        for info in first
            .providers
            .iter()
            .skip_while(|p| p.id != first.provider)
            .skip(1)
        {
            let next = selection(
                snapshot,
                registry,
                Query {
                    provider: Some(info.id),
                    ..Default::default()
                },
                limits,
                true,
            )?;
            if connected(next.map.as_ref()) {
                return Ok(next);
            }
        }
    }
    Ok(first)
}

fn connected(graph: Option<&Graph>) -> bool {
    graph.is_some_and(|g| g.links.iter().any(|link| link.from != link.to))
}

fn selection<'a>(
    snapshot: &'a Snapshot,
    registry: &[&dyn Provider],
    query: Query<'_>,
    limits: Limits,
    auto: bool,
) -> Result<View<'a>, Error> {
    let mut providers = Vec::new();
    let mut ids = BTreeSet::new();
    let mut selection: Option<(&dyn Provider, Vec<Scope<'a>>)> = None;
    for provider in registry {
        let info = provider.info();
        if matches!(info.id, "" | "auto") || !ids.insert(info.id) {
            return Err(Error::Invalid("Invalid or duplicate discovery provider"));
        }
        let mut relations = BTreeSet::new();
        if info
            .relations
            .iter()
            .any(|r| matches!(r.id, "" | "all" | "both") || !relations.insert(r.id))
        {
            return Err(Error::Invalid("Invalid or duplicate relationship type"));
        }
        providers.push(info);
        if query.provider.is_some_and(|id| id != info.id) {
            continue;
        }
        if selection
            .as_ref()
            .is_some_and(|(_, scopes)| !scopes.is_empty())
        {
            continue;
        }
        let scopes = provider.scopes(snapshot);
        if selection.is_none() || !scopes.is_empty() {
            selection = Some((*provider, scopes));
        }
    }
    let (provider, scopes) = selection.ok_or(Error::Missing("Unknown discovery provider"))?;
    let info = provider.info();
    let mut keys = BTreeSet::new();
    if scopes
        .iter()
        .any(|s| s.id.is_empty() || !keys.insert(&s.id))
    {
        return Err(Error::Invalid("Duplicate or empty discovery scope"));
    }
    let find = |key: &str| {
        scopes
            .iter()
            .find(|s| s.id == key)
            .ok_or(Error::Missing("Unknown discovery scope"))
    };
    let selected = match query.scope {
        Some(id) => Some(find(id)?),
        None => scopes.first(),
    };
    if (query.overlay.is_some() || !query.bindings.is_empty())
        && (!info.configuration || query.scope.is_none())
    {
        return Err(Error::Invalid(
            "Unsupported configuration or missing base scope",
        ));
    }
    let overlay = query.overlay.map(find).transpose()?;
    if query.overlay.is_some() && query.overlay == query.scope {
        return Err(Error::Invalid("Choose a distinct overlay"));
    }
    let mut view = View {
        grouping: provider.grouping(),
        coverage: Coverage::default(),
        workspace: snapshot.workspace().clone(),
        snapshot: snapshot.id().clone(),
        providers,
        provider: info.id,
        selected: selected.cloned(),
        overlay: overlay.cloned(),
        scopes,
        map: None,
        error: None,
    };
    // Probe a bounded prefix of each inventory on automatic opening.
    // Keep the preferred scope and its own diagnostics if nothing connects.
    let alternatives = if auto { 3 } else { 0 };
    for (i, scope) in view
        .selected
        .iter()
        .chain(view.scopes.iter().skip(1).take(alternatives))
        .enumerate()
    {
        let mut coverage = Coverage::default();
        let projection = provider.discover(Input {
            limits,
            coverage: &mut coverage,
            snapshot,
            scope,
            overlay: view.overlay.as_ref(),
            bindings: query.bindings,
        });
        if !coverage.valid(snapshot) {
            return Err(Error::Invalid("Invalid coverage location for this capture"));
        }
        let (graph, error) = match projection.and_then(|graph| {
            graph.validate(snapshot, info, limits)?;
            Ok(graph)
        }) {
            Ok(graph) => (Some(graph), None),
            Err(Error::Data(message)) => (None, Some(message)),
            Err(other) => return Err(other),
        };
        let found = connected(graph.as_ref());
        if i == 0 || found {
            view.coverage = coverage;
            view.map = graph;
            view.error = error;
        }
        if found {
            if i > 0 {
                view.selected = Some(scope.clone());
            }
            break;
        }
    }
    Ok(view)
}
