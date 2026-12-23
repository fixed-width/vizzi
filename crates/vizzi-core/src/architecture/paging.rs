//! Metadata inventory and bounded projections of one validated, immutable graph.
use super::{Error, Graph, Info, Limits, Provider, Query, Snapshot, View, project};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const INDEX: Limits = Limits {
    nodes: 4096,
    links: 32768,
};
const PAGE: usize = 64;
const OCCURRENCES: usize = 32;

/// One page of independent systems, or of the inputs of an explicit system.
#[derive(Default, Deserialize)]
pub struct Inventory {
    provider: Option<String>,
    scope: Option<String>,
    #[serde(default)]
    filter: String,
    #[serde(default)]
    offset: usize,
}

fn next(offset: usize, len: usize, total: usize) -> Option<usize> {
    let end = offset.saturating_add(len);
    (end < total).then_some(end)
}

/// Inventory reads document metadata only, including for malformed scopes.
pub fn systems(
    snapshot: &Snapshot,
    registry: &[&dyn Provider],
    query: &Inventory,
) -> Result<Value, Error> {
    if query.filter.len() > 1024 || (query.scope.is_some() && query.provider.is_none()) {
        return Err(Error::Invalid("Choose a system or a shorter search"));
    }
    let filter = query.filter.to_lowercase();
    let mut items = Vec::new();
    let mut total = 0;
    let mut methods = BTreeSet::new();
    for provider in registry {
        let info = provider.info();
        if matches!(info.id, "" | "auto") || !methods.insert(info.id) {
            return Err(Error::Invalid("Invalid discovery registry"));
        }
        if query.provider.as_deref().is_some_and(|id| id != info.id) {
            continue;
        }
        let scopes = provider.scopes(snapshot);
        let mut ids = BTreeSet::new();
        for scope in &scopes {
            if scope.id.is_empty() || !ids.insert(&scope.id) {
                return Err(Error::Invalid("Invalid discovery scope"));
            }
        }
        for scope in scopes {
            if let Some(key) = &query.scope {
                if key != &scope.id {
                    continue;
                }
                let total = scope.documents.len();
                let docs: Vec<_> = scope
                    .documents
                    .iter()
                    .skip(query.offset)
                    .take(PAGE)
                    .map(|d| json!({"path":d.path(),"file":d.id(),"version":d.version()}))
                    .collect();
                return Ok(
                    json!({"snapshot":snapshot.id(),"provider":info.id,"scope":scope.id,
                    "items":docs,"total":total,"next":next(query.offset,PAGE,total)}),
                );
            }
            if !filter.is_empty()
                && !scope.label.to_lowercase().contains(&filter)
                && !info.label.to_lowercase().contains(&filter)
            {
                continue;
            }
            if total >= query.offset && items.len() < PAGE {
                items.push(json!({"provider":info.id,"method":info.label,"scope":scope.id,"label":scope.label,"inputs":scope.documents.len()}));
            }
            total += 1;
        }
    }
    if query.scope.is_some()
        || query
            .provider
            .as_deref()
            .is_some_and(|id| !methods.contains(id))
    {
        return Err(Error::Missing("Unknown system"));
    }
    Ok(
        json!({"snapshot":snapshot.id(),"items":items,"total":total,"next":next(query.offset,PAGE,total)}),
    )
}

/// A full small map or a compact inventory, never both.
#[derive(Serialize)]
pub struct Opening<'a> {
    #[serde(flatten)]
    view: View<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    index: Option<Value>,
}

fn workload_parents<'a>(graph: &'a Graph, info: &Info) -> BTreeSet<&'a str> {
    graph
        .links
        .iter()
        .filter(|link| {
            info.relations
                .iter()
                .any(|r| r.implementation && r.id == link.kind)
        })
        .map(|link| link.from.as_str())
        .collect()
}

fn summary(graph: Graph, info: &Info) -> Value {
    let parents = workload_parents(&graph, info);
    #[derive(Default)]
    struct Counts {
        incoming: usize,
        outgoing: usize,
        connections: usize,
    }
    let mut counts = BTreeMap::<&str, Counts>::new();
    let mut pairs = BTreeSet::new();
    for link in &graph.links {
        let first = pairs.insert((&link.from, &link.to));
        let from = counts.entry(&link.from).or_default();
        from.outgoing += 1;
        if first {
            from.connections += 1;
        }
        let to = counts.entry(&link.to).or_default();
        to.incoming += 1;
        if first && link.from != link.to {
            to.connections += 1;
        }
    }
    let nodes: BTreeMap<_, _> = graph
        .nodes
        .iter()
        .map(|(id, node)| {
            let count = counts.remove(id.as_str()).unwrap_or_default();
            let mut metadata = json!({
                "kind": node.kind, "label": node.label, "context": node.context,
                "incoming": count.incoming, "outgoing": count.outgoing,
                "connections": count.connections,
            });
            if parents.contains(id.as_str()) {
                metadata["has_workloads"] = json!(true);
            }
            if let Some(layer) = node.layer {
                metadata["layer"] = json!(layer);
            }
            (id, metadata)
        })
        .collect();
    json!({"nodes":nodes,"pairs":pairs.len(),"references":graph.links.len(),
        "connected":super::connected(Some(&graph)),
        "searchable":graph.links.iter().any(|link|link.lookup.is_some()),
        "unresolved":graph.unresolved,"omissions":graph.omissions})
}

/// Keep ordinary maps intact below the existing graph response limits.
pub fn open<'a>(
    snapshot: &'a Snapshot,
    registry: &[&dyn Provider],
    query: Query<'_>,
    compact: bool,
) -> Result<Opening<'a>, Error> {
    let mut view = project(snapshot, registry, query, INDEX)?;
    let full = Limits::default();
    let index = view
        .map
        .take_if(|g| compact || g.nodes.len() > full.nodes || g.links.len() > full.links)
        .map(|graph| {
            let info = view
                .providers
                .iter()
                .find(|info| info.id == view.provider)
                .expect("validated provider");
            summary(graph, info)
        });
    Ok(Opening { view, index })
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum Direction {
    In,
    Out,
    #[default]
    Both,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Selection {
    Groups,
    SourceLinks {
        links: BTreeMap<String, super::implementation::SavedSource>,
    },
    Implementations {
        focus: String,
    },
    Pairs {
        focus: Option<String>,
        #[serde(default)]
        direction: Direction,
        between: Option<[usize; 2]>,
    },
    References {
        from: String,
        to: String,
        locate: Option<Locator>,
    },
}

#[derive(Deserialize)]
struct Locator {
    path: String,
    kind: String,
    label: String,
}

/// The caller repeats the complete configuration for every detail request.
#[derive(Deserialize)]
pub struct Detail {
    #[serde(flatten)]
    selection: Selection,
    #[serde(default)]
    offset: usize,
    filter: Option<String>,
    /// An explicit partition of the visible participants. Missing IDs are hidden.
    groups: Option<BTreeMap<String, usize>>,
    #[serde(default)]
    hidden: BTreeSet<String>,
}

/// Resolve the query on the same immutable inputs without retaining transient settings.
pub fn read(
    snapshot: &Snapshot,
    registry: &[&dyn Provider],
    query: Query<'_>,
    detail: &Detail,
) -> Result<Value, Error> {
    let view = project(snapshot, registry, query, INDEX)?;
    let graph = view
        .map
        .ok_or(Error::Data(view.error.unwrap_or("No selected system")))?;
    let filter = detail.filter.as_deref().unwrap_or("all");
    let info = view
        .providers
        .iter()
        .find(|p| p.id == view.provider)
        .expect("validated provider");
    if filter != "all" && !info.relations.iter().any(|r| r.id == filter) {
        return Err(Error::Invalid("Unknown relationship type"));
    }
    let mut page = if let Selection::SourceLinks { links } = &detail.selection {
        if links.len() > INDEX.nodes {
            return Err(Error::Invalid("Too many service source links"));
        }
        let parents = workload_parents(&graph, info);
        let items: BTreeMap<_, _> = links
            .iter()
            .filter_map(|(id, link)| {
                if parents.contains(id.as_str()) {
                    return None;
                }
                let items = link.restore(snapshot, graph.nodes.get(id)?)?;
                Some((id, items))
            })
            .collect();
        json!({"items":items})
    } else {
        detail.page(&graph, info, filter)?
    };
    page["snapshot"] = json!(snapshot.id());
    page["provider"] = json!(view.provider);
    page["scope"] = json!(view.selected.map(|s| s.id));
    page["overlay"] = json!(view.overlay.map(|s| s.id));
    Ok(page)
}

impl Detail {
    fn page(&self, graph: &Graph, info: &Info, filter: &str) -> Result<Value, Error> {
        let node = |id: &str| {
            graph
                .nodes
                .get(id)
                .ok_or(Error::Missing("Unknown participant"))
        };
        // Implementation identity is independent of the diagram's visibility
        // and evidence filters. Count each destination once before paging.
        if let Selection::Implementations { focus } = &self.selection {
            node(focus)?;
            let mut candidates = BTreeMap::new();
            for link in &graph.links {
                if link.from == *focus
                    && info
                        .relations
                        .iter()
                        .any(|r| r.implementation && r.id == link.kind)
                {
                    candidates.insert(&link.to, link);
                }
            }
            let total = candidates.len();
            let items: Vec<_> = candidates
                .into_values()
                .skip(self.offset)
                .take(OCCURRENCES)
                .collect();
            return Ok(json!({
                "focus":focus, "items":items, "total":total,
                "previous":self.offset.saturating_sub(OCCURRENCES),
                "next":next(self.offset,OCCURRENCES,total)
            }));
        }
        let visible = |id: &str| {
            !self.hidden.contains(id) && self.groups.as_ref().is_none_or(|g| g.contains_key(id))
        };
        let links = graph.links.iter().filter(|l| {
            (filter == "all" || filter == l.kind) && visible(&l.from) && visible(&l.to)
        });
        let offset = self.offset;
        let partition = || {
            self.groups
                .as_ref()
                .ok_or(Error::Invalid("Missing group membership"))
        };
        if let Selection::References { from, to, locate } = &self.selection {
            let source = node(from)?;
            let target = node(to)?;
            let entries: Vec<_> = links.filter(|l| &l.from == from && &l.to == to).collect();
            let total = entries.len();
            let selected = if let Some(site) = locate {
                let mut hits = entries.iter().enumerate().filter(|(_, link)| {
                    link.source.path == site.path
                        && link.kind == site.kind
                        && link.label == site.label
                });
                let first = hits.next().map(|(i, _)| i);
                first.filter(|_| hits.next().is_none())
            } else {
                None
            };
            let start = selected.map_or(offset, |i| i / OCCURRENCES * OCCURRENCES);
            let items: Vec<_> = entries.iter().skip(start).take(OCCURRENCES).collect();
            return Ok(
                json!({"from":source,"to":target,"items":items,"total":total,"offset":start,"selected":selected,
                "next":next(start,OCCURRENCES,total)}),
            );
        }
        let mut pairs = BTreeMap::<_, usize>::new();
        let mut focused = None;
        if let Selection::Pairs { focus, between, .. } = &self.selection {
            focused = focus.as_deref().map(node).transpose()?;
            if between.is_some() {
                partition()?;
            }
        }
        for link in links {
            if let Selection::Pairs {
                focus,
                direction,
                between,
            } = &self.selection
            {
                if let Some(id) = focus {
                    let incoming = &link.to == id && !matches!(direction, Direction::Out);
                    let outgoing = &link.from == id && !matches!(direction, Direction::In);
                    if !incoming && !outgoing {
                        continue;
                    }
                }
                if let Some(wanted) = between {
                    let groups = partition()?;
                    if [groups[&link.from], groups[&link.to]] != *wanted {
                        continue;
                    }
                }
            }
            *pairs.entry((&link.from, &link.to)).or_default() += 1;
        }
        if matches!(self.selection, Selection::Groups) {
            let groups = partition()?;
            let mut totals = BTreeMap::<_, (usize, usize)>::new();
            for ((from, to), count) in pairs {
                let row = totals.entry((groups[from], groups[to])).or_default();
                row.0 += 1;
                row.1 += count;
            }
            let total = totals.len();
            let items: Vec<_> = totals.into_iter().skip(offset).take(PAGE)
                .map(|((from, to), (pairs, count))| {
                    json!({"from":from,"to":to,"pairs":pairs,"count":count})
                }).collect();
            return Ok(json!({"items":items,"total":total,"next":next(offset,PAGE,total)}));
        }
        let total = pairs.len();
        let items: Vec<_> = pairs
            .into_iter()
            .skip(offset)
            .take(PAGE)
            .map(|((from, to), count)| json!({"from":from,"to":to,"count":count}))
            .collect();
        Ok(json!({"items":items,"node":focused,"total":total,"next":next(offset,PAGE,total)}))
    }
}
