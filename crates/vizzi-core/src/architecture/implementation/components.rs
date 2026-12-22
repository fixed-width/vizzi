//! Structural maps for one explicit implementation. Cached coordinates never retain source.
mod boundaries;
mod build;
mod imports;
mod operation;
mod responsibilities;
use responsibilities::Responsibility;

use super::{Item, Root, declaration_item, file_item, position, source_language, target};
use crate::architecture::Lookup;
use crate::model::{Snapshot, SnapshotId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::{
    ops::Range,
    sync::{Arc, Mutex},
};

type Result<T> = std::result::Result<T, &'static str>;

fn type_kind(kind: &str) -> bool {
    matches!(
        kind,
        "interface"
            | "trait"
            | "class"
            | "type"
            | "record"
            | "enum"
            | "struct"
            | "union"
            | "typedef"
            | "alias"
            | "delegate"
            | "annotation"
    )
}

/// Selection plus an optional request to expand a group or an edge.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    roots: Vec<Root>,
    #[serde(default)]
    peers: Vec<Lookup>,
    #[serde(default)]
    by_declaration: bool,
    #[serde(default)]
    responsibilities: Vec<Responsibility>,
    detail: Option<Detail>,
    #[serde(default)]
    offset: usize,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Detail {
    Review {
        members: Vec<Root>,
    },
    Operation(operation::Request),
    Locations(operation::Location),
    Files {
        index: usize,
    },
    Declarations {
        index: usize,
    },
    Types {
        index: usize,
    },
    Occurrences {
        index: usize,
    },
    Entries {
        index: Option<usize>,
        category: Option<String>,
    },
    Exits {
        index: Option<usize>,
        category: Option<String>,
    },
}

/// One projection per workspace router. The host must still pin every request.
#[derive(Default)]
pub struct Catalog(Mutex<Option<Arc<Map>>>);

#[derive(Serialize)]
struct Map {
    snapshot: SnapshotId,
    #[serde(skip)]
    roots: Vec<Root>,
    #[serde(skip)]
    peers: Vec<Lookup>,
    by_declaration: bool,
    #[serde(skip)]
    responsibilities: Vec<Responsibility>,
    // A file can contribute declarations to multiple groups. Only its
    // default owner can represent positions outside those declarations.
    #[serde(skip)]
    file_owners: BTreeMap<usize, usize>,
    groups: Vec<Group>,
    edges: Vec<Edge>,
    coverage: Coverage,
}

#[derive(Serialize, Default, Clone, Copy)]
struct Coverage {
    files: usize,
    partial: usize,
    unavailable: usize,
    calls_limited: usize,
    imports_limited: usize,
    boundaries_limited: usize,
}

#[derive(Serialize)]
struct Group {
    label: String,
    basis: &'static str,
    explanation: &'static str,
    root: String,
    #[serde(serialize_with = "count")]
    files: Vec<usize>,
    #[serde(serialize_with = "count")]
    declarations: Vec<Member>,
    #[serde(serialize_with = "count")]
    types: Vec<Member>,
    #[serde(serialize_with = "count")]
    entries: Vec<boundaries::Point>,
    #[serde(serialize_with = "count")]
    exits: Vec<boundaries::Point>,
}

fn count<S: serde::Serializer, T>(
    items: &[T],
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    items.len().serialize(serializer)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Member {
    doc: usize,
    analysis: usize,
    ordinal: usize,
    index: usize,
}

impl Member {
    fn item(self, snapshot: &Snapshot) -> Item {
        let doc = &snapshot.documents()[self.doc];
        let analysis = &doc.analyses()[self.analysis];
        declaration_item(doc, self.index, analysis, &analysis.facts[self.ordinal])
    }
}

#[derive(Serialize)]
struct Edge {
    from: usize,
    to: Option<usize>,
    kind: &'static str,
    explanation: &'static str,
    #[serde(rename = "count", serialize_with = "count")]
    sites: Vec<Occurrence>,
}

struct Occurrence {
    target_file: Option<usize>,
    doc: usize,
    span: Range<usize>,
    spelling: String,
    terminal: Option<String>,
    target: Option<Member>,
    caller: Option<Member>,
    alternatives: Vec<Member>,
    additional: usize,
    classified: bool,
}

#[derive(Serialize)]
struct Row {
    source: Item,
    target: Option<Item>,
    #[serde(skip_serializing_if = "Option::is_none")]
    boundary: Option<boundaries::Evidence>,
}

#[derive(Serialize)]
struct Page {
    snapshot: SnapshotId,
    #[serde(skip_serializing_if = "Option::is_none")]
    coverage: Option<Coverage>,
    matching: usize,
    previous: usize,
    next: Option<usize>,
    items: Vec<Row>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    categories: BTreeMap<&'static str, usize>,
}

/// Summary or a bounded page of the exact contributing source occurrences.
#[derive(Serialize)]
#[serde(transparent)]
pub struct Reply(Body);

#[derive(Serialize)]
#[serde(untagged)]
enum Body {
    Overview(Arc<Map>),
    Review(responsibilities::Review),
    Details(Page),
    Operation(operation::Trace),
    Locations(operation::Locations),
}

impl Catalog {
    /// Reuse an index only for exactly the same source selection and grouping.
    pub fn read(&self, snapshot: &Snapshot, query: &Query) -> Result<Reply> {
        let cached = self.0.lock().ok().and_then(|slot| {
            slot.as_ref()
                .filter(|map| {
                    map.snapshot == *snapshot.id()
                        && map.roots == query.roots
                        && map.peers == query.peers
                        && map.by_declaration == query.by_declaration
                        && map.responsibilities == query.responsibilities
                })
                .cloned()
        });
        let map = if let Some(map) = cached {
            map
        } else {
            let map = Arc::new(build::project(snapshot, query)?);
            if let Ok(mut slot) = self.0.lock() {
                *slot = Some(map.clone());
            }
            map
        };
        let Some(detail) = query.detail.as_ref() else {
            return Ok(Reply(Body::Overview(map)));
        };
        let mut page = match *detail {
            Detail::Review { ref members } => {
                return responsibilities::review(snapshot, &map, members)
                    .map(|result| Reply(Body::Review(result)));
            }
            Detail::Locations(ref location) => {
                return operation::locate(snapshot, &map, location)
                    .map(|locations| Reply(Body::Locations(locations)));
            }
            Detail::Operation(ref request) => {
                return operation::follow(snapshot, &map, request)
                    .map(|trace| Reply(Body::Operation(trace)));
            }
            Detail::Entries {
                index,
                ref category,
            }
            | Detail::Exits {
                index,
                ref category,
            } => boundaries::page(
                snapshot,
                &map.groups,
                index,
                matches!(detail, Detail::Entries { .. }),
                category.as_deref(),
                query.offset,
            )?,
            Detail::Occurrences { index } => {
                let edge = map
                    .edges
                    .get(index)
                    .ok_or("Unknown component relationship")?;
                Page::new(snapshot, &edge.sites, query.offset, |site| {
                    let doc = &snapshot.documents()[site.doc];
                    let (site_ref, column) = position(doc, &site.span);
                    Row {
                        boundary: None,
                        source: Item::Reference {
                            site: site_ref,
                            column,
                            spelling: site.spelling.clone(),
                        },
                        target: site.target.map(|member| member.item(snapshot)),
                    }
                })
            }
            Detail::Files { index } => {
                let group = map.groups.get(index).ok_or("Unknown component")?;
                Page::new(snapshot, &group.files, query.offset, |&i| {
                    let doc = &snapshot.documents()[i];
                    Row {
                        boundary: None,
                        source: file_item(
                            doc,
                            source_language(doc).expect("selected source"),
                            target(doc),
                        ),
                        target: None,
                    }
                })
            }
            Detail::Declarations { index } | Detail::Types { index } => {
                let group = map.groups.get(index).ok_or("Unknown component")?;
                let members = if matches!(detail, Detail::Types { .. }) {
                    &group.types
                } else {
                    &group.declarations
                };
                Page::new(snapshot, members, query.offset, |member| Row {
                    boundary: None,
                    source: member.item(snapshot),
                    target: None,
                })
            }
        };
        // The service inspector needs coverage to distinguish one known
        // start from one surviving a partial scan, without loading the graph.
        if matches!(detail, Detail::Entries { .. }) {
            page.coverage = Some(map.coverage);
        }
        Ok(Reply(Body::Details(page)))
    }
}

impl Page {
    fn new<T>(snapshot: &Snapshot, entries: &[T], offset: usize, row: impl Fn(&T) -> Row) -> Self {
        let offset = offset.min(entries.len());
        let end = (offset + super::PAGE).min(entries.len());
        Self {
            coverage: None,
            categories: BTreeMap::new(),
            snapshot: snapshot.id().clone(),
            matching: entries.len(),
            previous: offset.saturating_sub(super::PAGE),
            next: (end < entries.len()).then_some(end),
            items: entries[offset..end].iter().map(row).collect(),
        }
    }
}
