//! Native checkpoints for rebuildable Dependency matrix data.

use crate::definitions::Location;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use vizzi_core::{
    dependency_matrix::{MatrixProjector, MatrixScans},
    model::{FileId, SnapshotId},
};

const FORMAT: &str = "vizzi-dependency-matrix";
const PREFIX: &[u8] = b"{\"format\":\"vizzi-dependency-matrix\",";
const SCHEMA: u32 = 1;
const FILE_BYTES: usize = 32 * 1024 * 1024;
const ANSWER_BYTES: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub(crate) struct SavedAnswer {
    pub(crate) fingerprint: Arc<str>,
    pub(crate) locations: Vec<Location>,
}

impl SavedAnswer {
    fn bytes(&self) -> usize {
        192 + self.fingerprint.len()
            + self
                .locations
                .iter()
                .map(|location| 128 + 6 * location.path.len())
                .sum::<usize>()
    }
}

pub(crate) type AnswerBatch = Vec<(FileId, usize, SavedAnswer)>;

#[derive(Serialize, Deserialize)]
struct Answers {
    snapshot: SnapshotId,
    files: BTreeMap<FileId, BTreeMap<usize, Arc<SavedAnswer>>>,
}

#[derive(Default, Serialize, Deserialize)]
struct Data {
    scans: Option<MatrixScans>,
    answers: Option<Answers>,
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
    after_write: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl MatrixCache {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            state: Mutex::default(),
            #[cfg(test)]
            after_write: Mutex::default(),
        }
    }

    pub(crate) fn prepare(&self, projector: &MatrixProjector) {
        if let Ok(mut state) = self.state.lock()
            && !state.loaded
        {
            state.data = load(&self.path).unwrap_or_default();
            if let Some(scans) = &state.data.scans {
                projector.restore_scans(scans.clone());
            }
            state.loaded = true;
        }
    }

    pub(crate) fn answer(
        &self,
        snapshot: &SnapshotId,
        file: &FileId,
        byte: usize,
    ) -> Option<Arc<SavedAnswer>> {
        let state = self.state.lock().ok()?;
        let answers = state.data.answers.as_ref()?;
        if &answers.snapshot != snapshot {
            return None;
        }
        answers.files.get(file)?.get(&byte).cloned()
    }

    pub(crate) fn clear_answers(&self, projector: &MatrixProjector, snapshot: &SnapshotId) {
        if let Ok(mut state) = self.state.lock()
            && state
                .data
                .answers
                .as_ref()
                .is_some_and(|answers| &answers.snapshot == snapshot)
        {
            state.data.answers = None;
            state.dirty = true;
            self.write_checkpoint(&mut state, projector);
        }
    }

    pub(crate) fn checkpoint(
        &self,
        projector: &MatrixProjector,
        snapshot: &SnapshotId,
        batch: AnswerBatch,
    ) {
        if let Ok(mut state) = self.state.lock() {
            if !batch.is_empty() {
                let answers = state.data.answers.get_or_insert_with(|| Answers {
                    snapshot: snapshot.clone(),
                    files: BTreeMap::new(),
                });
                if &answers.snapshot != snapshot {
                    answers.snapshot.clone_from(snapshot);
                    answers.files.clear();
                }
                let mut bytes = answers
                    .files
                    .values()
                    .flat_map(BTreeMap::values)
                    .map(|answer| answer.bytes())
                    .sum::<usize>();
                let mut changed = false;
                for (file, byte, answer) in batch {
                    let weight = answer.bytes();
                    let positions = answers.files.entry(file).or_default();
                    let replaced = positions.get(&byte).map_or(0, |answer| answer.bytes());
                    if bytes - replaced + weight <= ANSWER_BYTES {
                        positions.insert(byte, Arc::new(answer));
                        bytes = bytes - replaced + weight;
                        changed = true;
                    }
                }
                state.dirty |= changed;
            }
            self.write_checkpoint(&mut state, projector);
        }
    }

    fn write_checkpoint(&self, state: &mut State, projector: &MatrixProjector) {
        if let Some(scans) = projector.take_scan_checkpoint() {
            state.data.scans = Some(scans);
            state.dirty = true;
        }
        if state.dirty && store(&self.path, &state.data).is_ok() {
            state.dirty = false;
            #[cfg(test)]
            if let Some(after_write) = self.after_write.lock().unwrap().take() {
                after_write();
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn after_next_write(&self, after_write: impl FnOnce() + Send + 'static) {
        *self.after_write.lock().unwrap() = Some(Box::new(after_write));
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
    let record: Record<Data> = serde_json::from_slice(&bytes).ok()?;
    let payload = serde_json::to_vec(&record.data).ok()?;
    (record.format == FORMAT
        && record.schema == SCHEMA
        && record.checksum == blake3::hash(&payload).to_hex().as_str())
    .then_some(record.data)
}

fn store(path: &Path, data: &Data) -> io::Result<()> {
    let payload = serde_json::to_vec(data)?;
    let bytes = serde_json::to_vec(&Record {
        format: FORMAT.to_owned(),
        schema: SCHEMA,
        checksum: blake3::hash(&payload).to_hex().to_string(),
        data,
    })?;
    if bytes.len() > FILE_BYTES {
        return Err(io::Error::other("Matrix cache exceeds its size limit"));
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Matrix cache must have a parent directory"))?;
    fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(&bytes)?;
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
