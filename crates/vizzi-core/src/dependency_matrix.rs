//! Source-backed dependency matrix for one captured observation.

use crate::{
    model::{Document, DocumentVersion, FileId, ModelError, Snapshot, SnapshotId},
    policy::Classification,
};
use serde::Serialize;
use std::collections::BTreeMap;
use tree_sitter::Parser;

mod references;
use references::{Rules, TargetMatch};

const PAGE_SIZE: usize = 32;
const MAX_PARSED_FILES: usize = 1024;
const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;
const CELL_SAMPLES: usize = 12;
const EXTRA_SAMPLES: usize = 1024;

/// Relationship admitted as a written reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Quoted C-family include.
    QuotedInclude,
    /// ECMAScript static import.
    EcmaImport,
    /// ECMAScript static re-export.
    EcmaExport,
    /// Python explicitly relative from-import.
    PythonRelative,
    /// Written Ruby relative require.
    RubyRelative,
    /// Rust external module declaration.
    RustModule,
    /// Rust literal source include.
    RustInclude,
}

/// A physical file or directory on both axes of the matrix.
#[derive(Debug, Serialize)]
pub struct Axis<'a> {
    /// Directory-relative label.
    pub label: &'a str,
    /// Captured files under this item.
    pub files: usize,
    /// Whether the label can be opened as a directory.
    pub directory: bool,
}

/// A located occurrence within the queried snapshot.
#[derive(Debug, Serialize)]
pub struct Evidence<'a> {
    /// Referencing path.
    pub source: &'a str,
    /// Captured target path.
    pub target: &'a str,
    /// Source file identity.
    pub file: &'a FileId,
    /// Captured document version.
    pub version: &'a DocumentVersion,
    /// One-based start line.
    pub line: usize,
    /// Relationship type.
    pub kind: Kind,
    /// Spelling in source.
    pub written: &'a str,
}

/// One populated cell in path-order coordinates.
#[derive(Debug, Serialize)]
pub struct Cell<'a> {
    /// Zero-based referencing axis.
    pub row: usize,
    /// Zero-based referenced axis.
    pub column: usize,
    /// Occurrences admitted into this cell.
    pub count: usize,
    /// Count of each observed relationship kind.
    pub kinds: BTreeMap<Kind, usize>,
    /// Whether this directed edge belongs to a cycle across displayed axes.
    pub cycle: bool,
    /// Bounded source samples in deterministic path and source order.
    pub evidence: Vec<Evidence<'a>>,
}

/// Evidence coverage for a source language on the displayed axes.
#[derive(Debug, Default, Serialize)]
pub struct Coverage {
    /// Files parsed without syntax recovery or reference truncation.
    pub scanned: usize,
    /// Files parsed with syntax recovery or reference truncation.
    pub partial: usize,
    /// Supported files excluded by source availability or admission limits.
    pub skipped: usize,
    /// Files outside the supported extraction rules.
    pub unsupported: usize,
    /// Written references with more than one captured candidate.
    pub ambiguous: usize,
    /// Written references without a supported captured target.
    pub unmatched: usize,
    /// Matched references whose target lies beyond the displayed axes.
    pub outside: usize,
}

/// Bounded matrix projection for an immutable observation.
#[derive(Debug, Serialize)]
pub struct Matrix<'a> {
    /// Exact observation used to project this result.
    pub snapshot: &'a SnapshotId,
    /// Path-ordered axes on the selected page.
    pub axes: Vec<Axis<'a>>,
    /// Dependency-first ordering of the same axes.
    pub order: Vec<usize>,
    /// Populated cells, indexed into the path order.
    pub cells: Vec<Cell<'a>>,
    /// Coverage by source classification on this page.
    pub coverage: BTreeMap<&'a str, Coverage>,
    /// Total available axes in the requested scope.
    pub total: usize,
    /// First axis shown on this page.
    pub offset: usize,
    /// Maximum axes per page.
    pub page_size: usize,
}

/// Projects the observed dependencies in a captured directory.
pub fn project<'a>(
    snapshot: &'a Snapshot,
    scope: &str,
    offset: usize,
) -> Result<Matrix<'a>, ModelError> {
    let prefix = scope_prefix(scope)?;
    let docs = snapshot.documents();
    let start = docs.partition_point(|doc| doc.path() < prefix.as_str());
    let available = &docs[start..];
    let end = available.partition_point(|doc| doc.path().starts_with(&prefix));
    if end == 0 && scope != "." {
        return Err(ModelError("Directory is absent from this capture".into()));
    }
    let prefix_length = prefix.len();
    let groups = available[..end].chunk_by(|a, b| {
        immediate_label(&a.path()[prefix_length..]) == immediate_label(&b.path()[prefix_length..])
    });
    let total = groups.clone().count();
    let last_offset = total.saturating_sub(1) / PAGE_SIZE * PAGE_SIZE;
    let offset = (offset / PAGE_SIZE * PAGE_SIZE).min(last_offset);
    let groups: Vec<_> = groups.skip(offset).take(PAGE_SIZE).collect();
    let axes: Vec<_> = groups
        .iter()
        .map(|files| {
            let name = immediate_label(&files[0].path()[prefix_length..]);
            Axis {
                label: name,
                files: files.len(),
                directory: files[0].path().len() > prefix.len() + name.len(),
            }
        })
        .collect();
    let positions: BTreeMap<_, _> = axes
        .iter()
        .enumerate()
        .map(|(index, axis)| (axis.label, index))
        .collect();
    let mut cells = BTreeMap::<(usize, usize), Cell>::new();
    let mut coverage = BTreeMap::<&str, Coverage>::new();
    let mut parser = Parser::new();
    let mut bytes = MAX_SOURCE_BYTES;
    let mut files = MAX_PARSED_FILES;
    let mut extra_samples = EXTRA_SAMPLES;
    for (row, group) in groups.into_iter().enumerate() {
        for doc in group {
            let coverage = coverage.entry(language(doc)).or_default();
            let Some(rules) = doc
                .classification()
                .assigned_language()
                .and_then(Rules::for_language)
            else {
                coverage.unsupported += 1;
                continue;
            };
            let Some(text) = doc
                .resident_source()
                .filter(|s| files > 0 && s.len() <= MAX_FILE_BYTES && s.len() <= bytes)
            else {
                coverage.skipped += 1;
                continue;
            };
            bytes -= text.len();
            files -= 1;
            let Some(tree) = rules.parse(&mut parser, text) else {
                coverage.skipped += 1;
                continue;
            };
            let scanned = rules.visit(&tree, text, |reference| {
                let target = match reference.captured_target(snapshot, doc.path()) {
                    TargetMatch::Matched(target) => target,
                    TargetMatch::Missing => {
                        coverage.unmatched += 1;
                        return;
                    }
                    TargetMatch::Ambiguous => {
                        coverage.ambiguous += 1;
                        return;
                    }
                };
                let Some(column) = target.strip_prefix(&prefix).and_then(|relative| {
                    let label = immediate_label(relative);
                    positions.get(label).copied()
                }) else {
                    coverage.outside += 1;
                    return;
                };
                let cell = cells.entry((row, column)).or_insert_with(|| Cell {
                    row,
                    column,
                    count: 0,
                    kinds: BTreeMap::new(),
                    cycle: false,
                    evidence: vec![],
                });
                cell.count += 1;
                *cell.kinds.entry(reference.kind).or_default() += 1;
                if cell.evidence.is_empty()
                    || (extra_samples > 0 && cell.evidence.len() < CELL_SAMPLES)
                {
                    extra_samples -= usize::from(!cell.evidence.is_empty());
                    cell.evidence.push(Evidence {
                        source: doc.path(),
                        target,
                        file: doc.id(),
                        version: doc.version(),
                        line: doc.lines(&reference.span).start,
                        kind: reference.kind,
                        written: reference.spelling,
                    });
                }
            });
            if scanned.is_break() || tree.root_node().has_error() {
                coverage.partial += 1;
            } else {
                coverage.scanned += 1;
            }
        }
    }
    let mut cells: Vec<_> = cells.into_values().collect();
    let order = dependencies_first(axes.len(), &mut cells);
    Ok(Matrix {
        snapshot: snapshot.id(),
        axes,
        order,
        cells,
        coverage,
        total,
        offset,
        page_size: PAGE_SIZE,
    })
}

fn scope_prefix(scope: &str) -> Result<String, ModelError> {
    if scope == "." {
        return Ok(String::new());
    }
    if scope.contains('\\') || scope.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return Err(ModelError("Expected a captured directory path".into()));
    }
    Ok(format!("{scope}/"))
}

fn immediate_label(path: &str) -> &str {
    path.split_once('/').map_or(path, |(label, _)| label)
}

fn dependencies_first(size: usize, cells: &mut [Cell<'_>]) -> Vec<usize> {
    let mut reaches = [0_u32; PAGE_SIZE];
    for cell in cells.iter() {
        reaches[cell.row] |= 1 << cell.column;
    }
    for via in 0..size {
        let targets = reaches[via];
        for row in &mut reaches[..size] {
            if *row & (1 << via) != 0 {
                *row |= targets;
            }
        }
    }
    for cell in cells {
        cell.cycle = cell.row != cell.column && reaches[cell.column] & (1 << cell.row) != 0;
    }
    let mut components = Vec::<(u32, u32)>::new();
    let mut assigned = 0;
    for axis in 0..size {
        if assigned & (1 << axis) == 0 {
            let mut component = 1 << axis;
            for (other, &targets) in reaches.iter().take(size).enumerate() {
                if reaches[axis] & (1 << other) != 0 && targets & (1 << axis) != 0 {
                    component |= 1 << other;
                }
            }
            assigned |= component;
            components.push((component, reaches[axis] & !component));
        }
    }
    let mut placed = 0;
    let mut order = Vec::with_capacity(size);
    while let Some(&(component, _)) = components
        .iter()
        .find(|&&(members, targets)| members & placed == 0 && targets & !placed == 0)
    {
        order.extend((0..size).filter(|&axis| component & (1 << axis) != 0));
        placed |= component;
    }
    order
}

fn language(document: &Document) -> &str {
    match document.classification() {
        Classification::Assigned { language, .. } => language,
        Classification::SourceOnly { language, .. } => language.as_deref().unwrap_or("unassigned"),
    }
}

#[cfg(test)]
mod tests;
