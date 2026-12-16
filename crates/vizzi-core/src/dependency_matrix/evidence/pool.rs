use super::{CoverageIndex, CoverageReason, CoverageRecord, EvidenceIndex, Kind, Occurrence};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    hash::Hash,
};

type EvidenceRecord = (usize, usize, usize, bool, Kind, usize, Option<usize>);
type IssueRecord = (usize, Option<(usize, usize)>, Option<usize>, bool);

/// Shared inspector records for completed pages from a single capture.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct IndexPool {
    texts: Vec<String>,
    evidence: Vec<EvidenceRecord>,
    coverage: Vec<IssueRecord>,
}

/// Ordered inspector membership for one page in an [`IndexPool`].
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct PageIndexes {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    totals: BTreeMap<CoverageReason, usize>,
    evidence: Option<Vec<Vec<usize>>>,
    coverage: Option<BTreeMap<CoverageReason, Vec<usize>>>,
}

impl IndexPool {
    /// Interns a page without changing the order or multiplicity of its records.
    pub fn archive(
        &mut self,
        evidence: Option<&EvidenceIndex>,
        coverage: Option<&CoverageIndex>,
    ) -> PageIndexes {
        let mut texts = Interner::new(&mut self.texts);
        let evidence = evidence.map(|index| {
            let names: Vec<_> = index
                .texts
                .iter()
                .map(|text| texts.intern(text.clone()))
                .collect();
            let mut records = Interner::new(&mut self.evidence);
            index
                .cells
                .iter()
                .map(|cell| {
                    cell.iter()
                        .map(|entry| {
                            records.intern((
                                entry.0,
                                entry.1.start,
                                entry.1.end,
                                entry.2,
                                entry.3,
                                names[entry.4],
                                entry.5.map(|id| names[id]),
                            ))
                        })
                        .collect()
                })
                .collect()
        });
        let totals = coverage
            .map(|index| index.totals.clone())
            .unwrap_or_default();
        let coverage = coverage.map(|index| {
            let names: Vec<_> = index
                .targets
                .iter()
                .map(|text| texts.intern(text.clone()))
                .collect();
            let mut records = Interner::new(&mut self.coverage);
            index
                .groups
                .iter()
                .map(|(&reason, entries)| {
                    (
                        reason,
                        entries
                            .iter()
                            .map(|entry| {
                                records.intern((
                                    entry.document,
                                    entry.span.as_ref().map(|span| (span.start, span.end)),
                                    entry.target.map(|id| names[id]),
                                    entry.syntax_counted,
                                ))
                            })
                            .collect(),
                    )
                })
                .collect()
        });
        PageIndexes {
            evidence,
            coverage,
            totals,
        }
    }

    /// Reconstructs a completed page's evidence from its saved selection.
    pub fn evidence(&self, page: &PageIndexes) -> Option<EvidenceIndex> {
        let mut names = Vec::new();
        let mut texts = Remap::new(&self.texts, &mut names);
        let cells = page
            .evidence
            .as_ref()?
            .iter()
            .map(|cell| {
                cell.iter()
                    .map(|&id| {
                        let &(document, start, end, written, kind, target, context) =
                            self.evidence.get(id)?;
                        let target = texts.text(target)?;
                        let context = texts.optional_text(context)?;
                        Some(Occurrence(
                            document,
                            start..end,
                            written,
                            kind,
                            target,
                            context,
                        ))
                    })
                    .collect::<Option<_>>()
            })
            .collect::<Option<_>>()?;
        Some(EvidenceIndex {
            texts: names,
            cells,
        })
    }

    /// Reconstructs a completed page's coverage from its saved selection.
    pub fn coverage(&self, page: &PageIndexes) -> Option<CoverageIndex> {
        let mut names = Vec::new();
        let mut texts = Remap::new(&self.texts, &mut names);
        let groups = page
            .coverage
            .as_ref()?
            .iter()
            .map(|(&reason, entries)| {
                let records = entries
                    .iter()
                    .map(|&id| {
                        let &(document, span, target, syntax_counted) = self.coverage.get(id)?;
                        Some(CoverageRecord {
                            document,
                            span: span.map(|(start, end)| start..end),
                            target: texts.optional_text(target)?,
                            syntax_counted,
                        })
                    })
                    .collect::<Option<_>>()?;
                Some((reason, records))
            })
            .collect::<Option<_>>()?;
        Some(CoverageIndex {
            totals: page.totals.clone(),
            targets: names,
            groups,
        })
    }

    /// Discards unreferenced records and updates the remaining selections.
    pub fn compact<'a>(&mut self, pages: impl Iterator<Item = &'a mut PageIndexes>) -> Option<()> {
        let old = std::mem::take(self);
        let mut texts = Remap::new(&old.texts, &mut self.texts);
        let mut evidence = Remap::new(&old.evidence, &mut self.evidence);
        let mut coverage = Remap::new(&old.coverage, &mut self.coverage);
        for page in pages {
            for id in page.evidence.iter_mut().flatten().flatten() {
                *id = evidence.map(*id, |&(doc, start, end, written, kind, target, context)| {
                    let target = texts.text(target)?;
                    let context = texts.optional_text(context)?;
                    Some((doc, start, end, written, kind, target, context))
                })?;
            }
            for id in page
                .coverage
                .iter_mut()
                .flat_map(BTreeMap::values_mut)
                .flatten()
            {
                *id = coverage.map(*id, |&(doc, span, target, counted)| {
                    let target = texts.optional_text(target)?;
                    Some((doc, span, target, counted))
                })?;
            }
        }
        Some(())
    }
}

struct Interner<'a, T> {
    entries: &'a mut Vec<T>,
    ids: HashMap<T, usize>,
}

impl<'a, T: Clone + Eq + Hash> Interner<'a, T> {
    fn new(entries: &'a mut Vec<T>) -> Self {
        let ids = entries
            .iter()
            .cloned()
            .enumerate()
            .map(|(id, entry)| (entry, id))
            .collect();
        Self { entries, ids }
    }

    fn intern(&mut self, entry: T) -> usize {
        *self.ids.entry(entry.clone()).or_insert_with(|| {
            let id = self.entries.len();
            self.entries.push(entry);
            id
        })
    }
}

struct Remap<'a, T> {
    previous: &'a [T],
    retained: &'a mut Vec<T>,
    ids: Vec<Option<usize>>,
}

impl<'a, T> Remap<'a, T> {
    fn new(previous: &'a [T], retained: &'a mut Vec<T>) -> Self {
        Self {
            previous,
            retained,
            ids: vec![None; previous.len()],
        }
    }

    fn map(&mut self, id: usize, update: impl FnOnce(&T) -> Option<T>) -> Option<usize> {
        let mapped = self.ids.get_mut(id)?;
        if let Some(new) = *mapped {
            return Some(new);
        }
        let new = self.retained.len();
        self.retained.push(update(self.previous.get(id)?)?);
        *mapped = Some(new);
        Some(new)
    }
}

impl Remap<'_, String> {
    fn text(&mut self, id: usize) -> Option<usize> {
        self.map(id, |text| Some(text.clone()))
    }

    fn optional_text(&mut self, id: Option<usize>) -> Option<Option<usize>> {
        match id {
            Some(id) => self.text(id).map(Some),
            None => Some(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dependency_matrix::evidence::EvidenceBuilder;

    #[test]
    fn compaction_keeps_shared_cell_records_and_page_specific_coverage() {
        let entry = |counted| {
            let mut builder = EvidenceBuilder::default();
            let hit = builder.occurrence(
                0,
                12..18,
                Kind::ResolvedCall,
                "target",
                "lib.rs",
                Some("context"),
            );
            builder.reference_issue(0, CoverageReason::SemanticUnmatched, 24..30, None, counted);
            let cells = if counted {
                vec![vec![], vec![hit]]
            } else {
                vec![vec![hit]]
            };
            builder.finish(cells)
        };
        let mut pool = IndexPool::default();
        let (evidence, coverage) = entry(false);
        let _root = pool.archive(Some(&evidence), Some(&coverage));
        let (evidence, coverage) = entry(true);
        let mut child = pool.archive(Some(&evidence), Some(&coverage));
        assert_eq!(pool.evidence.len(), 1);
        assert_eq!(pool.coverage.len(), 2);

        pool.compact(std::iter::once(&mut child)).unwrap();
        assert_eq!(pool.evidence.len(), 1);
        assert_eq!(pool.coverage.len(), 1);
        assert_eq!(pool.evidence(&child).unwrap().cell_len(1), Some(1));
        let coverage = pool.coverage(&child).unwrap();
        let issue = coverage
            .records(CoverageReason::SemanticUnmatched, 0, 1)
            .next()
            .unwrap();
        assert!(issue.syntax_counted);
    }
}
