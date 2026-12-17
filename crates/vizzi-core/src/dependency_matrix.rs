//! Source-backed dependency matrix for one captured observation.

use crate::{
    model::{Document, DocumentVersion, FileId, ModelError, Snapshot, SnapshotId},
    policy::{Classification, SourceOnlyReason},
};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
mod cargo;
mod evidence;
mod go;
mod references;
mod scan;
mod semantic;
use evidence::EvidenceBuilder;
pub use evidence::{
    CoverageIndex, CoverageLocation, CoverageReason, CoverageRecord, EvidenceCursor, EvidenceIndex,
    IndexPool, Occurrence, PageIndexes,
};
use references::{MAX_REFERENCES, Rules, TargetMatch};
pub use scan::{MatrixScans, ScanCacheLimits};
use scan::{PageScan, ScanCache};

const PAGE_SIZE: usize = 32;
const DEFAULT_SEMANTIC_POSITIONS: usize = 256;
const MAX_PARSED_FILES: usize = 1024;
const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;
const CELL_SAMPLES: usize = 12;
const EXTRA_SAMPLES: usize = 1024;

/// Use the same language assignments for both on-demand dependency views.
pub(crate) fn source_grammar(doc: &Document) -> Option<tree_sitter::Language> {
    semantic::LanguageRules::for_document(doc).map(|rule| rule.grammar())
}

/// Resolve written occurrences before any grouping into matrix axes or cells.
pub(crate) struct SourceReferences<'a> {
    snapshot: &'a Snapshot,
    go: go::Imports<'a>,
}

impl<'a> SourceReferences<'a> {
    pub(crate) fn new(snapshot: &'a Snapshot) -> Self {
        Self {
            snapshot,
            go: go::Imports::new(snapshot),
        }
    }

    fn resolve(
        &mut self,
        doc: &Document,
        reference: &references::Reference,
        text: &str,
    ) -> TargetMatch<'a> {
        if reference.kind == Kind::GoImport {
            self.go.target(doc.path(), reference.spelling(text))
        } else {
            reference.captured_target(self.snapshot, doc.path(), text)
        }
    }

    /// Returns whether the scan was complete. Unresolved or ambiguous paths have no target.
    pub(crate) fn visit(
        &mut self,
        doc: &Document,
        tree: &tree_sitter::Tree,
        text: &str,
        mut visit: impl FnMut(Kind, std::ops::Range<usize>, Option<&str>),
    ) -> bool {
        let Some(written) = doc
            .classification()
            .assigned_language()
            .and_then(Rules::for_language)
            .and_then(|rule| rule.scan(tree, text, &|| false))
        else {
            return false;
        };
        for reference in &written.items {
            let target = self.resolve(doc, reference, text);
            visit(
                reference.kind,
                reference.span.clone(),
                match target {
                    TargetMatch::Matched(path) => Some(path),
                    _ => None,
                },
            );
        }
        !written.truncated && !written.recovered
    }
}

/// How interactive dependency analysis continues after the initial grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ScanMode {
    /// Visit all eligible files in bounded batches, including other root pages.
    #[default]
    Project,
    /// Use only the requested page and the fixed follow-up budget.
    Page,
}

/// Coverage and display limits for a workspace's Dependency matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct MatrixLimits {
    /// Scope and scheduling policy for interactive scans.
    pub scan: ScanMode,
    /// Maximum code-file size in KiB. Manifest limits are independent.
    pub max_file_kib: usize,
    /// Explicit per-file position limit. An omitted limit follows the scan mode.
    pub semantic_positions_per_file: Option<usize>,
    /// Maximum number of external dependency columns displayed on each page.
    pub external_columns: usize,
}

impl Default for MatrixLimits {
    fn default() -> Self {
        Self {
            scan: ScanMode::Project,
            max_file_kib: MAX_FILE_BYTES / 1024,
            semantic_positions_per_file: None,
            external_columns: 64,
        }
    }
}

impl MatrixLimits {
    /// Check the same file allowance used by native launch and session overrides.
    pub fn validate(self) -> Result<Self, &'static str> {
        if !(1..=32768).contains(&self.max_file_kib) {
            return Err("max-file-kib must be between 1 and 32768");
        }
        if self
            .semantic_positions_per_file
            .is_some_and(|value| i64::try_from(value).is_err())
            || i64::try_from(self.external_columns).is_err()
        {
            return Err("Scan limits must fit in a TOML integer");
        }
        Ok(self)
    }

    fn positions(self) -> usize {
        self.semantic_positions_per_file.unwrap_or(match self.scan {
            ScanMode::Project => usize::MAX,
            ScanMode::Page => DEFAULT_SEMANTIC_POSITIONS,
        })
    }
}

/// Relationship admitted as a written reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
    /// Explicit local Cargo path dependency declared in a captured manifest.
    CargoPath,
    /// Written Go import matched to a captured package directory.
    GoImport,
    /// Java type position resolved by the configured language server.
    JavaType,
    /// Java call resolved by the configured language server.
    JavaCall,
    /// C# type position resolved by the configured language server.
    CSharpType,
    /// C# call resolved by the configured language server.
    CSharpCall,
    /// Written call resolved by the configured language server.
    ResolvedCall,
    /// Written import or module declaration resolved by the configured language server.
    ResolvedImport,
    /// Include directive resolved by the configured language server.
    ResolvedInclude,
    /// Type or constant position resolved by the configured language server.
    ResolvedType,
}

impl Kind {
    /// Label shown and matched by the source evidence inspector.
    pub fn label(self) -> &'static str {
        match self {
            Self::QuotedInclude => "Quoted include, relative path match",
            Self::EcmaImport => "Static import, explicit path match",
            Self::EcmaExport => "Static re-export, explicit path match",
            Self::PythonRelative => "Relative Python import",
            Self::RubyRelative => "Written Ruby require_relative",
            Self::RustModule => "Rust module-file candidate",
            Self::RustInclude => "Literal Rust include!",
            Self::CargoPath => "Declared Cargo path dependency",
            Self::GoImport => "Written Go import, captured package match",
            Self::JavaType => "Java type or import, language-server definition",
            Self::JavaCall => "Java call, language-server definition",
            Self::CSharpType => "C# type or import, language-server definition",
            Self::CSharpCall => "C# call, language-server definition",
            Self::ResolvedCall => "Call, language-server definition",
            Self::ResolvedImport => "Import or module, language-server definition",
            Self::ResolvedInclude => "Include, language-server definition",
            Self::ResolvedType => "Type or constant, language-server definition",
        }
    }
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
    /// Captured source identity for a file axis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<AxisSource<'a>>,
}

/// Source browser destination for an individual captured file.
#[derive(Debug, Serialize)]
pub struct AxisSource<'a> {
    /// Source file identity.
    pub file: &'a FileId,
    /// Captured document version.
    pub version: &'a DocumentVersion,
}

/// One verified external package, library or source origin on the destination axis.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct ExternalColumn {
    /// Opaque identity of the provider-admitted origin.
    pub id: String,
    /// Display name of the package or library.
    pub label: String,
    /// Version when available from the provider's source metadata.
    pub version: Option<String>,
    /// Language family of the origin.
    pub language: String,
}

/// A verified external location admitted for matrix evidence.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct ExternalTarget {
    /// Dependency origin used to group destinations.
    pub column: ExternalColumn,
    /// Member name relative to its origin.
    pub path: String,
}

/// A located occurrence within the queried snapshot.
#[derive(Debug, Serialize)]
pub struct Evidence<'a> {
    /// Referencing path.
    pub source: &'a str,
    /// Captured target path.
    pub target: Cow<'a, str>,
    /// Source file identity.
    pub file: &'a FileId,
    /// Captured document version.
    pub version: &'a DocumentVersion,
    /// One-based start line.
    pub line: usize,
    /// Relationship type.
    pub kind: Kind,
    /// Spelling in source.
    pub written: Cow<'a, str>,
    /// Provider context for verified semantic evidence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_context: Option<Cow<'a, str>>,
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
    /// Number of searchable locations when the page could only retain a prefix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indexed: Option<usize>,
    /// Count of each observed relationship kind.
    pub kinds: BTreeMap<Kind, usize>,
    /// Whether this directed edge belongs to a cycle across displayed axes.
    pub cycle: bool,
    /// Bounded source samples in deterministic path and source order.
    pub evidence: Vec<Evidence<'a>>,
    #[serde(skip)]
    occurrences: Vec<Occurrence>,
}

/// Evidence coverage for a source language on the displayed axes.
#[derive(Debug, Default, Serialize)]
pub struct Coverage {
    /// Files that completed the available scans and selected lookups.
    pub scanned: usize,
    /// Files with some analysis and a known gap in scanning or lookup coverage.
    pub partial: usize,
    /// Supported files excluded by source availability or admission limits.
    pub skipped: usize,
    /// Source files outside the supported extraction rules.
    pub unsupported: usize,
    /// Documentation, project metadata and other files captured for browsing.
    pub browse_only: usize,
    /// Written references with more than one captured candidate.
    pub ambiguous: usize,
    /// Written references without a supported captured target.
    pub unmatched: usize,
    /// Written positions for which semantic lookup returned no captured destination.
    pub semantic_unmatched: usize,
    /// External destinations without a verified, displayed matrix column.
    pub external: usize,
    /// Semantic positions for which the provider could not answer.
    pub unavailable: usize,
    /// Selected semantic positions whose lookups did not run.
    pub deferred: usize,
    /// Matched references whose target lies beyond the displayed axes.
    pub outside: usize,
    /// Files above the matrix's source size limit.
    pub file_size_limited: usize,
    /// Smallest KiB setting that admits all oversized code files seen here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub largest_skipped_code_kib: Option<usize>,
    /// Files excluded by the syntax scan budget.
    pub syntax_scan_limited: usize,
    /// Files excluded by the semantic scan budget.
    pub semantic_scan_limited: usize,
    /// Files with syntax references beyond the per-file limit.
    pub syntax_reference_limited: usize,
    /// Files with semantic positions beyond the per-file limit.
    pub semantic_position_limited: usize,
    /// Semantic syntax anchors excluded by the span-size limit.
    pub semantic_span_limited: usize,
    /// Lookups deferred by the per-language request limit.
    pub language_lookup_limited: usize,
    /// Lookups deferred by the per-page request limit.
    pub page_lookup_limited: usize,
    /// Lookups deferred by the per-language time allowance.
    pub lookup_time_limited: usize,
    /// Verified references whose external origin does not fit on the page.
    pub external_column_limited: usize,
}

/// Bounded matrix projection for an immutable observation.
#[derive(Debug, Serialize)]
pub struct Matrix<'a> {
    /// Some locations could not be indexed. Counts still cover every scanned batch.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub details_limited: bool,
    /// Exact observation used to project this result.
    pub snapshot: &'a SnapshotId,
    /// Path-ordered axes on the selected page.
    pub axes: Vec<Axis<'a>>,
    /// Destination-only columns indexed immediately after the repository axes.
    pub external_columns: Vec<ExternalColumn>,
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
    /// Paged evidence for counted occurrences, kept outside the grid response.
    #[serde(skip)]
    pub evidence_index: EvidenceIndex,
    /// Paged locations for coverage gaps, kept outside the grid response.
    #[serde(skip)]
    pub coverage_index: CoverageIndex,
}

/// Outcome of resolving one captured semantic position.
#[derive(Clone)]
pub enum SemanticTarget {
    /// Exactly one captured file.
    Captured {
        /// Normalized path in the supplied snapshot.
        path: String,
        /// Provider and project context for the result.
        context: String,
    },
    /// Unique, verified destination in an external origin.
    NamedExternal {
        /// External origin and reported member.
        target: ExternalTarget,
        /// Provider and project context for the result.
        context: String,
    },
    /// Reported destinations lie outside the snapshot and have no verified origin.
    External,
    /// Competing destinations could not be resolved to one captured file.
    Ambiguous,
    /// No destination was returned.
    Unmatched,
    /// Captured source needed to validate an answer failed to load.
    SourceUnavailable,
    /// The provider could not answer.
    Unavailable,
    /// The selected lookup did not run.
    Deferred(DeferredReason),
}

/// Why a selected semantic lookup did not run.
#[derive(Clone, Copy)]
pub enum DeferredReason {
    /// The request limit for the source language was reached.
    LanguageRequests,
    /// The request limit for the page was reached.
    PageRequests,
    /// Selected for the ongoing scan, after the displayed preview.
    PreviewPending,
    /// The lookup time allowance for the source language was reached.
    LanguageTime,
    /// An earlier lookup failed for the source language.
    ProviderFailure,
    /// The query was cancelled or its analysis context changed.
    Interrupted,
}

/// Resolves captured byte positions for a matrix projection.
pub trait SemanticResolver {
    /// Whether a provider includes this document in its analysis scope.
    fn supports(&self, document: &Document) -> bool;
    /// Starts a batch within a multi-batch projection.
    fn begin_batch(&mut self, _processed: usize, _total: usize) {}
    /// Reports the number of selected positions in the current batch.
    fn positions_selected(&mut self, _count: usize) {}
    /// Prepares reuse for the current selection before processing its cache misses.
    fn prepare(&mut self, _positions: &mut dyn Iterator<Item = (&Document, usize)>) {}
    /// Resolves a position in the current source capture.
    fn resolve(&mut self, document: &Document, byte: usize) -> SemanticTarget;
}

/// Projects syntax-based dependencies in a captured directory.
pub fn project<'a>(
    snapshot: &'a Snapshot,
    scope: &str,
    offset: usize,
) -> Result<Matrix<'a>, ModelError> {
    project_with_semantics(snapshot, scope, offset, None)
}

/// Projects dependencies using syntax and optional captured-source semantic analysis.
pub fn project_with_semantics<'a>(
    snapshot: &'a Snapshot,
    scope: &str,
    offset: usize,
    semantics: Option<&mut dyn SemanticResolver>,
) -> Result<Matrix<'a>, ModelError> {
    MatrixProjector::default().project(snapshot, scope, offset, semantics)
}

enum Projection<'a> {
    Prepare(&'a dyn Fn(&Document) -> bool),
    Initial(Option<&'a mut dyn SemanticResolver>),
    Expanded(Option<&'a mut dyn SemanticResolver>),
}

/// Projects dependency matrix pages with bounded reuse of written references.
#[derive(Default)]
pub struct MatrixProjector {
    scans: Arc<ScanCache>,
    limits: MatrixLimits,
}

impl MatrixProjector {
    /// Creates a projector with the given workspace limits.
    pub fn new(limits: MatrixLimits) -> Self {
        Self::with_cache_limits(limits, ScanCacheLimits::default())
    }

    /// Creates a projector with independently configured scan retention.
    pub fn with_cache_limits(limits: MatrixLimits, cache: ScanCacheLimits) -> Self {
        Self {
            scans: Arc::new(ScanCache::new(cache)),
            limits,
        }
    }

    /// Project another tab's policy within the same bounded scan caches.
    pub fn with_limits(&self, limits: MatrixLimits) -> Self {
        Self {
            scans: self.scans.clone(),
            limits,
        }
    }

    /// Returns the limits used for every page in this projector.
    pub fn limits(&self) -> MatrixLimits {
        self.limits
    }

    /// Restores compatible scans before projecting pages on a newly opened workspace.
    pub fn restore_scans(&self, scans: MatrixScans) {
        self.scans.restore(scans, self.limits.positions());
    }

    /// Exports the scans admitted to the current projector, including restored scans.
    pub fn retained_scans(&self) -> Option<MatrixScans> {
        self.scans.retained(self.limits.positions())
    }

    /// Exports the bounded scan cache if it has changed since the last checkpoint.
    pub fn take_scan_checkpoint(&self) -> Option<MatrixScans> {
        self.scans.checkpoint(self.limits.positions())
    }

    /// Projects a page from an immutable observation.
    pub fn project<'a>(
        &self,
        snapshot: &'a Snapshot,
        scope: &str,
        offset: usize,
        semantics: Option<&mut dyn SemanticResolver>,
    ) -> Result<Matrix<'a>, ModelError> {
        self.project_cancellable(snapshot, scope, offset, semantics, &|| false)?
            .ok_or_else(|| {
                ModelError("Uncancelled dependency matrix projection was interrupted".into())
            })
    }

    /// Projects a page, returning `None` if cancellation interrupts the query.
    pub fn project_cancellable<'a>(
        &self,
        snapshot: &'a Snapshot,
        scope: &str,
        offset: usize,
        semantics: Option<&mut dyn SemanticResolver>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Matrix<'a>>, ModelError> {
        self.project_with(
            snapshot,
            scope,
            offset,
            Projection::Initial(semantics),
            cancelled,
        )
    }

    /// Completes an interactive page, preserving the original axes across batches.
    pub fn project_expanded_cancellable<'a>(
        &self,
        snapshot: &'a Snapshot,
        scope: &str,
        offset: usize,
        semantics: Option<&mut dyn SemanticResolver>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Matrix<'a>>, ModelError> {
        self.project_with(
            snapshot,
            scope,
            offset,
            Projection::Expanded(semantics),
            cancelled,
        )
    }

    /// Projects source evidence and prepares positions for a subsequent enrichment.
    pub fn project_source_cancellable<'a>(
        &self,
        snapshot: &'a Snapshot,
        scope: &str,
        offset: usize,
        supports: &dyn Fn(&Document) -> bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Matrix<'a>>, ModelError> {
        self.project_with(
            snapshot,
            scope,
            offset,
            Projection::Prepare(supports),
            cancelled,
        )
    }

    fn project_with<'a>(
        &self,
        snapshot: &'a Snapshot,
        scope: &str,
        offset: usize,
        projection: Projection<'_>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Matrix<'a>>, ModelError> {
        let stopped = std::cell::Cell::new(false);
        let check = || {
            let stop = stopped.get() || cancelled();
            stopped.set(stop);
            stop
        };
        project_page(self, snapshot, scope, offset, projection, &check)
    }
}

fn project_page<'a>(
    projector: &MatrixProjector,
    snapshot: &'a Snapshot,
    scope: &str,
    offset: usize,
    projection: Projection<'_>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Matrix<'a>>, ModelError> {
    if cancelled() {
        return Ok(None);
    }
    let Page {
        prefix,
        groups,
        total,
        offset,
    } = page(snapshot, scope, offset)?;
    let prefix_length = prefix.len();
    let axes: Vec<_> = groups
        .iter()
        .map(|files| {
            let doc = &files[0];
            let path = &doc.path()[prefix_length..];
            let label = immediate_label(path);
            let directory = label.len() < path.len();
            Axis {
                label,
                files: files.len(),
                directory,
                source: (!directory).then(|| AxisSource {
                    file: doc.id(),
                    version: doc.version(),
                }),
            }
        })
        .collect();
    let positions: BTreeMap<_, _> = axes
        .iter()
        .enumerate()
        .map(|(index, axis)| (axis.label, index))
        .collect();
    let limits = projector.limits;
    let (mut semantics, prepare, multiplier) = match projection {
        Projection::Initial(resolver) => (resolver, None, 1),
        Projection::Prepare(supports) => (None, Some(supports), 1),
        Projection::Expanded(resolver) => (resolver, None, 4),
    };
    let full = multiplier > 1 && limits.scan == ScanMode::Project;
    let max_file_bytes = limits.max_file_kib.saturating_mul(1024);
    let reference_limit = if full { usize::MAX } else { MAX_REFERENCES };
    let mut output = PageOutput {
        snapshot,
        prefix,
        positions,
        cells: BTreeMap::new(),
        external_columns: Vec::new(),
        coverage: BTreeMap::new(),
        extra_samples: EXTRA_SAMPLES,
        evidence: EvidenceBuilder::default(),
        failed_manifests: BTreeSet::new(),
        external_limit: limits.external_columns,
    };
    let total_files: usize = groups.iter().map(|group| group.len()).sum();
    let batches = ScanBatches::new(groups, full);
    let mut processed = 0;
    for groups in batches {
        let batch_files = groups.iter().map(|group| group.len()).sum::<usize>();
        if batch_files == 0 {
            return Err(ModelError("Dependency scan made no progress".into()));
        }
        if batch_files < total_files
            && let Some(resolver) = semantics.as_deref_mut()
        {
            resolver.begin_batch(processed, total_files);
        }
        processed += batch_files;
        let budget = (MAX_PARSED_FILES * multiplier, MAX_SOURCE_BYTES * multiplier);
        let Some(mut scan) = PageScan::new(
            &groups,
            &projector.scans,
            budget,
            max_file_bytes,
            reference_limit,
            cancelled,
        ) else {
            return Ok(None);
        };
        // Preparing all positions on a large page before the first grid
        // would defeat the working-set bound of the interactive scan.
        if let Some(supports) = prepare
            && (limits.scan == ScanMode::Page || fits_batch(&groups))
            && semantic::prepare_page(
                snapshot,
                &groups,
                supports,
                &mut BTreeMap::new(),
                &mut scan,
                limits.positions(),
                cancelled,
            )
            .is_none()
        {
            return Ok(None);
        }
        let semantic_answers = match semantics.as_deref_mut() {
            Some(resolver) => {
                let Some(answers) = semantic::resolve_page(
                    snapshot,
                    &groups,
                    resolver,
                    &mut output.coverage,
                    &mut scan,
                    limits.positions(),
                    cancelled,
                ) else {
                    return Ok(None);
                };
                answers
            }
            None => BTreeMap::new(),
        };
        if collect_batch(
            &mut output,
            groups,
            scan,
            semantic_answers,
            semantics.as_deref(),
            cancelled,
        )
        .is_none()
        {
            return Ok(None);
        }
    }
    let PageOutput {
        cells,
        coverage,
        evidence,
        external_columns,
        ..
    } = output;
    let mut cells: Vec<_> = cells.into_values().collect();
    let order = dependencies_first(axes.len(), &mut cells);
    let external_columns = sort_external_columns(axes.len(), external_columns, &mut cells);
    let details_limited = evidence.limited;
    let (evidence_index, coverage_index) = evidence.finish(
        cells
            .iter_mut()
            .map(|cell| std::mem::take(&mut cell.occurrences))
            .collect(),
    );
    Ok((!cancelled()).then_some(Matrix {
        details_limited,
        snapshot: snapshot.id(),
        axes,
        external_columns,
        order,
        cells,
        coverage,
        total,
        offset,
        page_size: PAGE_SIZE,
        evidence_index,
        coverage_index,
    }))
}

struct PageOutput<'a> {
    snapshot: &'a Snapshot,
    prefix: String,
    positions: BTreeMap<&'a str, usize>,
    cells: BTreeMap<(usize, usize), Cell<'a>>,
    external_columns: Vec<ExternalColumn>,
    coverage: BTreeMap<&'a str, Coverage>,
    extra_samples: usize,
    evidence: EvidenceBuilder,
    failed_manifests: BTreeSet<&'a str>,
    external_limit: usize,
}

// Fold complete batches into one page before ordering columns or finding
// cycles. Source resolution can cross a batch boundary in either direction.
fn collect_batch<'a>(
    output: &mut PageOutput<'a>,
    groups: Vec<&'a [Arc<Document>]>,
    mut scan: PageScan<'a, '_>,
    mut semantic_answers: semantic::PageAnswers<'a>,
    semantics: Option<&dyn SemanticResolver>,
    cancelled: &dyn Fn() -> bool,
) -> Option<()> {
    let snapshot = output.snapshot;
    let mut source_references = SourceReferences::new(snapshot);
    let reference_limit = scan.reference_limit;
    let column_of = |target: &str| {
        let label = immediate_label(target.strip_prefix(&output.prefix)?);
        output.positions.get(label).copied()
    };
    let evidence = &mut output.evidence;
    let mut checkpoints = crate::syntax::Checkpoints::new(cancelled);
    for (row, group) in groups.into_iter().enumerate() {
        let first_document = group.first().map_or(0, |first| {
            snapshot
                .documents()
                .partition_point(|file| file.path() < first.path())
        });
        for (index, doc) in group.iter().enumerate() {
            if cancelled() {
                return None;
            }
            let document_index = first_document + index;
            let coverage = output.coverage.entry(language(doc)).or_default();
            let assigned = doc.classification().assigned_language();
            let manifest = cargo::is_manifest(doc);
            let lexical = assigned.and_then(Rules::for_language);
            let semantic = semantic::LanguageRules::for_document(doc).filter(|_| {
                semantics
                    .as_ref()
                    .is_some_and(|provider| provider.supports(doc))
            });
            if !manifest && lexical.is_none() && semantic.is_none() {
                if matches!(
                    doc.classification(),
                    Classification::SourceOnly {
                        reason: SourceOnlyReason::Documentation
                            | SourceOnlyReason::ProjectMetadata
                            | SourceOnlyReason::AnalysisNotRequested,
                        ..
                    }
                ) {
                    coverage.browse_only += 1;
                } else {
                    coverage.unsupported += 1;
                    evidence.file_issue(document_index, CoverageReason::Unsupported);
                }
                continue;
            }
            let size_limit = if manifest {
                cargo::MAX_BYTES
            } else {
                scan.max_file_bytes
            };
            if doc.bytes() > size_limit {
                if !manifest && doc.encoding() == crate::model::SourceEncoding::Utf8 {
                    coverage.largest_skipped_code_kib = coverage
                        .largest_skipped_code_kib
                        .max(Some(doc.bytes().div_ceil(1024)));
                }
                coverage.file_size_limited += 1;
                coverage.skipped += 1;
                evidence.file_issue(document_index, CoverageReason::FileSize);
                continue;
            }
            if doc.encoding() != crate::model::SourceEncoding::Utf8 {
                coverage.skipped += 1;
                evidence.file_issue(document_index, CoverageReason::UnsupportedEncoding);
                continue;
            };
            let lexical_ready = scan.admits(doc);
            let lexical_limited = (manifest || lexical.is_some()) && !lexical_ready;
            coverage.syntax_scan_limited += usize::from(lexical_limited);
            if lexical_limited {
                evidence.file_issue(document_index, CoverageReason::SyntaxScanLimit);
            }
            let prepared = match semantic_answers.remove(doc.path()) {
                Some(Ok(prepared)) => Some(prepared),
                Some(Err(CoverageReason::SourceUnavailable)) => {
                    coverage.skipped += 1;
                    evidence.file_issue(document_index, CoverageReason::SourceUnavailable);
                    continue;
                }
                Some(Err(reason)) => {
                    evidence.file_issue(document_index, reason);
                    None
                }
                None => None,
            };
            if !lexical_ready && prepared.is_none() {
                coverage.skipped += 1;
                continue;
            }
            let (input, declared) = if manifest {
                match scan.manifest(snapshot, doc)? {
                    Ok(parsed) if parsed.paths.is_empty() => {
                        coverage.browse_only += 1;
                        continue;
                    }
                    Ok(parsed) => {
                        let scan::Manifest { input, paths } = std::mem::take(parsed);
                        (input, paths)
                    }
                    Err(reason) => {
                        coverage.skipped += 1;
                        // Failed reads are reported once per manifest below,
                        // including metadata from outside the displayed scope.
                        if reason != CoverageReason::SourceUnavailable {
                            evidence.file_issue(document_index, reason);
                        }
                        continue;
                    }
                }
            } else {
                let Ok(Some(input)) = doc.captured().read_text(size_limit) else {
                    coverage.skipped += 1;
                    evidence.file_issue(document_index, CoverageReason::SourceUnavailable);
                    continue;
                };
                (input, Vec::new())
            };
            let text = input.as_ref();
            let mut partial = lexical_limited || (semantic.is_some() && prepared.is_none());
            let mut scanned = false;
            let mut verified = BTreeSet::new();
            let mut provider_misses = Vec::new();
            let mut syntax_fallbacks = BTreeSet::new();
            let mut admit = |evidence: &mut EvidenceBuilder,
                             coverage: &mut Coverage,
                             column: Option<usize>,
                             target: Cow<'a, str>,
                             kind,
                             span: std::ops::Range<usize>,
                             written: &str,
                             semantic_context: Option<String>| {
                let Some(column) = column else {
                    coverage.outside += 1;
                    return;
                };
                let cell = output.cells.entry((row, column)).or_insert_with(|| Cell {
                    row,
                    column,
                    count: 0,
                    indexed: None,
                    kinds: BTreeMap::new(),
                    cycle: false,
                    evidence: vec![],
                    occurrences: vec![],
                });
                cell.count += 1;
                *cell.kinds.entry(kind).or_default() += 1;
                // Each displayed cell keeps its first sample even when the
                // shared detail allowance was spent by earlier rows.
                if !evidence.admit_occurrence(&target, semantic_context.as_deref())
                    && cell.count > 1
                {
                    cell.indexed = Some(cell.occurrences.len());
                    return;
                }
                cell.occurrences.push(evidence.occurrence(
                    document_index,
                    span.clone(),
                    kind,
                    written,
                    &target,
                    semantic_context.as_deref(),
                ));
                if cell.evidence.is_empty()
                    || (output.extra_samples > 0 && cell.evidence.len() < CELL_SAMPLES)
                {
                    output.extra_samples -= usize::from(!cell.evidence.is_empty());
                    cell.evidence.push(Evidence {
                        source: doc.path(),
                        target,
                        file: doc.id(),
                        version: doc.version(),
                        line: doc.lines(&span).start,
                        kind,
                        written: Cow::Owned(written.to_owned()),
                        semantic_context: semantic_context.map(Cow::Owned),
                    });
                }
            };
            if declared.len() > reference_limit {
                coverage.syntax_reference_limited += 1;
                partial = true;
                evidence.file_issue(document_index, CoverageReason::SyntaxReferenceLimit);
            }
            for path in declared.iter().take(reference_limit) {
                if checkpoints.poll() {
                    return None;
                }
                scanned = true;
                let Some(target) = path.target else {
                    coverage.unmatched += 1;
                    evidence.reference_issue(
                        document_index,
                        CoverageReason::Unmatched,
                        path.span.clone(),
                        None,
                        false,
                    );
                    continue;
                };
                if let Some(written) = text.get(path.span.clone()) {
                    admit(
                        evidence,
                        coverage,
                        column_of(target),
                        Cow::Borrowed(target),
                        Kind::CargoPath,
                        path.span.clone(),
                        written,
                        None,
                    );
                }
            }
            if let Some(prepared) = prepared {
                scanned = true;
                partial |=
                    prepared.partial || prepared.position_limited || !prepared.oversized.is_empty();
                let mut semantic_partial = prepared.partial;
                if prepared.position_limited {
                    evidence.file_issue(document_index, CoverageReason::SemanticPositionLimit);
                }
                for span in prepared.oversized {
                    if checkpoints.poll() {
                        return None;
                    }
                    evidence.reference_issue(
                        document_index,
                        CoverageReason::SemanticSpanLimit,
                        span,
                        None,
                        false,
                    );
                }
                for (site, target) in prepared.sites {
                    if checkpoints.poll() {
                        return None;
                    }
                    let Some(written) = text.get(site.span.clone()) else {
                        partial = true;
                        semantic_partial = true;
                        continue;
                    };
                    let mut destination = None;
                    let reason = match target {
                        SemanticTarget::Captured { path, context } => {
                            if let Some(target) = snapshot.file_by_path(&path) {
                                if target.path() != doc.path() {
                                    verified.insert((site.span.start, site.span.end));
                                    admit(
                                        evidence,
                                        coverage,
                                        column_of(target.path()),
                                        Cow::Borrowed(target.path()),
                                        site.kind,
                                        site.span,
                                        written,
                                        Some(context),
                                    );
                                }
                                continue;
                            }
                            coverage.external += 1;
                            CoverageReason::UnverifiedExternal
                        }
                        SemanticTarget::NamedExternal { target, context } => {
                            verified.insert((site.span.start, site.span.end));
                            let column = match external_slot(
                                &mut output.external_columns,
                                target.column,
                                output.external_limit,
                            ) {
                                Ok(slot) => {
                                    admit(
                                        evidence,
                                        coverage,
                                        Some(output.positions.len() + slot),
                                        Cow::Owned(target.path),
                                        site.kind,
                                        site.span,
                                        written,
                                        Some(context),
                                    );
                                    continue;
                                }
                                Err(column) => column,
                            };
                            coverage.external += 1;
                            coverage.external_column_limited += 1;
                            let mut label = column.label;
                            if let Some(version) = column.version {
                                label.push(' ');
                                label.push_str(&version);
                            }
                            destination =
                                Some(format!("{label} [{}] / {}", column.id, target.path));
                            CoverageReason::ExternalColumnLimit
                        }
                        SemanticTarget::External => {
                            coverage.external += 1;
                            CoverageReason::UnverifiedExternal
                        }
                        SemanticTarget::Ambiguous => {
                            coverage.ambiguous += 1;
                            CoverageReason::Ambiguous
                        }
                        SemanticTarget::Unmatched => {
                            coverage.semantic_unmatched += 1;
                            CoverageReason::SemanticUnmatched
                        }
                        SemanticTarget::SourceUnavailable => {
                            partial = true;
                            CoverageReason::SourceUnavailable
                        }
                        SemanticTarget::Unavailable => {
                            coverage.unavailable += 1;
                            partial = true;
                            CoverageReason::ProviderUnavailable
                        }
                        SemanticTarget::Deferred(reason) => {
                            coverage.deferred += 1;
                            partial = true;
                            match reason {
                                DeferredReason::LanguageRequests => {
                                    coverage.language_lookup_limited += 1;
                                    CoverageReason::LanguageLookupLimit
                                }
                                DeferredReason::PageRequests => {
                                    coverage.page_lookup_limited += 1;
                                    CoverageReason::PageLookupLimit
                                }
                                DeferredReason::PreviewPending => CoverageReason::PreviewPending,
                                DeferredReason::LanguageTime => {
                                    coverage.lookup_time_limited += 1;
                                    CoverageReason::LookupTimeLimit
                                }
                                DeferredReason::ProviderFailure => CoverageReason::ProviderFailure,
                                DeferredReason::Interrupted => CoverageReason::Interrupted,
                            }
                        }
                    };
                    provider_misses.push((reason, site.span, destination));
                }
                if semantic_partial {
                    evidence.file_issue(document_index, CoverageReason::PartialSemanticAnalysis);
                }
            }
            if lexical_ready && !manifest {
                if let Some(written) = scan.lexical(doc, text) {
                    scanned = true;
                    for reference in &written.items {
                        if checkpoints.poll() {
                            return None;
                        }
                        if verified.contains(&(reference.span.start, reference.span.end)) {
                            continue;
                        }
                        let target = source_references.resolve(doc, reference, text);
                        match target {
                            TargetMatch::Matched(target) => {
                                let column = column_of(target);
                                if column.is_some() && !provider_misses.is_empty() {
                                    syntax_fallbacks
                                        .insert((reference.span.start, reference.span.end));
                                }
                                admit(
                                    evidence,
                                    coverage,
                                    column,
                                    Cow::Borrowed(target),
                                    reference.kind,
                                    reference.span.clone(),
                                    reference.spelling(text),
                                    None,
                                );
                            }
                            TargetMatch::Unavailable => {
                                partial = true;
                                evidence.reference_issue(
                                    document_index,
                                    CoverageReason::SourceUnavailable,
                                    reference.span.clone(),
                                    None,
                                    false,
                                );
                            }
                            TargetMatch::Missing => {
                                coverage.unmatched += 1;
                                evidence.reference_issue(
                                    document_index,
                                    CoverageReason::Unmatched,
                                    reference.span.clone(),
                                    None,
                                    false,
                                );
                            }
                            TargetMatch::Ambiguous => {
                                coverage.ambiguous += 1;
                                evidence.reference_issue(
                                    document_index,
                                    CoverageReason::Ambiguous,
                                    reference.span.clone(),
                                    None,
                                    false,
                                );
                            }
                        }
                    }
                    coverage.syntax_reference_limited += usize::from(written.truncated);
                    partial |= written.truncated || written.recovered;
                    if written.recovered {
                        evidence.file_issue(document_index, CoverageReason::SyntaxRecovery);
                    }
                    if written.truncated {
                        evidence.file_issue(document_index, CoverageReason::SyntaxReferenceLimit);
                    }
                } else {
                    partial = true;
                    evidence.file_issue(document_index, CoverageReason::SyntaxScanUnavailable);
                }
            }
            for (reason, span, target) in provider_misses {
                if checkpoints.poll() {
                    return None;
                }
                let syntax_counted = syntax_fallbacks.contains(&(span.start, span.end));
                evidence.reference_issue(
                    document_index,
                    reason,
                    span,
                    target.as_deref(),
                    syntax_counted,
                );
            }
            if !scanned {
                coverage.skipped += 1;
            } else if partial {
                coverage.partial += 1;
            } else {
                coverage.scanned += 1;
            }
        }
    }
    for path in scan.failed_manifests() {
        if output.failed_manifests.insert(path) {
            let index = snapshot
                .documents()
                .partition_point(|doc| doc.path() < path);
            evidence.file_issue(index, CoverageReason::SourceUnavailable);
        }
    }
    Some(())
}

fn external_slot(
    columns: &mut Vec<ExternalColumn>,
    column: ExternalColumn,
    limit: usize,
) -> Result<usize, ExternalColumn> {
    if let Some(slot) = columns.iter().position(|known| known.id == column.id) {
        return Ok(slot);
    }
    if columns.len() >= limit {
        return Err(column);
    }
    let slot = columns.len();
    columns.push(column);
    Ok(slot)
}

fn sort_external_columns(
    repository_columns: usize,
    external: Vec<ExternalColumn>,
    cells: &mut [Cell<'_>],
) -> Vec<ExternalColumn> {
    let mut indexed: Vec<_> = external.into_iter().enumerate().collect();
    indexed.sort_unstable_by(|(_, left), (_, right)| {
        (&left.label, &left.version, &left.language, &left.id).cmp(&(
            &right.label,
            &right.version,
            &right.language,
            &right.id,
        ))
    });
    let mut slots = vec![0; indexed.len()];
    for (new, (old, _)) in indexed.iter().enumerate() {
        slots[*old] = new;
    }
    for cell in cells
        .iter_mut()
        .filter(|cell| cell.column >= repository_columns)
    {
        cell.column = repository_columns + slots[cell.column - repository_columns];
    }
    cells.sort_unstable_by_key(|cell| (cell.row, cell.column));
    indexed.into_iter().map(|(_, column)| column).collect()
}

// Replay the initial pass in its own order before larger files can spend its
// remaining bytes. Only the paths chosen in that pass need to be remembered.
fn reserve_initial<'a>(
    budget: &mut (usize, usize),
    candidates: impl Iterator<Item = &'a Document>,
    cancelled: &dyn Fn() -> bool,
) -> Option<BTreeSet<&'a str>> {
    let mut reserved = BTreeSet::new();
    let mut initial = (MAX_PARSED_FILES, MAX_SOURCE_BYTES);
    if budget.0 > initial.0 {
        for doc in candidates {
            if cancelled() {
                return None;
            }
            if initial.0 == 0 {
                break;
            }
            if doc.encoding() == crate::model::SourceEncoding::Utf8
                && admit_source(&mut initial, doc.bytes())
            {
                reserved.insert(doc.path());
            }
        }
        budget.0 -= MAX_PARSED_FILES - initial.0;
        budget.1 -= MAX_SOURCE_BYTES - initial.1;
    }
    Some(reserved)
}

fn admit_source((files, bytes): &mut (usize, usize), size: usize) -> bool {
    if *files == 0 || size > *bytes {
        return false;
    }
    *files -= 1;
    *bytes -= size;
    true
}

/// Lists code files crossing a size threshold, without loading their contents.
/// Manifest rules, excluded files and unsupported encodings are independent.
pub fn size_changes(
    snapshot: &Snapshot,
    from_kib: usize,
    to_kib: usize,
    cancelled: impl Fn() -> bool,
    supports: impl Fn(&Document) -> bool,
) -> impl Iterator<Item = &Document> {
    let low = from_kib.min(to_kib);
    let high = from_kib.max(to_kib);
    snapshot
        .documents()
        .iter()
        .map(AsRef::as_ref)
        .take_while(move |_| !cancelled())
        .filter(move |doc| {
            let kib = doc.bytes().div_ceil(1024);
            kib > low
                && kib <= high
                && doc.encoding() == crate::model::SourceEncoding::Utf8
                && !cargo::is_manifest(doc)
                && (doc
                    .classification()
                    .assigned_language()
                    .and_then(Rules::for_language)
                    .is_some()
                    || (semantic::LanguageRules::for_document(doc).is_some() && supports(doc)))
        })
}

/// Whether the displayed page contains supported source admitted by a semantic provider.
pub fn has_semantic_sources(
    snapshot: &Snapshot,
    scope: &str,
    offset: usize,
    supports: impl Fn(&Document) -> bool,
) -> Result<bool, ModelError> {
    Ok(page(snapshot, scope, offset)?
        .groups
        .into_iter()
        .flatten()
        .any(|doc| semantic::LanguageRules::for_document(doc).is_some() && supports(doc)))
}

/// The build fingerprint of the matrix reference and projection rules.
pub fn analysis_version() -> &'static str {
    scan::scan_version()
}

/// The displayed offset after rounding to a whole page and clamping to the directory.
pub fn page_offset(snapshot: &Snapshot, scope: &str, offset: usize) -> Result<usize, ModelError> {
    Ok(page(snapshot, scope, offset)?.offset)
}

const BATCH_FILES: usize = 256;
const BATCH_BYTES: usize = 512 * 1024;

fn fits_batch(groups: &[&[Arc<Document>]]) -> bool {
    groups.iter().map(|row| row.len()).sum::<usize>() <= BATCH_FILES
        && groups
            .iter()
            .flat_map(|row| row.iter())
            .map(|doc| doc.bytes())
            .fold(0usize, usize::saturating_add)
            <= BATCH_BYTES
}

// Every batch keeps the original row numbers, including empty rows. The
// snapshot and destination map span the whole page, even for a single batch.
struct ScanBatches<'a> {
    remaining: Vec<&'a [Arc<Document>]>,
    full: bool,
}

impl<'a> ScanBatches<'a> {
    fn new(remaining: Vec<&'a [Arc<Document>]>, full: bool) -> Self {
        Self { remaining, full }
    }
}

impl<'a> Iterator for ScanBatches<'a> {
    type Item = Vec<&'a [Arc<Document>]>;

    fn next(&mut self) -> Option<Self::Item> {
        if !self.full {
            return (!self.remaining.is_empty()).then(|| std::mem::take(&mut self.remaining));
        }
        let mut rows = vec![&[][..]; self.remaining.len()];
        let mut files = 0;
        let mut bytes = 0usize;
        for (row, rest) in rows.iter_mut().zip(&mut self.remaining) {
            let mut take = 0;
            for doc in rest.iter() {
                // A file larger than the batch allowance runs alone and
                // still has to pass the independently configured file limit.
                let next = bytes.saturating_add(doc.bytes());
                if files == BATCH_FILES || (files > 0 && next > BATCH_BYTES) {
                    break;
                }
                files += 1;
                bytes = next;
                take += 1;
            }
            (*row, *rest) = rest.split_at(take);
            if !rest.is_empty() {
                break;
            }
        }
        (files > 0).then_some(rows)
    }
}

struct Page<'a> {
    prefix: String,
    groups: Vec<&'a [Arc<Document>]>,
    total: usize,
    offset: usize,
}

fn page<'a>(snapshot: &'a Snapshot, scope: &str, offset: usize) -> Result<Page<'a>, ModelError> {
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
    Ok(Page {
        prefix,
        groups,
        total,
        offset,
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
    for cell in cells.iter().filter(|cell| cell.column < size) {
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
        cell.cycle = cell.column < size
            && cell.row != cell.column
            && reaches[cell.column] & (1 << cell.row) != 0;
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
