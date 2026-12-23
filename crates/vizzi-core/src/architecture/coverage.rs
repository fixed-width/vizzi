//! Explanations may include captured setting names, never resolved values.
use crate::model::{Document, DocumentVersion, FileId, Snapshot};
use serde::Serialize;
use std::collections::BTreeMap;

const MAX_LOCATIONS: usize = 8;

/// A provider-defined reason. All text is static so bindings cannot be interpolated.
#[derive(Debug, Clone, Copy)]
pub struct Reason {
    code: &'static str,
    label: &'static str,
    action: &'static str,
}

impl Reason {
    /// Define a stable code, reader-facing explanation and suggested next step.
    pub const fn new(code: &'static str, label: &'static str, action: &'static str) -> Self {
        Self {
            code,
            label,
            action,
        }
    }
}

#[derive(Debug, Serialize)]
struct Location {
    file: FileId,
    version: DocumentVersion,
    path: String,
    line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    setting: Option<String>,
}

#[derive(Debug, Serialize)]
struct Group {
    label: &'static str,
    action: &'static str,
    count: usize,
    locations: Vec<Location>,
}

/// Counts and representative locations retained even when the graph is rejected.
#[derive(Debug, Default, Serialize)]
#[serde(transparent)]
pub struct Coverage(BTreeMap<&'static str, Group>);

impl Coverage {
    /// Total occurrences across all reasons, including unsampled locations.
    pub fn total(&self) -> usize {
        self.0.values().map(|g| g.count).sum()
    }

    fn increment(&mut self, reason: Reason) -> &mut Group {
        let group = self.0.entry(reason.code).or_insert_with(|| Group {
            label: reason.label,
            action: reason.action,
            count: 0,
            locations: Vec::new(),
        });
        group.count += 1;
        group
    }

    /// Record a reason without a source site, for example invalid transient input.
    pub fn note(&mut self, reason: Reason) {
        self.increment(reason);
    }

    /// Count one occurrence. Pass no line for whole files skipped before parsing.
    pub fn record(&mut self, reason: Reason, doc: &Document, line: Option<usize>) {
        self.push(reason, doc.id(), doc.version(), doc.path(), line, None);
    }

    pub(super) fn record_site(&mut self, reason: Reason, site: &super::Site) {
        self.push(
            reason,
            &site.file,
            &site.version,
            &site.path,
            Some(site.line),
            None,
        );
    }

    pub(super) fn non_address(&mut self, doc: &Document, line: usize, name: &str) {
        self.push(
            NON_ADDRESS,
            doc.id(),
            doc.version(),
            doc.path(),
            Some(line),
            Some(name),
        );
    }

    fn push(
        &mut self,
        reason: Reason,
        file: &FileId,
        version: &DocumentVersion,
        path: &str,
        line: Option<usize>,
        setting: Option<&str>,
    ) {
        let locations = &mut self.increment(reason).locations;
        if locations.len() < MAX_LOCATIONS
            && !locations
                .iter()
                .any(|s| &s.file == file && s.line == line && s.setting.as_deref() == setting)
        {
            locations.push(Location {
                file: file.clone(),
                version: version.clone(),
                path: path.to_owned(),
                line,
                setting: setting.map(str::to_owned),
            });
        }
    }

    pub(super) fn valid(&self, snapshot: &Snapshot) -> bool {
        self.0.values().flat_map(|group| &group.locations).all(|s| {
            snapshot.file_by_path(&s.path).is_some_and(|doc| {
                doc.id() == &s.file
                    && doc.version() == &s.version
                    && s.line
                        .is_none_or(|line| (1..=doc.captured().line_count()).contains(&line))
            })
        })
    }
}

pub(super) const FILE_SIZE: Reason = Reason::new(
    "file_size",
    "File exceeds 1 MiB",
    "Split the file into smaller supported inputs before refreshing.",
);
pub(super) const ENCODING: Reason = Reason::new(
    "invalid_encoding",
    "File is not UTF-8",
    "Use a UTF-8 copy of the file.",
);
pub(super) const YAML: Reason = Reason::new(
    "invalid_yaml",
    "Invalid YAML",
    "Check the syntax of the selected file and refresh after saving.",
);
pub(super) const CONFLICT: Reason = Reason::new(
    "conflicting_declarations",
    "Conflicting declarations",
    "Choose a single environment or remove duplicate declarations. No target was chosen.",
);
pub(super) const GRAPH_LIMIT: Reason = Reason::new(
    "graph_limit",
    "Map limit reached",
    "Narrow the selection. A full map supports 512 nodes and 4,096 references. A paged map supports 4,096 nodes and 32,768 references.",
);
pub(super) const UNKNOWN: Reason = Reason::new(
    "unknown_destination",
    "No destination in this selection",
    "Check the destination name and selected inputs. A missing match does not establish an external service.",
);
pub(super) const NON_ADDRESS: Reason = Reason::new(
    "non_address",
    "Environment variables without a service address",
    "Vizzi looks for a URL or host and port. Ordinary settings like log levels can be ignored.",
);
