use super::{Evidence, Kind};
use crate::{
    captured_source::SourceSession,
    model::{DocumentVersion, FileId, Snapshot},
};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap, ops::Range};

mod pool;
pub use pool::{IndexPool, PageIndexes};

/// Compact locations for every counted occurrence, indexed in matrix cell order.
#[derive(Debug, Serialize, Deserialize)]
pub struct EvidenceIndex {
    texts: Vec<String>,
    cells: Vec<Vec<Occurrence>>,
}

/// Locations of coverage gaps, independent of the counted evidence.
#[derive(Debug, Serialize, Deserialize)]
pub struct CoverageIndex {
    totals: BTreeMap<CoverageReason, usize>,
    targets: Vec<String>,
    groups: BTreeMap<CoverageReason, Vec<CoverageRecord<usize>>>,
}

/// Why a matrix file or written reference has a gap in coverage.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageReason {
    /// Neither syntax rules nor a provider cover the source file.
    Unsupported,
    /// The file exceeds the matrix source size allowance.
    FileSize,
    /// Immutable source bytes have no supported text encoding.
    UnsupportedEncoding,
    /// Captured text could not be read or verified.
    SourceUnavailable,
    /// A Cargo manifest could not be read as TOML.
    MalformedManifest,
    /// The page syntax scan allowance excluded the file.
    SyntaxScanLimit,
    /// The page language-server scan allowance excluded the file.
    SemanticScanLimit,
    /// Syntax extraction was unable to scan the file.
    SyntaxScanUnavailable,
    /// The analyzer recovered from syntax errors.
    SyntaxRecovery,
    /// The file could not supply full language-server position analysis.
    PartialSemanticAnalysis,
    /// The syntax reference limit stopped extraction in the file.
    SyntaxReferenceLimit,
    /// The language-server position cap limited selection in the file.
    SemanticPositionLimit,
    /// The source position exceeded the position size cap.
    SemanticSpanLimit,
    /// A written reference has no supported captured target.
    Unmatched,
    /// A language server returned no destination.
    SemanticUnmatched,
    /// More than one destination was possible.
    Ambiguous,
    /// The provider did not verify an external origin for the destination.
    UnverifiedExternal,
    /// A verified external destination did not fit in the displayed columns.
    ExternalColumnLimit,
    /// A provider could not answer the lookup.
    ProviderUnavailable,
    /// The language's lookup allowance deferred the lookup.
    LanguageLookupLimit,
    /// The page's lookup allowance deferred the lookup.
    PageLookupLimit,
    /// The preview was published before this lookup ran.
    PreviewPending,
    /// The time allowance deferred the lookup.
    LookupTimeLimit,
    /// An earlier provider error prevented the lookup.
    ProviderFailure,
    /// A changed provider context or cancellation prevented the lookup.
    Interrupted,
}

impl CoverageReason {
    /// Label shown in the coverage inspector.
    pub fn label(self) -> &'static str {
        match self {
            Self::Unsupported => "Files outside matrix analysis support",
            Self::FileSize => "File size cap reached",
            Self::UnsupportedEncoding => "Unsupported source encoding",
            Self::SourceUnavailable => "Source unavailable for scanning",
            Self::MalformedManifest => "Cargo manifest could not be parsed",
            Self::SyntaxScanLimit => "Page syntax scan budget reached",
            Self::SemanticScanLimit => "Page language-server scan budget reached",
            Self::SyntaxScanUnavailable => "Syntax scan unavailable",
            Self::SyntaxRecovery => "Syntax errors during scanning",
            Self::PartialSemanticAnalysis => "Partial language-server position analysis",
            Self::SyntaxReferenceLimit => "Syntax reference cap per file reached",
            Self::SemanticPositionLimit => "Language-server position cap per file reached",
            Self::SemanticSpanLimit => "Language-server position size cap reached",
            Self::Unmatched => "Written references without a captured target",
            Self::SemanticUnmatched => "Language server returned no destination",
            Self::Ambiguous => "Ambiguous references",
            Self::UnverifiedExternal => "External destination could not be verified",
            Self::ExternalColumnLimit => "External column cap reached",
            Self::ProviderUnavailable => "Language-server lookup unavailable",
            Self::LanguageLookupLimit => "Lookup cap per language reached",
            Self::PageLookupLimit => "Lookup cap per page reached",
            Self::PreviewPending => "Lookups pending after preview",
            Self::LookupTimeLimit => "Lookup time allowance reached",
            Self::ProviderFailure => "Lookup deferred after provider error",
            Self::Interrupted => "Lookup interrupted",
        }
    }
}

/// The location of an observed coverage gap in the pinned capture.
#[derive(Debug, Serialize)]
pub struct CoverageLocation<'a> {
    /// Affected captured source path.
    pub source: &'a str,
    /// Source file identity.
    pub file: &'a FileId,
    /// Captured document version.
    pub version: &'a DocumentVersion,
    /// One-based line, when the gap is tied to a specific occurrence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// Written spelling, when available in the captured source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub written: Option<Cow<'a, str>>,
    /// Identified destination, when the gap is in placement rather than resolution.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<Cow<'a, str>>,
    /// Whether the matrix counted a syntax match for this provider miss.
    pub syntax_counted: bool,
}

/// A compact source location with an interned or resolved destination.
#[derive(Debug, Serialize, Deserialize)]
pub struct CoverageRecord<T> {
    document: usize,
    span: Option<Range<usize>>,
    target: Option<T>,
    syntax_counted: bool,
}

/// Opaque record tied to the text table of its original evidence index.
#[derive(Debug, Serialize, Deserialize)]
pub struct Occurrence(
    usize,        // Document position in the pinned snapshot.
    Range<usize>, // Written source span.
    bool,         // Whether the reference has a written spelling.
    Kind,
    usize,         // Target in the string table.
    Option<usize>, // Provider context in the string table.
);

impl CoverageIndex {
    /// Lists all gaps by reason, including locations beyond the detail allowance.
    pub fn coverage_groups(&self) -> impl Iterator<Item = (CoverageReason, usize)> + '_ {
        self.totals.iter().map(|(&reason, &count)| (reason, count))
    }

    /// Lists only the records available to the inspector and its backing store.
    pub fn retained_groups(&self) -> impl Iterator<Item = (CoverageReason, usize)> + '_ {
        self.groups
            .iter()
            .map(|(&reason, items)| (reason, items.len()))
    }

    /// Returns the number of retained locations for a coverage reason.
    pub fn coverage_len(&self, reason: CoverageReason) -> usize {
        self.groups.get(&reason).map_or(0, Vec::len)
    }

    /// Streams a slice of a reason's locations with their destination strings resolved.
    pub fn records(
        &self,
        reason: CoverageReason,
        offset: usize,
        count: usize,
    ) -> impl Iterator<Item = CoverageRecord<Cow<'_, str>>> {
        self.groups
            .get(&reason)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .skip(offset)
            .take(count)
            .map(|record| CoverageRecord {
                document: record.document,
                span: record.span.clone(),
                target: record
                    .target
                    .and_then(|index| self.targets.get(index))
                    .map(|text| Cow::Borrowed(text.as_str())),
                syntax_counted: record.syntax_counted,
            })
    }

    /// Resolves a coverage location against the original captured observation.
    pub fn coverage_location<'a>(
        &'a self,
        snapshot: &'a Snapshot,
        reason: CoverageReason,
        index: usize,
    ) -> Option<CoverageLocation<'a>> {
        self.records(reason, index, 1).next()?.location(snapshot)
    }

    /// Estimates resident storage for admission to the native coverage cache.
    pub fn retained_bytes(&self) -> usize {
        self.totals.len() * size_of::<(CoverageReason, usize)>()
            + string_table_bytes(&self.targets, self.targets.capacity())
            + self
                .groups
                .values()
                .map(|issues| {
                    size_of::<(CoverageReason, Vec<CoverageRecord<usize>>)>()
                        + issues.capacity() * size_of::<CoverageRecord<usize>>()
                })
                .sum::<usize>()
    }
}

fn spelling<'a>(reader: &mut SourceSession<'a>, span: Range<usize>) -> Option<Cow<'a, str>> {
    use crate::captured_source::BULK_SOURCE_LIMIT;
    let bytes = reader.read(span, BULK_SOURCE_LIMIT).ok()?;
    match bytes {
        Cow::Borrowed(bytes) => std::str::from_utf8(bytes).ok().map(Cow::Borrowed),
        Cow::Owned(bytes) => String::from_utf8(bytes).ok().map(Cow::Owned),
    }
}

impl<'a> CoverageRecord<Cow<'a, str>> {
    /// Resolves a stored location against the original captured observation.
    pub fn location(self, snapshot: &'a Snapshot) -> Option<CoverageLocation<'a>> {
        let document = snapshot.documents().get(self.document)?;
        let span = self.span.as_ref();
        let written = match span.filter(|span| !span.is_empty() && span.len() <= 512) {
            Some(span) => Some(spelling(&mut document.captured().reader(), span.clone())?),
            None => None,
        };
        Some(CoverageLocation {
            source: document.path(),
            file: document.id(),
            version: document.version(),
            line: span.map(|span| document.lines(span).start),
            written,
            target: self.target,
            syntax_counted: self.syntax_counted,
        })
    }
}

fn string_table_bytes(texts: &[String], slots: usize) -> usize {
    slots * size_of::<String>() + texts.iter().map(String::capacity).sum::<usize>()
}

impl EvidenceIndex {
    /// Returns the number of occurrences in a populated cell.
    pub fn cell_len(&self, cell: usize) -> Option<usize> {
        self.cells.get(cell).map(Vec::len)
    }

    /// Resolves a stored location against the original captured observation.
    pub fn get<'a>(
        &'a self,
        snapshot: &'a Snapshot,
        cell: usize,
        index: usize,
    ) -> Option<Evidence<'a>> {
        self.resolve(snapshot, self.cells.get(cell)?.get(index)?)
    }

    /// Release spare cell capacity before deciding whether the records need paging.
    pub fn compact(&mut self) {
        for cell in &mut self.cells {
            cell.shrink_to_fit();
        }
    }

    /// Moves ordered records out for paged storage, keeping their shared text table.
    pub fn take_cells(&mut self) -> Vec<Vec<Occurrence>> {
        std::mem::take(&mut self.cells)
    }

    /// Resolves a paged record using the same index and captured observation.
    pub fn resolve<'a>(
        &'a self,
        snapshot: &'a Snapshot,
        record: &Occurrence,
    ) -> Option<Evidence<'a>> {
        self.cursor(snapshot).resolve(record)
    }

    /// Reuse verified source blocks for sequential filtering and inspection.
    pub fn cursor<'a>(&'a self, snapshot: &'a Snapshot) -> EvidenceCursor<'a> {
        EvidenceCursor {
            index: self,
            snapshot,
            active: None,
        }
    }

    /// Estimates resident storage for admission to the native page cache.
    pub fn retained_bytes(&self) -> usize {
        string_table_bytes(&self.texts, self.texts.capacity())
            + self.cells.capacity() * size_of::<Vec<Occurrence>>()
            + self
                .cells
                .iter()
                .map(|cell| cell.capacity() * (size_of::<Occurrence>() + size_of::<usize>()))
                .sum::<usize>()
    }
}

/// One document's bounded source reader, shared across consecutive occurrences.
pub struct EvidenceCursor<'a> {
    index: &'a EvidenceIndex,
    snapshot: &'a Snapshot,
    active: Option<(usize, SourceSession<'a>)>,
}

impl<'a> EvidenceCursor<'a> {
    /// Read a stored occurrence from an in-memory cell.
    pub fn get(&mut self, cell: usize, index: usize) -> Option<Evidence<'a>> {
        self.resolve(self.index.cells.get(cell)?.get(index)?)
    }

    /// Read a record paged out of the same evidence index.
    pub fn resolve(&mut self, record: &Occurrence) -> Option<Evidence<'a>> {
        let Occurrence(document, span, spelled, kind, target, context) = record;
        let number = *document;
        let document = self.snapshot.documents().get(number)?;
        let written = if *spelled {
            if self
                .active
                .as_ref()
                .is_none_or(|(index, _)| *index != number)
            {
                self.active = Some((number, document.captured().reader()));
            }
            spelling(&mut self.active.as_mut()?.1, span.clone())?
        } else {
            Cow::Borrowed("")
        };
        Some(Evidence {
            source: document.path(),
            target: Cow::Borrowed(self.index.texts.get(*target)?),
            file: document.id(),
            version: document.version(),
            line: document.lines(span).start,
            kind: *kind,
            written,
            semantic_context: context
                .and_then(|index| self.index.texts.get(index))
                .map(|text| Cow::Borrowed(text.as_str())),
        })
    }
}

#[derive(Default)]
pub(super) struct EvidenceBuilder {
    weight: usize,
    pub(super) limited: bool,
    values: StringTable,
    targets: StringTable,
    coverage: BTreeMap<CoverageReason, Vec<CoverageRecord<usize>>>,
    totals: BTreeMap<CoverageReason, usize>,
}

#[derive(Default)]
struct StringTable(BTreeMap<String, usize>);

impl StringTable {
    fn intern(&mut self, text: &str) -> usize {
        if let Some(index) = self.0.get(text) {
            return *index;
        }
        let index = self.0.len();
        self.0.insert(text.into(), index);
        index
    }

    fn finish(self) -> Vec<String> {
        let mut texts = vec![String::new(); self.0.len()];
        for (text, index) in self.0 {
            texts[index] = text;
        }
        texts
    }
}

// Charge strings before interning. This bounds detailed records while allowing
// cell counts and coverage totals to continue through every input batch.
const DETAIL_BYTES: usize = 64 * 1024 * 1024;

impl EvidenceBuilder {
    fn admit(&mut self, bytes: usize) -> bool {
        if self.limited || bytes > DETAIL_BYTES - self.weight {
            self.limited = true;
            return false;
        }
        self.weight += bytes;
        true
    }

    pub(super) fn admit_occurrence(&mut self, target: &str, context: Option<&str>) -> bool {
        self.admit(size_of::<Occurrence>() + target.len() + context.map_or(0, str::len))
    }

    pub(super) fn file_issue(&mut self, document: usize, reason: CoverageReason) {
        *self.totals.entry(reason).or_default() += 1;
        if !self.admit(size_of::<CoverageRecord<usize>>()) {
            return;
        }
        self.coverage
            .entry(reason)
            .or_default()
            .push(CoverageRecord {
                document,
                span: None,
                target: None,
                syntax_counted: false,
            });
    }

    pub(super) fn reference_issue(
        &mut self,
        document: usize,
        reason: CoverageReason,
        span: Range<usize>,
        target: Option<&str>,
        syntax_counted: bool,
    ) {
        *self.totals.entry(reason).or_default() += 1;
        if !self.admit(size_of::<CoverageRecord<usize>>() + target.map_or(0, str::len)) {
            return;
        }
        let target = target.map(|text| self.targets.intern(text));
        self.coverage
            .entry(reason)
            .or_default()
            .push(CoverageRecord {
                document,
                span: Some(span),
                target,
                syntax_counted,
            });
    }

    pub(super) fn occurrence(
        &mut self,
        document: usize,
        span: Range<usize>,
        kind: Kind,
        written: &str,
        target: &str,
        context: Option<&str>,
    ) -> Occurrence {
        Occurrence(
            document,
            span,
            !written.is_empty(),
            kind,
            self.values.intern(target),
            context.map(|text| self.values.intern(text)),
        )
    }

    pub(super) fn finish(mut self, cells: Vec<Vec<Occurrence>>) -> (EvidenceIndex, CoverageIndex) {
        for issues in self.coverage.values_mut() {
            issues
                .sort_by_key(|issue| (issue.document, issue.span.as_ref().map(|span| span.start)));
        }
        (
            EvidenceIndex {
                texts: self.values.finish(),
                cells,
            },
            CoverageIndex {
                totals: self.totals,
                targets: self.targets.finish(),
                groups: self.coverage,
            },
        )
    }
}
