//! Bounded retention for evidence behind displayed matrix projections.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
use vizzi_core::{
    dependency_matrix::EvidenceIndex,
    model::{ContentId, SnapshotId},
};

const RETAINED_BYTES: usize = 32 * 1024 * 1024;
const RETAINED_PAGES: usize = 24;

pub(crate) struct StoredEvidence {
    pub(crate) snapshot: SnapshotId,
    pub(crate) index: EvidenceIndex,
    pub(crate) matching: Mutex<Option<Matching>>,
}

pub(crate) struct Matching {
    pub(crate) cell: usize,
    pub(crate) filter: String,
    pub(crate) regex: bool,
    pub(crate) indexes: Arc<[usize]>,
}

struct Entry {
    key: ContentId,
    evidence: Arc<StoredEvidence>,
    bytes: usize,
}

#[derive(Default)]
pub(crate) struct MatrixEvidence(Mutex<VecDeque<Entry>>);

impl MatrixEvidence {
    pub(crate) fn retain(&self, key: ContentId, snapshot: SnapshotId, index: EvidenceIndex) {
        let bytes = index.retained_bytes();
        if bytes > RETAINED_BYTES {
            return;
        }
        let mut pages = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pages.retain(|entry| entry.key != key);
        let mut total = bytes + pages.iter().map(|entry| entry.bytes).sum::<usize>();
        while pages.len() >= RETAINED_PAGES || total > RETAINED_BYTES {
            let Some(oldest) = pages.pop_front() else {
                break;
            };
            total -= oldest.bytes;
        }
        pages.push_back(Entry {
            key,
            bytes,
            evidence: Arc::new(StoredEvidence {
                snapshot,
                index,
                matching: Mutex::default(),
            }),
        });
    }

    pub(crate) fn get(&self, key: &str, snapshot: &SnapshotId) -> Option<Arc<StoredEvidence>> {
        let mut pages = self.0.lock().ok()?;
        let index = pages
            .iter()
            .position(|entry| entry.key.as_str() == key && &entry.evidence.snapshot == snapshot)?;
        let entry = pages.remove(index)?;
        let result = Arc::clone(&entry.evidence);
        pages.push_back(entry);
        Some(result)
    }
}
