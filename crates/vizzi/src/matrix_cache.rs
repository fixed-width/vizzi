//! Native checkpoints for rebuildable Dependency matrix data.

use crate::matrix_settings::DiskLimits;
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

impl Pages {
    fn trim(&mut self, limits: DiskLimits) {
        let page_bytes = limits.pages_mib.0.min(limits.file_mib.0);
        self.entries.retain(|page| page.bytes() <= page_bytes);
        let mut bytes = self.entries.iter().map(|page| page.bytes()).sum::<usize>();
        while self.entries.len() > limits.pages || bytes > page_bytes {
            let Some(oldest) = self.entries.pop_front() else {
                break;
            };
            bytes -= oldest.bytes();
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Data {
    scans: Option<Arc<MatrixScans>>,
    pages: Option<Pages>,
}

impl Data {
    fn fit(&mut self, file_bytes: usize) -> io::Result<()> {
        let scans = self.scans.take();
        let mut size = checkpoint_size(self)?;
        while size > file_bytes {
            let removed = self
                .pages
                .as_mut()
                .and_then(|pages| pages.entries.pop_front());
            if removed.is_none() {
                return Err(file_too_large());
            }
            size = checkpoint_size(self)?;
        }
        if let Some(scans) = scans {
            let mut scans = Arc::unwrap_or_clone(scans);
            let without_null = size - b"null".len();
            if scans.retain_for_json(file_bytes - without_null)? {
                self.scans = Some(Arc::new(scans));
            }
        }
        Ok(())
    }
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
    limits: DiskLimits,
    state: Mutex<State>,
    #[cfg(test)]
    after_stage: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl MatrixCache {
    pub(crate) fn new(path: PathBuf, limits: DiskLimits) -> Self {
        Self {
            path,
            limits,
            state: Mutex::default(),
            #[cfg(test)]
            after_stage: Mutex::default(),
        }
    }

    pub(crate) fn prepare(&self, projector: &MatrixProjector) {
        if let Ok(mut state) = self.state.lock()
            && !state.loaded
        {
            state.data = load(&self.path, self.limits.file_mib.0).unwrap_or_default();
            if let Some(pages) = &mut state.data.pages {
                pages.trim(self.limits);
            }
            if let Some(scans) = state.data.scans.take() {
                projector.restore_scans(Arc::unwrap_or_clone(scans));
                state.data.scans = projector.retained_scans().map(Arc::new);
            }
            state.loaded = true;
        }
    }

    pub(crate) fn saves_pages(&self) -> bool {
        self.limits.pages != 0 && self.limits.pages_mib.0 != 0 && self.limits.file_mib.0 != 0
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
        let file_bytes = self.limits.file_mib.0;
        if file_bytes == 0 {
            return validate();
        }
        let Ok(mut state) = self.state.lock() else {
            return validate();
        };
        if let Some(scans) = projector.take_scan_checkpoint() {
            state.data.scans = Some(Arc::new(scans));
            state.dirty = true;
        }
        let page = page
            .filter(|page| {
                self.saves_pages() && page.bytes() <= self.limits.pages_mib.0.min(file_bytes)
            })
            .map(Arc::new)
            .filter(|page| {
                let individual = Data {
                    scans: None,
                    pages: Some(Pages {
                        snapshot: snapshot.clone(),
                        entries: VecDeque::from([Arc::clone(page)]),
                    }),
                };
                checkpoint_size(&individual).is_ok_and(|size| size <= file_bytes)
            });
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
            pages.entries.push_back(page);
            pages.trim(self.limits);
        }
        let mut staged = stage(&self.path, &data, file_bytes);
        if staged
            .as_ref()
            .is_err_and(|error| error.kind() == io::ErrorKind::FileTooLarge)
        {
            staged = data
                .fit(file_bytes)
                .and_then(|()| stage(&self.path, &data, file_bytes));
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

fn load(path: &Path, file_bytes: usize) -> Option<Data> {
    if file_bytes == 0 {
        return None;
    }
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > file_bytes as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take((file_bytes as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > file_bytes || !bytes.starts_with(PREFIX) {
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

#[derive(Default)]
struct EncodedSize(usize);

impl Write for EncodedSize {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn checkpoint_size(data: &Data) -> io::Result<usize> {
    let mut size = EncodedSize::default();
    serde_json::to_writer(
        &mut size,
        &Record {
            format: FORMAT.to_owned(),
            schema: SCHEMA,
            checksum: "0".repeat(blake3::OUT_LEN * 2),
            data,
        },
    )?;
    Ok(size.0)
}

fn file_too_large() -> io::Error {
    io::Error::new(
        io::ErrorKind::FileTooLarge,
        "Matrix cache exceeds its size limit",
    )
}

fn stage(path: &Path, data: &Data, file_bytes: usize) -> io::Result<tempfile::NamedTempFile> {
    let payload = serde_json::value::to_raw_value(data)?;
    if payload.get().len() >= file_bytes {
        return Err(file_too_large());
    }
    let bytes = serde_json::to_vec(&Record {
        format: FORMAT.to_owned(),
        schema: SCHEMA,
        checksum: blake3::hash(payload.get().as_bytes()).to_hex().to_string(),
        data: payload,
    })?;
    if bytes.len() > file_bytes {
        return Err(file_too_large());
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
    use crate::{cache::Cache, engine::Engine, matrix_settings::CacheBytes, source::Directory};
    use vizzi_core::dependency_matrix::ScanCacheLimits;

    fn source_scans() -> (SnapshotId, MatrixProjector) {
        let root = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        for index in 0..8 {
            fs::write(
                root.path().join(format!("app{index}.ts")),
                format!("import './missing{index}.ts';"),
            )
            .unwrap();
            fs::write(
                root.path().join(format!("lib{index}.rs")),
                format!("mod missing{index};"),
            )
            .unwrap();
        }
        let engine = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(storage.path().into()),
            1,
        )
        .unwrap();
        let snapshot = engine.refresh(None, &|| false).unwrap().unwrap().snapshot;
        let projector = MatrixProjector::default();
        projector
            .project_source_cancellable(&snapshot, ".", 0, &|_| true, &|| false)
            .unwrap()
            .unwrap();
        (snapshot.id().clone(), projector)
    }

    fn page(scope: &str, matrix: Box<RawValue>) -> SavedPage {
        SavedPage {
            key: PageKey::new(scope.into(), 0, "provider".into(), MatrixLimits::default()),
            matrix,
            evidence: None,
            coverage: None,
        }
    }

    #[test]
    fn disabled_source_caches_remove_loaded_scans_from_the_next_checkpoint() {
        let storage = tempfile::tempdir().unwrap();
        let path = storage.path().join("matrix.json");
        let limits = DiskLimits::default();
        let (snapshot, projector) = source_scans();
        MatrixCache::new(path.clone(), limits)
            .checkpoint(&projector, &snapshot, None, || Ok::<_, ()>(()))
            .unwrap();
        assert!(load(&path, limits.file_mib.0).unwrap().scans.is_some());

        let disabled = MatrixProjector::with_cache_limits(
            MatrixLimits::default(),
            ScanCacheLimits {
                reference_scans: 0,
                position_files: 0,
                ..ScanCacheLimits::default()
            },
        );
        let reopened = MatrixCache::new(path.clone(), limits);
        reopened.prepare(&disabled);
        reopened
            .checkpoint(
                &disabled,
                &snapshot,
                Some(page(".", RawValue::from_string("{}".into()).unwrap())),
                || Ok::<_, ()>(()),
            )
            .unwrap();
        assert!(load(&path, limits.file_mib.0).unwrap().scans.is_none());
    }

    #[test]
    fn small_scan_only_checkpoint_saves_a_subset_of_both_source_caches() {
        let storage = tempfile::tempdir().unwrap();
        let path = storage.path().join("matrix.json");
        let (snapshot, projector) = source_scans();
        let limits = DiskLimits {
            pages: 0,
            file_mib: CacheBytes(1024),
            ..DiskLimits::default()
        };
        MatrixCache::new(path.clone(), limits)
            .checkpoint(&projector, &snapshot, None, || Ok::<_, ()>(()))
            .unwrap();

        let saved = load(&path, limits.file_mib.0).expect("the scan-only checkpoint should fit");
        assert!(saved.pages.is_none());
        let scans = serde_json::to_value(saved.scans.unwrap()).unwrap();
        for family in ["references", "sites"] {
            assert!(
                (1..16).contains(&scans[family].as_array().unwrap().len()),
                "{family}"
            );
        }
    }

    #[test]
    fn page_that_exceeds_file_limit_with_its_envelope_preserves_the_previous_page() {
        let storage = tempfile::tempdir().unwrap();
        let path = storage.path().join("matrix.json");
        let snapshot = SnapshotId::derive(&[b"fixture"]);
        let projector = MatrixProjector::default();
        let limits = DiskLimits {
            file_mib: CacheBytes(1024),
            ..DiskLimits::default()
        };
        let cache = MatrixCache::new(path.clone(), limits);
        let previous = || page(".", RawValue::from_string("{}".into()).unwrap());
        let empty = r#"{"fixture":""}"#;
        let oversized = page(
            "src",
            RawValue::from_string(format!(
                r#"{{"fixture":"{}"}}"#,
                "a".repeat(limits.file_mib.0 - empty.len())
            ))
            .unwrap(),
        );
        assert_eq!(oversized.bytes(), limits.file_mib.0);
        for page in [previous(), oversized] {
            cache
                .checkpoint(&projector, &snapshot, Some(page), || Ok::<_, ()>(()))
                .unwrap();
        }

        assert!(cache.restored_page(&snapshot, &previous().key).is_some());
        let reopened = MatrixCache::new(path, limits);
        reopened.prepare(&projector);
        assert!(reopened.restored_page(&snapshot, &previous().key).is_some());
    }

    #[test]
    fn reopening_retains_large_root_and_directory_pages() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("matrix.json");
        let snapshot = SnapshotId::derive(&[b"fixture"]);
        let projector = MatrixProjector::default();
        let key =
            |scope: &str| PageKey::new(scope.into(), 0, "provider".into(), projector.limits());
        let cache = MatrixCache::new(path.clone(), DiskLimits::default());
        for scope in [".", "src"] {
            cache
                .checkpoint(
                    &projector,
                    &snapshot,
                    Some(SavedPage {
                        key: key(scope),
                        matrix: padded_matrix(5),
                        evidence: None,
                        coverage: None,
                    }),
                    || Ok::<_, ()>(()),
                )
                .unwrap();
        }

        let reopened = MatrixCache::new(path.clone(), DiskLimits::default());
        reopened.prepare(&projector);
        for scope in [".", "src"] {
            assert!(
                reopened.restored_page(&snapshot, &key(scope)).is_some(),
                "scope {scope}"
            );
        }
        for limits in [
            DiskLimits {
                pages: 1,
                ..DiskLimits::default()
            },
            DiskLimits {
                pages_mib: crate::matrix_settings::CacheBytes(8 * 1024 * 1024),
                ..DiskLimits::default()
            },
        ] {
            let reopened = MatrixCache::new(path.clone(), limits);
            reopened.prepare(&projector);
            assert!(reopened.restored_page(&snapshot, &key(".")).is_none());
            assert!(reopened.restored_page(&snapshot, &key("src")).is_some());
        }
        let smaller_file = MatrixCache::new(
            path,
            DiskLimits {
                file_mib: crate::matrix_settings::CacheBytes(8 * 1024 * 1024),
                ..DiskLimits::default()
            },
        );
        smaller_file.prepare(&projector);
        assert!(smaller_file.restored_page(&snapshot, &key("src")).is_none());
    }

    #[test]
    fn reopening_retains_a_completed_page_when_source_scans_do_not_fit_with_it() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("matrix.json");
        let (snapshot, projector) = source_scans();
        let limits = DiskLimits {
            file_mib: CacheBytes(3 * 1024),
            ..DiskLimits::default()
        };
        MatrixCache::new(path.clone(), limits)
            .checkpoint(&projector, &snapshot, None, || Ok::<_, ()>(()))
            .unwrap();
        let initial_bytes = fs::metadata(&path).unwrap().len();
        let matrix =
            || RawValue::from_string(format!(r#"{{"fixture":"{}"}}"#, "a".repeat(1536))).unwrap();
        assert!(initial_bytes + matrix().get().len() as u64 > limits.file_mib.0 as u64);

        let projector = MatrixProjector::default();
        let cache = MatrixCache::new(path.clone(), limits);
        cache.prepare(&projector);
        cache
            .checkpoint(&projector, &snapshot, Some(page(".", matrix())), || {
                Ok::<_, ()>(())
            })
            .unwrap();

        assert!(fs::metadata(&path).unwrap().len() <= limits.file_mib.0 as u64);
        let reopened = MatrixCache::new(path, limits);
        reopened.prepare(&projector);
        assert!(
            reopened
                .restored_page(&snapshot, &page(".", matrix()).key)
                .is_some()
        );
    }

    fn padded_matrix(mib: usize) -> Box<RawValue> {
        RawValue::from_string(format!(
            r#"{{"cells":[],"fixture":"{}"}}"#,
            "a".repeat(mib * 1024 * 1024)
        ))
        .unwrap()
    }

    #[test]
    fn reopening_rejects_a_page_from_an_older_analysis_build() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("matrix.json");
        let snapshot = SnapshotId::derive(&[b"fixture"]);
        let projector = MatrixProjector::default();
        let mut old = PageKey::new(".".into(), 0, "provider".into(), projector.limits());
        old.analysis = "previous-build".into();
        MatrixCache::new(path.clone(), DiskLimits::default())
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

        let reopened = MatrixCache::new(path, DiskLimits::default());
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
        MatrixCache::new(path.clone(), DiskLimits::default())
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
        let reopened = MatrixCache::new(path, DiskLimits::default());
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
