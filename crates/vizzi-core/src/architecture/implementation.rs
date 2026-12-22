//! Paged implementation choices over captured source and bounded manifest reads.
pub mod components;

use super::{Site, programs};
use crate::{
    model::{
        Coverage, Document, DocumentVersion, EntityId, FileId, Snapshot, SnapshotId, SourceEncoding,
    },
    policy::{Classification, SourceOnlyReason},
    query::LandmarkKind,
};
use serde::{Deserialize, Serialize};

const PAGE: usize = 32;

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Folders,
    Files,
    Targets,
    Declarations,
}

#[derive(Clone, Deserialize, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
enum Root {
    Folder {
        folder: String,
    },
    File {
        file: FileId,
        version: DocumentVersion,
        entity: Option<EntityId>,
    },
}

/// Empty roots search the whole capture. Overlapping roots form a union.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    kind: Kind,
    #[serde(default)]
    include_support: bool,
    #[serde(default)]
    roots: Vec<Root>,
    #[serde(default)]
    filter: String,
    #[serde(default)]
    offset: usize,
}

/// A target is an entry file recognized by Browse. Its build status is unknown.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum Item {
    Folder {
        path: String,
    },
    File {
        file: FileId,
        version: DocumentVersion,
        path: String,
        encoding: SourceEncoding,
        line: Option<usize>,
        language: String,
        target: Option<&'static str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        purpose: Option<&'static str>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        evidence: Vec<super::Evidence>,
    },
    Reference {
        #[serde(flatten)]
        site: Site,
        column: usize,
        spelling: String,
    },
    Declaration {
        #[serde(flatten)]
        site: Site,
        column: usize,
        declaration_line: usize,
        language: String,
        name: String,
        name_truncated: bool,
        kind: String,
        kind_truncated: bool,
        entity: EntityId,
    },
}

/// Bounded matches with coverage of the selected source before text filtering.
#[derive(Serialize)]
pub struct Page {
    snapshot: SnapshotId,
    files: usize,
    partial: usize,
    unavailable: usize,
    hidden_support: usize,
    target_omissions: usize,
    matching: usize,
    items: Vec<Item>,
    previous: usize,
    next: Option<usize>,
}

impl Page {
    fn add(&mut self, offset: usize, item: impl FnOnce() -> Item) {
        if self.matching >= offset {
            if self.items.len() < PAGE {
                self.items.push(item());
            } else {
                self.next = Some(offset + PAGE);
            }
        }
        self.matching += 1;
    }
}

pub(super) fn source_language(doc: &Document) -> Option<&str> {
    match doc.classification() {
        Classification::Assigned { language, .. } => Some(language),
        Classification::SourceOnly {
            language, reason, ..
        } if *reason == SourceOnlyReason::AnalyzerUnavailable
            || doc.classification().is_c_family() =>
        {
            Some(language.as_deref().unwrap_or("source only"))
        }
        _ => None,
    }
}

pub(super) fn target(doc: &Document) -> Option<&'static str> {
    (LandmarkKind::for_document(doc) == Some(LandmarkKind::EntryPoint)).then(|| {
        if doc.analyses().iter().any(|a| a.has_entry_point) {
            "Entry point in captured syntax"
        } else {
            "Entry module filename"
        }
    })
}

// The browser persists coordinates only. Reconstruct every display field
// from the current capture and reject a partially missing selection as a unit.
#[derive(Deserialize)]
pub(super) struct SavedSource {
    declaration: FileId,
    roots: Vec<Root>,
}

impl SavedSource {
    pub(super) fn restore(&self, snapshot: &Snapshot, node: &super::Node) -> Option<Vec<Item>> {
        if self.declaration != node.source.file || !(1..=16).contains(&self.roots.len()) {
            return None;
        }
        self.roots
            .iter()
            .map(|root| root.restore(snapshot))
            .collect()
    }
}

impl Root {
    fn restore(&self, snapshot: &Snapshot) -> Option<Item> {
        match self {
            Self::Folder { folder } => self.valid(snapshot).then(|| Item::Folder {
                path: folder.clone(),
            }),
            Self::File {
                file,
                version,
                entity,
            } => {
                let doc = snapshot.file(file.as_str())?;
                let language = source_language(doc)?;
                if doc.version() != version {
                    return None;
                }
                let Some(entity) = entity else {
                    return Some(file_item(doc, language, target(doc)));
                };
                let index = doc.entity_position(entity.as_str())?;
                let (analysis, fact) = doc
                    .analyses()
                    .iter()
                    .flat_map(|a| a.facts.iter().map(move |f| (a, f)))
                    .nth(index)?;
                Some(declaration_item(doc, index, analysis, fact))
            }
        }
    }

    fn valid(&self, snapshot: &Snapshot) -> bool {
        match self {
            Self::Folder { folder } => {
                let prefix = if folder == "." {
                    String::new()
                } else {
                    format!("{folder}/")
                };
                let docs = snapshot.documents();
                let start = docs.partition_point(|d| d.path() < prefix.as_str());
                docs[start..]
                    .iter()
                    .take_while(|d| d.path().starts_with(&prefix))
                    .any(|d| source_language(d).is_some())
            }
            Self::File {
                file,
                version,
                entity,
            } => snapshot.file(file.as_str()).is_some_and(|doc| {
                source_language(doc).is_some()
                    && doc.version() == version
                    && entity.as_ref().is_none_or(|id| {
                        doc.analyses()
                            .iter()
                            .any(|a| a.facts.iter().any(|f| doc.entity_id(a, f) == *id))
                    })
            }),
        }
    }

    fn includes(&self, doc: &Document) -> bool {
        match self {
            Self::Folder { folder } => {
                folder == "."
                    || doc
                        .path()
                        .strip_prefix(folder)
                        .is_some_and(|s| s.starts_with('/'))
            }
            Self::File { file, .. } => doc.id() == file,
        }
    }
}

fn membership<'a>(roots: &'a [Root], doc: &Document) -> Option<(bool, Vec<&'a str>)> {
    let mut selected = Vec::new();
    for root in roots.iter().filter(|root| root.includes(doc)) {
        match root {
            Root::File {
                entity: Some(id), ..
            } => selected.push(id.as_str()),
            _ => return Some((true, Vec::new())),
        }
    }
    (roots.is_empty() || !selected.is_empty()).then_some((roots.is_empty(), selected))
}

fn file_item(doc: &Document, language: &str, target: Option<&'static str>) -> Item {
    Item::File {
        file: doc.id().clone(),
        version: doc.version().clone(),
        path: doc.path().into(),
        encoding: doc.encoding(),
        line: (doc.captured().line_count() > 0).then_some(1),
        language: language.into(),
        target,
        evidence: vec![],
        purpose: None,
    }
}

fn position(doc: &Document, span: &std::ops::Range<usize>) -> (Site, usize) {
    let line = doc.lines(span).start;
    let range = doc
        .captured()
        .line_range(line)
        .expect("validated source span");
    (Site::at(doc, line), span.start - range.start)
}

fn declaration_item(
    doc: &Document,
    index: usize,
    analysis: &crate::model::Analysis,
    fact: &crate::model::Fact,
) -> Item {
    let entry = doc.entry(index).expect("captured declaration ordinal");
    let (site, column) = position(doc, fact.name_span.as_ref().unwrap_or(&fact.span));
    Item::Declaration {
        site,
        column,
        declaration_line: entry.start_line,
        name: entry.name,
        name_truncated: entry.name_truncated,
        kind: entry.kind,
        kind_truncated: entry.kind_truncated,
        language: analysis.context.language.clone(),
        entity: entry.id,
    }
}

/// Project paths, execution landmarks or declarations without invoking project tools.
pub fn select(snapshot: &Snapshot, query: &Query) -> Result<Page, &'static str> {
    if query.filter.len() > 256 || query.roots.len() > 16 {
        return Err("Choose up to 16 roots and use a filter of at most 256 bytes.");
    }
    if !query.roots.iter().all(|root| root.valid(snapshot)) {
        return Err("Choose captured source folders, files or declarations from this capture.");
    }

    let manifests = if query.kind == Kind::Targets {
        programs::Manifests::read(snapshot)?
    } else {
        Default::default()
    };
    let mut page = Page {
        hidden_support: 0,
        target_omissions: manifests.omissions,
        snapshot: snapshot.id().clone(),
        files: 0,
        partial: 0,
        unavailable: 0,
        matching: 0,
        items: Vec::new(),
        previous: query.offset.saturating_sub(PAGE),
        next: None,
    };
    let filter = query.filter.to_lowercase();
    let matches = |s: &str| filter.is_empty() || s.to_lowercase().contains(&filter);
    let mut previous = "";
    let offset = query.offset;
    for doc in snapshot.documents() {
        let Some(language) = source_language(doc) else {
            continue;
        };
        let Some((whole, selected)) = membership(&query.roots, doc) else {
            continue;
        };
        page.files += 1;
        if doc
            .analyses()
            .iter()
            .any(|a| a.coverage == Coverage::Partial)
        {
            page.partial += 1;
        } else if !doc
            .analyses()
            .iter()
            .any(|a| a.coverage == Coverage::Syntax)
        {
            page.unavailable += 1;
        }

        let path = doc.path();
        match query.kind {
            Kind::Folders => {
                // Descendants are contiguous in a path-sorted snapshot.
                if previous.is_empty() && matches(".") {
                    page.add(offset, || Item::Folder { path: ".".into() });
                }
                for (index, _) in path.match_indices('/') {
                    let folder = &path[..index];
                    if !previous.starts_with(&path[..=index]) && matches(folder) {
                        page.add(offset, || Item::Folder {
                            path: folder.into(),
                        });
                    }
                }
                previous = path;
            }
            Kind::Files => {
                if matches(path) {
                    page.add(offset, || file_item(doc, language, target(doc)));
                }
            }
            Kind::Targets => {
                if !whole || !matches(path) {
                    continue;
                }
                let Some(reason) = programs::entry(doc).or_else(|| {
                    manifests
                        .paths
                        .contains_key(path)
                        .then_some("Declared binary path")
                }) else {
                    continue;
                };
                let purpose = programs::support(path);
                if purpose.is_some() && !query.include_support {
                    page.hidden_support += 1;
                    continue;
                }
                page.add(offset, || Item::File {
                    file: doc.id().clone(),
                    version: doc.version().clone(),
                    path: path.into(),
                    encoding: doc.encoding(),
                    line: doc
                        .analyses()
                        .iter()
                        .find_map(|a| a.entry_candidate_line)
                        .or_else(|| (doc.captured().line_count() > 0).then_some(1)),
                    language: language.into(),
                    target: Some(reason),
                    purpose,
                    evidence: manifests.evidence(path),
                });
            }
            Kind::Declarations => {
                let path_matches = matches(path);
                let facts = doc
                    .analyses()
                    .iter()
                    .flat_map(|analysis| analysis.facts.iter().map(move |fact| (analysis, fact)));
                for (index, (analysis, fact)) in facts.enumerate() {
                    if !path_matches && !matches(&fact.name) {
                        continue;
                    }
                    if !whole && !selected.contains(&doc.entity_id(analysis, fact).as_str()) {
                        continue;
                    }
                    page.add(offset, || declaration_item(doc, index, analysis, fact));
                }
            }
        }
    }
    Ok(page)
}
