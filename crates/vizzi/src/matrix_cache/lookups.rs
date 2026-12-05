use crate::definitions::RepositoryAnswer;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

use super::{encoded_size, page_analysis_version};

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct SavedLookups {
    configuration: String,
    #[serde(default)]
    analysis: String,
    answers: Vec<Arc<RepositoryAnswer>>,
    files: BTreeMap<String, BTreeMap<usize, usize>>,
}

impl SavedLookups {
    pub(super) fn matches(&self, configuration: &str) -> bool {
        self.configuration == configuration && self.analysis == page_analysis_version()
    }

    pub(crate) fn get(&self, path: &str, byte: usize) -> Option<&Arc<RepositoryAnswer>> {
        self.answers.get(*self.files.get(path)?.get(&byte)?)
    }

    pub(super) fn merge(&self, updates: SavedLookups, byte_limit: usize) -> SavedLookups {
        if !self.matches(&updates.configuration) {
            return updates;
        }
        let mut merged = LookupBatch::new(byte_limit);
        for (path, positions) in &updates.files {
            for (&byte, &id) in positions {
                if let Some(answer) = updates.answers.get(id) {
                    merged.record(path, byte, answer.clone());
                }
            }
        }
        for (path, positions) in &self.files {
            for (&byte, &id) in positions {
                if updates.get(path, byte).is_none()
                    && let Some(answer) = self.answers.get(id)
                {
                    merged.record(path, byte, answer.clone());
                }
            }
        }
        merged.finish(updates.configuration)
    }

    pub(super) fn fit(&self, bytes: usize) -> Option<Self> {
        let mut retained = Self {
            configuration: self.configuration.clone(),
            analysis: self.analysis.clone(),
            ..Self::default()
        };
        let mut available = bytes.checked_sub(encoded_size(&retained).ok()?)?;
        let mut ids = BTreeMap::new();
        for (file, positions) in &self.files {
            let mut added = BTreeMap::new();
            let mut answers = Vec::new();
            let mut remapped = BTreeMap::new();
            let mut cost = 0;
            for (&byte, &old) in positions {
                let id = if let Some(&id) = ids.get(&old).or_else(|| added.get(&old)) {
                    id
                } else {
                    let id = retained.answers.len() + answers.len();
                    let answer = self.answers.get(old)?;
                    cost += encoded_size(answer).ok()? + usize::from(id != 0);
                    added.insert(old, id);
                    answers.push(answer.clone());
                    id
                };
                remapped.insert(byte, id);
            }
            cost += encoded_size(file).ok()?
                + b":".len()
                + encoded_size(&remapped).ok()?
                + usize::from(!retained.files.is_empty());
            if cost <= available {
                available -= cost;
                ids.extend(added);
                retained.answers.extend(answers);
                retained.files.insert(file.clone(), remapped);
            }
        }
        (!retained.files.is_empty()).then_some(retained)
    }
}

pub(crate) struct LookupBatch {
    data: SavedLookups,
    ids: BTreeMap<Arc<RepositoryAnswer>, usize>,
    remaining: usize,
}

impl LookupBatch {
    pub(crate) fn new(byte_limit: usize) -> Self {
        Self {
            data: SavedLookups::default(),
            ids: BTreeMap::new(),
            remaining: byte_limit,
        }
    }

    pub(crate) fn record(&mut self, path: &str, byte: usize, answer: Arc<RepositoryAnswer>) {
        let positions = self.data.files.get(path);
        let mut bytes = 0;
        if positions.is_none() {
            bytes += path.len() + 2 * size_of::<(String, BTreeMap<usize, usize>)>();
        }
        if positions.is_none_or(|positions| !positions.contains_key(&byte)) {
            bytes += 2 * size_of::<(usize, usize)>();
        }
        if !self.ids.contains_key(answer.as_ref()) {
            bytes += answer.retained_bytes() + 2 * size_of::<(Arc<RepositoryAnswer>, usize)>();
        }
        if bytes > self.remaining {
            return;
        }
        self.remaining -= bytes;
        let id = *self.ids.entry(answer.clone()).or_insert_with(|| {
            let id = self.data.answers.len();
            self.data.answers.push(answer);
            id
        });
        if let Some(positions) = self.data.files.get_mut(path) {
            positions.insert(byte, id);
        } else {
            self.data
                .files
                .insert(path.to_owned(), BTreeMap::from([(byte, id)]));
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.data.files.is_empty()
    }

    pub(crate) fn finish(self, configuration: String) -> SavedLookups {
        SavedLookups {
            configuration,
            analysis: page_analysis_version().to_owned(),
            ..self.data
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::definitions::Answer;

    #[test]
    fn a_pending_batch_releases_replies_that_exceed_its_budget() {
        let mut batch = LookupBatch::new(1024);
        let large: Arc<RepositoryAnswer> = Arc::new(
            Answer {
                locations: (0..20)
                    .map(|line| crate::definitions::Location {
                        capture: None,
                        path: "target.rs".into(),
                        position: crate::definitions::Position { line, character: 0 },
                    })
                    .collect(),
                outside: 0,
                context: "fixture".into(),
            }
            .into(),
        );
        let large_weak = Arc::downgrade(&large);
        batch.record("a.rs", 9, large);
        assert!(large_weak.upgrade().is_none());
        let small = Arc::new(
            Answer {
                locations: vec![],
                outside: 0,
                context: "fixture".into(),
            }
            .into(),
        );
        batch.record("b.ts", 3, small);
        for byte in 4..500 {
            let reply: Arc<RepositoryAnswer> = Arc::new(
                Answer {
                    locations: vec![],
                    outside: byte,
                    context: "fixture".into(),
                }
                .into(),
            );
            batch.record("b.ts", byte, reply);
        }
        let saved = batch.finish("provider".into());
        assert!(saved.get("b.ts", 3).is_some());
        assert!(saved.get("b.ts", 499).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn native_manifest_paths_round_trip_alongside_other_languages() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt, path::PathBuf};
        use vizzi_core::{
            dependency_matrix::{ExternalColumn, ExternalTarget},
            model::ContentId,
        };

        let manifest = PathBuf::from(OsString::from_vec(b"package-\xff".to_vec()));
        let mut external: RepositoryAnswer = Answer {
            locations: vec![],
            outside: 0,
            context: "fixture".into(),
        }
        .into();
        let unrelated = Arc::new(
            Answer {
                locations: vec![],
                outside: 0,
                context: "rust".into(),
            }
            .into(),
        );
        external
            .dependencies
            .push(crate::definitions::RepositoryDependency {
                target: ExternalTarget {
                    column: ExternalColumn {
                        id: "fixture".into(),
                        label: "fixture".into(),
                        version: None,
                        language: "typescript".into(),
                    },
                    path: "index.d.ts".into(),
                },
                manifest: Some((manifest.clone(), ContentId::derive(&[b"fixture"]))),
            });
        let mut batch = LookupBatch::new(4096);
        batch.record("a.ts", 9, Arc::new(external));
        batch.record("b.rs", 15, unrelated);
        let saved = batch.finish("provider".into()).fit(4096).unwrap();
        let decoded: SavedLookups =
            serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
        assert_eq!(
            decoded.get("a.ts", 9).unwrap().dependencies[0]
                .manifest
                .as_ref()
                .unwrap()
                .0,
            manifest
        );
        assert!(decoded.get("b.rs", 15).is_some());
    }

    #[test]
    fn a_tight_budget_keeps_complete_files_and_shared_answers() {
        let answer: Arc<RepositoryAnswer> = Arc::new(
            Answer {
                locations: vec![],
                outside: 0,
                context: "fixture".into(),
            }
            .into(),
        );
        let fixture = || {
            let mut batch = LookupBatch::new(4096);
            batch.record("a.rs", 9, answer.clone());
            batch.record("a.rs", 15, answer.clone());
            batch
        };
        let size = encoded_size(&fixture().finish("provider".into())).unwrap();
        let mut batch = fixture();
        batch.record("b.ts", 12, answer);
        let saved = batch.finish("provider".into()).fit(size).unwrap();
        assert!(saved.matches("provider"));
        assert_eq!(encoded_size(&saved).unwrap(), size);
        assert!(saved.get("b.ts", 12).is_none());
        assert!(Arc::ptr_eq(
            saved.get("a.rs", 9).unwrap(),
            saved.get("a.rs", 15).unwrap()
        ));
    }
}
