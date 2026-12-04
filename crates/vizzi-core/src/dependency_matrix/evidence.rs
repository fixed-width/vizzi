use super::{Evidence, Kind};
use crate::model::Snapshot;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap, ops::Range};

/// Compact locations for every counted occurrence, indexed in matrix cell order.
#[derive(Debug, Serialize, Deserialize)]
pub struct EvidenceIndex {
    texts: Vec<String>,
    cells: Vec<Vec<Occurrence>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Occurrence(
    usize,        // Document position in the pinned snapshot.
    Range<usize>, // Written source span.
    bool,         // Whether the reference has a written spelling.
    Kind,
    usize,         // Target in the string table.
    Option<usize>, // Provider context in the string table.
);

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
        let Occurrence(document, span, spelled, kind, target, context) =
            self.cells.get(cell)?.get(index)?;
        let document = snapshot.documents().get(*document)?;
        let written = if *spelled {
            document.resident_source()?.get(span.clone())?
        } else {
            ""
        };
        Some(Evidence {
            source: document.path(),
            target: Cow::Borrowed(self.texts.get(*target)?),
            file: document.id(),
            version: document.version(),
            line: document.lines(span).start,
            kind: *kind,
            written,
            semantic_context: context
                .and_then(|index| self.texts.get(index))
                .map(|text| Cow::Borrowed(text.as_str())),
        })
    }

    /// Estimates resident storage for admission to the native page cache.
    pub fn retained_bytes(&self) -> usize {
        self.texts.capacity() * size_of::<String>()
            + self.texts.iter().map(String::capacity).sum::<usize>()
            + self.cells.capacity() * size_of::<Vec<Occurrence>>()
            + self
                .cells
                .iter()
                .map(|cell| cell.capacity() * (size_of::<Occurrence>() + size_of::<usize>()))
                .sum::<usize>()
    }
}

#[derive(Default)]
pub(super) struct EvidenceBuilder {
    values: BTreeMap<String, usize>,
}

impl EvidenceBuilder {
    fn intern(&mut self, text: &str) -> usize {
        if let Some(index) = self.values.get(text) {
            return *index;
        }
        let index = self.values.len();
        self.values.insert(text.into(), index);
        index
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
            self.intern(target),
            context.map(|text| self.intern(text)),
        )
    }

    pub(super) fn finish(self, cells: Vec<Vec<Occurrence>>) -> EvidenceIndex {
        let mut texts = vec![String::new(); self.values.len()];
        for (text, index) in self.values {
            texts[index] = text;
        }
        EvidenceIndex { texts, cells }
    }
}
