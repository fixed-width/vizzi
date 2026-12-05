//! Native checkpoints for rebuildable Dependency matrix data.

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};
use vizzi_core::{
    dependency_matrix::{CoverageIndex, EvidenceIndex, MatrixLimits, MatrixProjector, MatrixScans},
    model::{ContentId, SnapshotId},
};

const FORMAT: &str = "vizzi-dependency-matrix";
const PREFIX: &[u8] = b"{\"format\":\"vizzi-dependency-matrix\",";
const SCHEMA: u32 = 2;
const FILE_BYTES: usize = 32 * 1024 * 1024;
pub(crate) const PAGE_BYTES: usize = 8 * 1024 * 1024;
const PAGE_LIMIT: usize = 24;

#[derive(PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PageKey {
    scope: String,
    offset: usize,
    configuration: String,
    #[serde(default)]
    analysis: String,
    #[serde(default)]
    limits: MatrixLimits,
}

impl PageKey {
    pub(crate) fn new(
        scope: String,
        offset: usize,
        configuration: String,
        limits: MatrixLimits,
    ) -> Self {
        static ANALYSIS: OnceLock<String> = OnceLock::new();
        let analysis = ANALYSIS.get_or_init(|| {
            blake3::Hasher::new()
                .update(vizzi_core::dependency_matrix::analysis_version().as_bytes())
                .update(include_bytes!("server/dependency_matrix.rs"))
                .finalize()
                .to_hex()
                .to_string()
        });
        Self {
            scope,
            offset,
            configuration,
            analysis: analysis.clone(),
            limits,
        }
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SavedPage {
    pub(crate) key: PageKey,
    pub(crate) matrix: Box<RawValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) evidence: Option<Box<RawValue>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) coverage: Option<Box<RawValue>>,
}

impl SavedPage {
    fn bytes(&self) -> usize {
        self.matrix.get().len()
            + self
                .evidence
                .as_ref()
                .map_or(0, |evidence| evidence.get().len())
            + self
                .coverage
                .as_ref()
                .map_or(0, |coverage| coverage.get().len())
    }
}

pub(crate) struct RestoredPage {
    pub(crate) matrix: Vec<u8>,
    pub(crate) evidence: Option<(ContentId, EvidenceIndex)>,
    pub(crate) coverage: Option<(ContentId, CoverageIndex)>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Pages {
    snapshot: SnapshotId,
    entries: VecDeque<Arc<SavedPage>>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Data {
    scans: Option<Arc<MatrixScans>>,
    pages: Option<Pages>,
}

#[derive(Serialize, Deserialize)]
struct Record<T> {
    format: String,
    schema: u32,
    checksum: String,
    data: T,
}

#[derive(Default)]
struct State {
    data: Data,
    loaded: bool,
    dirty: bool,
}

pub(crate) struct MatrixCache {
    path: PathBuf,
    state: Mutex<State>,
    #[cfg(test)]
    after_stage: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl MatrixCache {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            state: Mutex::default(),
            #[cfg(test)]
            after_stage: Mutex::default(),
        }
    }

    pub(crate) fn prepare(&self, projector: &MatrixProjector) {
        if let Ok(mut state) = self.state.lock()
            && !state.loaded
        {
            state.data = load(&self.path).unwrap_or_default();
            if let Some(scans) = &state.data.scans {
                projector.restore_scans(scans.as_ref().clone());
            }
            state.loaded = true;
        }
    }

    pub(crate) fn restored_page(
        &self,
        snapshot: &SnapshotId,
        key: &PageKey,
    ) -> Option<RestoredPage> {
        let state = self.state.lock().ok()?;
        let pages = state.data.pages.as_ref()?;
        if &pages.snapshot != snapshot {
            return None;
        }
        let page = pages.entries.iter().find(|page| &page.key == key)?;
        let mut data: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(page.matrix.get()).ok()?;
        let evidence = if let Some(index) = &page.evidence {
            let key = serde_json::from_value(data.get("evidence_key")?.clone()).ok()?;
            Some((key, serde_json::from_str(index.get()).ok()?))
        } else {
            None
        };
        let coverage = if let Some(index) = &page.coverage {
            let key = serde_json::from_value(data.get("coverage_key")?.clone()).ok()?;
            Some((key, serde_json::from_str(index.get()).ok()?))
        } else {
            None
        };
        data.insert("saved_scan".into(), true.into());
        Some(RestoredPage {
            matrix: serde_json::to_vec(&data).ok()?,
            evidence,
            coverage,
        })
    }

    pub(crate) fn checkpoint<E>(
        &self,
        projector: &MatrixProjector,
        snapshot: &SnapshotId,
        page: Option<SavedPage>,
        validate: impl FnOnce() -> Result<(), E>,
    ) -> Result<(), E> {
        let Ok(mut state) = self.state.lock() else {
            return validate();
        };
        if let Some(scans) = projector.take_scan_checkpoint() {
            state.data.scans = Some(Arc::new(scans));
            state.dirty = true;
        }
        let page = page.filter(|page| page.bytes() <= PAGE_BYTES);
        if !state.dirty && page.is_none() {
            return validate();
        }
        let mut data = state.data.clone();
        if let Some(page) = page {
            let pages = data.pages.get_or_insert_with(|| Pages {
                snapshot: snapshot.clone(),
                entries: VecDeque::new(),
            });
            if &pages.snapshot != snapshot {
                pages.snapshot.clone_from(snapshot);
                pages.entries.clear();
            }
            pages.entries.retain(|previous| page.key != previous.key);
            let mut bytes = page.bytes()
                + pages
                    .entries
                    .iter()
                    .map(|entry| entry.bytes())
                    .sum::<usize>();
            while pages.entries.len() >= PAGE_LIMIT || bytes > PAGE_BYTES {
                let Some(oldest) = pages.entries.pop_front() else {
                    break;
                };
                bytes -= oldest.bytes();
            }
            pages.entries.push_back(Arc::new(page));
        }
        let mut staged = stage(&self.path, &data);
        if staged
            .as_ref()
            .is_err_and(|error| error.kind() == io::ErrorKind::FileTooLarge)
            && data.pages.take().is_some()
        {
            staged = stage(&self.path, &data);
        }
        #[cfg(test)]
        if staged.is_ok()
            && let Some(after_stage) = self.after_stage.lock().unwrap().take()
        {
            after_stage();
        }
        validate()?;
        state.dirty = staged.and_then(|file| publish(&self.path, file)).is_err();
        state.data = data;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn after_next_stage(&self, after_stage: impl FnOnce() + Send + 'static) {
        *self.after_stage.lock().unwrap() = Some(Box::new(after_stage));
    }
}

fn load(path: &Path) -> Option<Data> {
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > FILE_BYTES || !bytes.starts_with(PREFIX) {
        return None;
    }
    let record: Record<&RawValue> = serde_json::from_slice(&bytes).ok()?;
    let payload = record.data.get();
    if record.format != FORMAT
        || !matches!(record.schema, 1 | SCHEMA)
        || record.checksum != blake3::hash(payload.as_bytes()).to_hex().as_str()
    {
        return None;
    }
    serde_json::from_str(payload).ok()
}

fn stage(path: &Path, data: &Data) -> io::Result<tempfile::NamedTempFile> {
    let payload = serde_json::to_vec(data)?;
    let bytes = serde_json::to_vec(&Record {
        format: FORMAT.to_owned(),
        schema: SCHEMA,
        checksum: blake3::hash(&payload).to_hex().to_string(),
        data,
    })?;
    if bytes.len() > FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "Matrix cache exceeds its size limit",
        ));
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Matrix cache must have a parent directory"))?;
    fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(&bytes)?;
    Ok(temporary)
}

fn publish(path: &Path, temporary: tempfile::NamedTempFile) -> io::Result<()> {
    match temporary.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
            if !fs::symlink_metadata(path)?.is_file() {
                return Err(error.error);
            }
            let mut prefix = [0; PREFIX.len()];
            File::open(path)?.read_exact(&mut prefix)?;
            if prefix != PREFIX {
                return Err(error.error);
            }
            error.file.persist(path)?;
            Ok(())
        }
        Err(error) => Err(error.error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_rejects_a_page_from_an_older_analysis_build() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("matrix.json");
        let snapshot = SnapshotId::derive(&[b"fixture"]);
        let projector = MatrixProjector::default();
        let mut old = PageKey::new(".".into(), 0, "provider".into(), projector.limits());
        old.analysis = "previous-build".into();
        MatrixCache::new(path.clone())
            .checkpoint(
                &projector,
                &snapshot,
                Some(SavedPage {
                    key: old,
                    matrix: RawValue::from_string(r#"{"cells":[]}"#.into()).unwrap(),
                    evidence: None,
                    coverage: None,
                }),
                || Ok::<_, ()>(()),
            )
            .unwrap();

        let reopened = MatrixCache::new(path);
        reopened.prepare(&projector);
        let mut previous_build = PageKey::new(".".into(), 0, "provider".into(), projector.limits());
        previous_build.analysis = "previous-build".into();
        assert!(reopened.restored_page(&snapshot, &previous_build).is_some());
        let current_build = PageKey::new(".".into(), 0, "provider".into(), projector.limits());
        assert!(reopened.restored_page(&snapshot, &current_build).is_none());
    }

    #[test]
    fn reopening_requires_both_matrix_limits_to_match() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("matrix.json");
        let snapshot = SnapshotId::derive(&[b"fixture"]);
        let projector = MatrixProjector::default();
        let limits = projector.limits();
        let key = |limits| PageKey::new(".".into(), 0, "provider".into(), limits);
        MatrixCache::new(path.clone())
            .checkpoint(
                &projector,
                &snapshot,
                Some(SavedPage {
                    key: key(limits),
                    matrix: RawValue::from_string(r#"{"cells":[]}"#.into()).unwrap(),
                    evidence: None,
                    coverage: None,
                }),
                || Ok::<_, ()>(()),
            )
            .unwrap();
        let reopened = MatrixCache::new(path);
        reopened.prepare(&projector);
        assert!(reopened.restored_page(&snapshot, &key(limits)).is_some());
        for changed in [
            MatrixLimits {
                external_columns: 32,
                ..limits
            },
            MatrixLimits {
                semantic_positions_per_file: 64,
                ..limits
            },
        ] {
            assert!(reopened.restored_page(&snapshot, &key(changed)).is_none());
        }
    }
}
