//! Bounded retention for evidence behind displayed matrix projections.

use crate::matrix_settings::InspectorLimits;
use std::{
    borrow::Cow,
    collections::{BTreeMap, VecDeque},
    fs::File,
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    ops::Range,
    sync::{Arc, Mutex},
};
use vizzi_core::{
    dependency_matrix::{
        CoverageIndex, CoverageLocation, CoverageReason, CoverageRecord, EvidenceIndex,
    },
    model::{ContentId, Snapshot, SnapshotId},
};

const COVERAGE_BLOCK_SIZE: usize = 128;

pub(crate) struct StoredEvidence {
    pub(crate) index: EvidenceIndex,
    pub(crate) matching: Mutex<Option<Matching>>,
}

pub(crate) struct Matching {
    pub(crate) cell: usize,
    pub(crate) filter: String,
    pub(crate) regex: bool,
    pub(crate) indexes: Arc<[usize]>,
}

struct Entry<T> {
    key: ContentId,
    snapshot: SnapshotId,
    value: Arc<T>,
    bytes: usize,
}

pub(crate) struct MatrixEvidence {
    evidence: RecentPages<StoredEvidence>,
    coverage: RecentPages<StoredCoverage>,
    #[cfg(test)]
    pub(crate) spill_directory: std::sync::OnceLock<std::path::PathBuf>,
}

#[cfg(test)]
impl Default for MatrixEvidence {
    fn default() -> Self {
        Self::new(InspectorLimits::default(), InspectorLimits::default())
    }
}

impl MatrixEvidence {
    pub(crate) fn new(evidence: InspectorLimits, coverage: InspectorLimits) -> Self {
        Self {
            evidence: RecentPages::new(evidence),
            coverage: RecentPages::new(coverage),
            #[cfg(test)]
            spill_directory: std::sync::OnceLock::new(),
        }
    }

    pub(crate) fn retain(&self, key: ContentId, snapshot: SnapshotId, index: EvidenceIndex) {
        if self.evidence.get(key.as_str(), &snapshot).is_some() {
            return;
        }
        let bytes = index.retained_bytes();
        self.evidence.retain(
            key,
            snapshot,
            StoredEvidence {
                index,
                matching: Mutex::default(),
            },
            bytes,
        );
    }

    pub(crate) fn get(&self, key: &str, snapshot: &SnapshotId) -> Option<Arc<StoredEvidence>> {
        self.evidence.get(key, snapshot)
    }

    pub(crate) fn retain_coverage(
        &self,
        key: ContentId,
        snapshot: SnapshotId,
        index: CoverageIndex,
    ) {
        if self.coverage.page_limit == 0
            || self.coverage.byte_limit == 0
            || self.coverage.get(key.as_str(), &snapshot).is_some()
        {
            return;
        }
        let bytes = index.retained_bytes();
        if bytes <= self.coverage.byte_limit {
            self.coverage
                .retain(key, snapshot, StoredCoverage::Memory(index), bytes);
        } else if let Ok(file) = self
            .coverage_tempfile()
            .and_then(|file| CoverageFile::write(file, &index))
        {
            let bytes = file.retained_bytes();
            self.coverage
                .retain(key, snapshot, StoredCoverage::File(file), bytes);
        }
    }

    fn coverage_tempfile(&self) -> io::Result<File> {
        #[cfg(test)]
        if let Some(path) = self.spill_directory.get() {
            return tempfile::tempfile_in(path);
        }
        tempfile::tempfile()
    }

    pub(crate) fn coverage(&self, key: &str, snapshot: &SnapshotId) -> Option<Arc<StoredCoverage>> {
        self.coverage.get(key, snapshot)
    }
}

struct RecentPages<T> {
    entries: Mutex<VecDeque<Entry<T>>>,
    byte_limit: usize,
    page_limit: usize,
}

impl<T> RecentPages<T> {
    fn new(limits: InspectorLimits) -> Self {
        Self {
            entries: Mutex::default(),
            byte_limit: limits.mib.0,
            page_limit: limits.pages,
        }
    }

    fn retain(&self, key: ContentId, snapshot: SnapshotId, value: T, bytes: usize) {
        if self.page_limit == 0 || self.byte_limit == 0 || bytes > self.byte_limit {
            return;
        }
        let mut pages = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pages.retain(|entry| entry.key != key);
        let mut total = pages.iter().map(|entry| entry.bytes).sum::<usize>();
        while pages.len() >= self.page_limit || total > self.byte_limit - bytes {
            let Some(oldest) = pages.pop_front() else {
                break;
            };
            total -= oldest.bytes;
        }
        pages.push_back(Entry {
            key,
            snapshot,
            value: Arc::new(value),
            bytes,
        });
    }

    fn get(&self, key: &str, snapshot: &SnapshotId) -> Option<Arc<T>> {
        let mut pages = self.entries.lock().ok()?;
        let index = pages
            .iter()
            .position(|entry| entry.key.as_str() == key && &entry.snapshot == snapshot)?;
        let entry = pages.remove(index)?;
        let result = Arc::clone(&entry.value);
        pages.push_back(entry);
        Some(result)
    }
}

pub(crate) enum StoredCoverage {
    Memory(CoverageIndex),
    File(CoverageFile),
}

impl StoredCoverage {
    pub(crate) fn len(&self, reason: CoverageReason) -> usize {
        match self {
            Self::Memory(index) => index.coverage_len(reason),
            Self::File(file) => file.groups.get(&reason).map_or(0, |group| group.count),
        }
    }

    pub(crate) fn locations<'a>(
        &'a self,
        snapshot: &'a Snapshot,
        reason: CoverageReason,
        range: Range<usize>,
    ) -> io::Result<Vec<CoverageLocation<'a>>> {
        let locations = match self {
            Self::Memory(index) => index
                .records(reason, range.start, range.len())
                .map(|record| record.location(snapshot))
                .collect::<Option<_>>(),
            Self::File(file) => file
                .records(reason, range)?
                .into_iter()
                .map(|record| record.location(snapshot))
                .collect(),
        };
        locations
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid coverage location"))
    }
}

pub(crate) struct CoverageFile {
    file: Mutex<File>,
    groups: BTreeMap<CoverageReason, CoverageBlocks>,
}

struct CoverageBlocks {
    count: usize,
    offsets: Vec<u64>,
}

impl CoverageFile {
    fn write(file: File, index: &CoverageIndex) -> io::Result<Self> {
        let mut writer = BufWriter::new(file);
        let mut groups = BTreeMap::new();
        let mut position = 0;
        let mut bytes = Vec::new();
        for (reason, count) in index.coverage_groups() {
            let mut records = index.records(reason, 0, count);
            let mut offsets = vec![position];
            for _ in 0..count.div_ceil(COVERAGE_BLOCK_SIZE) {
                let block: Vec<_> = records.by_ref().take(COVERAGE_BLOCK_SIZE).collect();
                bytes.clear();
                serde_json::to_writer(&mut bytes, &block)?;
                writer.write_all(&bytes)?;
                position += bytes.len() as u64;
                offsets.push(position);
            }
            groups.insert(reason, CoverageBlocks { count, offsets });
        }
        Ok(Self {
            file: Mutex::new(writer.into_inner()?),
            groups,
        })
    }

    fn retained_bytes(&self) -> usize {
        self.groups
            .values()
            .map(|group| {
                size_of::<(CoverageReason, CoverageBlocks)>()
                    + group.offsets.capacity() * size_of::<u64>()
            })
            .sum()
    }

    fn records(
        &self,
        reason: CoverageReason,
        range: Range<usize>,
    ) -> io::Result<Vec<CoverageRecord<Cow<'static, str>>>> {
        if range.is_empty() {
            return Ok(Vec::new());
        }
        let group = self
            .groups
            .get(&reason)
            .filter(|group| range.end <= group.count)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid coverage range"))?;
        let mut file = self
            .file
            .lock()
            .map_err(|_| io::Error::other("Coverage file unavailable"))?;
        let mut result = Vec::with_capacity(range.len());
        for block in range.start / COVERAGE_BLOCK_SIZE..range.end.div_ceil(COVERAGE_BLOCK_SIZE) {
            let offset = group.offsets[block];
            let length = group.offsets[block + 1] - offset;
            file.seek(SeekFrom::Start(offset))?;
            let records: Vec<_> =
                serde_json::from_reader(BufReader::new((&mut *file).take(length)))?;
            let first = block * COVERAGE_BLOCK_SIZE;
            result.extend(
                records
                    .into_iter()
                    .take(range.end - first)
                    .skip(range.start.saturating_sub(first)),
            );
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cache::Cache, engine::Engine, source::Directory};
    use vizzi_core::dependency_matrix::project;

    #[test]
    fn coverage_over_the_memory_limit_pages_from_disk_alongside_counted_evidence() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let first = "import './missing-a.ts';\n".repeat(120);
        let second = "import './missing-b.ts';\n".repeat(40) + "import './a.ts';\n";
        std::fs::write(root.path().join("a.ts"), first).unwrap();
        std::fs::write(root.path().join("b.ts"), second).unwrap();
        let engine = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(cache.path().into()),
            1,
        )
        .unwrap();
        let snapshot = engine.refresh(None, &|| false).unwrap().unwrap().snapshot;
        let matrix = project(&snapshot, ".", 0).unwrap();
        let recent = MatrixEvidence {
            coverage: RecentPages::new(InspectorLimits {
                mib: crate::matrix_settings::CacheBytes(256),
                ..InspectorLimits::default()
            }),
            ..MatrixEvidence::default()
        };
        let evidence_key = ContentId::derive(&[b"evidence"]);
        let coverage_key = ContentId::derive(&[b"coverage"]);
        recent.retain(
            evidence_key.clone(),
            snapshot.id().clone(),
            matrix.evidence_index,
        );
        recent.retain_coverage(
            coverage_key.clone(),
            snapshot.id().clone(),
            matrix.coverage_index,
        );

        let retained = recent
            .coverage(coverage_key.as_str(), snapshot.id())
            .unwrap();
        assert!(matches!(&*retained, StoredCoverage::File(_)));
        assert_eq!(retained.len(CoverageReason::Unmatched), 160);
        let items = retained
            .locations(&snapshot, CoverageReason::Unmatched, 125..141)
            .unwrap();
        assert_eq!(items.len(), 16);
        assert_eq!((items[0].source, items[0].line), ("b.ts", Some(6)));
        assert_eq!(
            (items[15].line, items[15].written),
            (Some(21), Some("'./missing-b.ts'"))
        );
        let counted = recent.get(evidence_key.as_str(), snapshot.id()).unwrap();
        assert_eq!(counted.index.get(&snapshot, 0, 0).unwrap().target, "a.ts");
    }
}
