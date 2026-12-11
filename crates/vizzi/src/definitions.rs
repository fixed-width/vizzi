//! Host definition providers with captured-source positions and explicit semantic context.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use vizzi_core::{
    dependency_matrix::ExternalTarget,
    model::{ContentId, Document, DocumentVersion, Snapshot, SnapshotId},
    structure::{CallLookup, Symbol},
};

/// LSP position measured in UTF-16 code units, with zero-based lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Position {
    /// Zero-based line.
    pub line: u32,
    /// UTF-16 units from the start of the line.
    pub character: u32,
}
/// A provider definition within the captured workspace.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Location {
    /// Independent dependency capture, absent for repository source.
    pub capture: Option<String>,
    /// Normalized workspace-relative source path.
    pub path: String,
    /// Exact provider position in the captured declaration.
    pub position: Position,
}
/// Semantic results, distinct from terminal-name matches.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Answer {
    /// Captured-workspace definitions.
    pub locations: Vec<Location>,
    /// Additional known definitions outside the captured source.
    pub outside: usize,
    /// Provider/configuration/source context identity.
    pub context: String,
}
/// A named external destination verified by the active provider.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RepositoryDependency {
    /// Public matrix evidence with an opaque dependency identity.
    pub target: ExternalTarget,
    #[serde(with = "manifest_path")]
    pub(crate) manifest: Option<(PathBuf, ContentId)>,
}

mod manifest_path {
    use super::{ContentId, PathBuf};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::{borrow::Cow, ffi::OsStr};

    #[derive(Serialize, Deserialize)]
    #[serde(untagged)]
    enum Path<'a> {
        Text(Cow<'a, str>),
        Native(Cow<'a, OsStr>),
    }

    pub(super) fn serialize<S: Serializer>(
        manifest: &Option<(PathBuf, ContentId)>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        manifest
            .as_ref()
            .map(|(root, digest)| {
                let path = match root.to_str() {
                    Some(text) => Path::Text(Cow::Borrowed(text)),
                    None => Path::Native(Cow::Borrowed(root.as_os_str())),
                };
                (path, digest)
            })
            .serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<(PathBuf, ContentId)>, D::Error> {
        Ok(
            Option::<(Path<'_>, ContentId)>::deserialize(deserializer)?.map(|(path, digest)| {
                let path = match path {
                    Path::Text(text) => PathBuf::from(text.into_owned()),
                    Path::Native(native) => PathBuf::from(native.into_owned()),
                };
                (path, digest)
            }),
        )
    }
}

/// A repository lookup with optional verified external origin metadata.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RepositoryAnswer {
    /// Captured definitions, unresolved external destinations, and provider context.
    pub definitions: Answer,
    /// Named external destinations, without dependency-source captures.
    pub dependencies: Vec<RepositoryDependency>,
}

impl RepositoryAnswer {
    pub(crate) fn retained_bytes(&self) -> usize {
        size_of::<Self>()
            + self.definitions.context.capacity()
            + self.definitions.locations.capacity() * size_of::<Location>()
            + self
                .definitions
                .locations
                .iter()
                .map(|location| {
                    location.path.capacity() + location.capture.as_ref().map_or(0, String::capacity)
                })
                .sum::<usize>()
            + self.dependencies.capacity() * size_of::<RepositoryDependency>()
            + self
                .dependencies
                .iter()
                .map(|dependency| {
                    let column = &dependency.target.column;
                    dependency.target.path.capacity()
                        + column.id.capacity()
                        + column.label.capacity()
                        + column.language.capacity()
                        + column.version.as_ref().map_or(0, String::capacity)
                        + dependency.manifest.as_ref().map_or(0, |(path, content)| {
                            path.capacity() + content.as_str().len()
                        })
                })
                .sum::<usize>()
    }
}

pub(crate) fn repository_source_fingerprint<'a>(
    documents: impl Iterator<Item = &'a Arc<Document>>,
) -> blake3::Hash {
    let mut hash = blake3::Hasher::new();
    for document in documents {
        hash.update(document.version().as_str().as_bytes());
    }
    hash.finalize()
}

type PositionKey = (DocumentVersion, usize);

#[derive(Clone)]
pub(crate) struct RetainedAnswer {
    pub(crate) snapshot: Arc<SnapshotId>,
    pub(crate) answer: Arc<RepositoryAnswer>,
}

pub(crate) type RetainedAnswers = BTreeMap<PositionKey, RetainedAnswer>;
pub(crate) struct MatrixAnswers {
    state: Mutex<MatrixAnswerState>,
    byte_limit: usize,
}

#[derive(Default)]
struct MatrixAnswerState {
    snapshot: Option<Arc<SnapshotId>>,
    answers: BTreeMap<PositionKey, (RetainedAnswer, usize)>,
    oldest: VecDeque<PositionKey>,
    bytes: usize,
}

impl MatrixAnswers {
    pub(crate) fn new(byte_limit: usize) -> Self {
        Self {
            state: Mutex::default(),
            byte_limit,
        }
    }

    pub(crate) fn retain(
        &self,
        positions: &mut dyn Iterator<Item = (&Document, usize)>,
    ) -> RetainedAnswers {
        let Ok(state) = self.state.lock() else {
            return BTreeMap::new();
        };
        positions
            .filter_map(|(doc, byte)| {
                let key = (doc.version().clone(), byte);
                let (answer, _) = state.answers.get(&key)?;
                Some((key, answer.clone()))
            })
            .collect()
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut state) = self.state.lock() {
            *state = MatrixAnswerState::default();
        }
    }

    pub(crate) fn insert(
        &self,
        snapshot: &Snapshot,
        doc: &Document,
        byte: usize,
        answer: Arc<RepositoryAnswer>,
    ) {
        if self.byte_limit == 0 {
            return;
        }
        let bytes = answer.retained_bytes()
            + size_of::<RetainedAnswer>()
            + snapshot.id().as_str().len()
            + 2 * (size_of::<PositionKey>() + doc.version().as_str().len());
        if bytes > self.byte_limit {
            return;
        }
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let capture = match &state.snapshot {
            Some(previous) if previous.as_ref() == snapshot.id() => previous.clone(),
            _ => {
                let capture = Arc::new(snapshot.id().clone());
                state.snapshot = Some(capture.clone());
                capture
            }
        };
        let key = (doc.version().clone(), byte);
        if let Some((previous, _)) = state.answers.get(&key)
            && answer.definitions.context != previous.answer.definitions.context
        {
            let previous_context = previous.answer.definitions.context.clone();
            let MatrixAnswerState {
                answers,
                oldest,
                bytes,
                ..
            } = &mut *state;
            answers.retain(|_, (entry, weight)| {
                if entry.answer.definitions.context == previous_context {
                    *bytes -= *weight;
                    false
                } else {
                    true
                }
            });
            oldest.retain(|key| answers.contains_key(key));
        }
        let entry = RetainedAnswer {
            snapshot: capture,
            answer,
        };
        if let Some((_, previous_bytes)) = state.answers.insert(key.clone(), (entry, bytes)) {
            state.bytes -= previous_bytes;
        } else {
            state.oldest.push_back(key);
        }
        state.bytes += bytes;
        while state.bytes > self.byte_limit {
            let Some(oldest) = state.oldest.pop_front() else {
                return;
            };
            if let Some((_, weight)) = state.answers.remove(&oldest) {
                state.bytes -= weight;
            }
        }
    }
}

impl From<Answer> for RepositoryAnswer {
    fn from(definitions: Answer) -> Self {
        Self {
            definitions,
            dependencies: vec![],
        }
    }
}

pub(crate) const MATRIX_DEPENDENCIES_PER_LOOKUP: usize = 4;

pub(crate) fn admit_matrix_dependency(
    destinations: &mut Vec<RepositoryDependency>,
    remaining: &mut usize,
    describe: impl FnOnce() -> Result<RepositoryDependency, String>,
) -> bool {
    if *remaining == 0 {
        return false;
    }
    *remaining -= 1;
    let Ok(dependency) = describe() else {
        return false;
    };
    destinations.push(dependency);
    true
}

/// Provider stages that can be reported while resolving a captured position.
pub enum RepositoryPhase {
    /// The provider is starting its managed session.
    Starting,
    /// A definition lookup is in progress.
    Waiting,
}

/// Resolves positions against one prepared repository analysis context.
pub trait RepositoryScan {
    /// Resolves a position in the prepared capture and reports provider progress.
    fn definition(
        &self,
        path: &str,
        byte: usize,
        progress: &dyn Fn(RepositoryPhase),
    ) -> Result<RepositoryAnswer, String>;

    /// Rechecks the prepared inputs and any context used by successful answers.
    /// A publication check can also verify mirrored source reused from a previous capture.
    fn verify(&self, context: Option<&str>, previous_capture: Option<bool>) -> bool;
}

/// An editor-neutral definition seam over one immutable source observation.
pub trait Provider: Send + Sync {
    /// Selects the repository definition session that admits this document.
    /// A router returns the same backend for languages that share a session.
    fn repository_provider(&self, _document: &Document) -> Option<&dyn Provider> {
        None
    }
    /// Resolves a captured byte position and describes verified external origins.
    fn repository_definition(
        &self,
        _snapshot: Arc<Snapshot>,
        _path: &str,
        _byte: usize,
    ) -> Result<RepositoryAnswer, String> {
        Err("Repository definition analysis is unavailable for this language".into())
    }
    /// Resolves a captured byte position and reports managed provider stages.
    fn repository_definition_with_progress(
        &self,
        snapshot: Arc<Snapshot>,
        path: &str,
        byte: usize,
        progress: &dyn Fn(RepositoryPhase),
    ) -> Result<RepositoryAnswer, String> {
        progress(RepositoryPhase::Waiting);
        self.repository_definition(snapshot, path, byte)
    }

    /// Prepares a fixed project context for a streamed scan when the provider can preserve it.
    /// The caller must verify the scan before publication.
    fn prepare_repository_scan(
        &self,
        _snapshot: Arc<Snapshot>,
    ) -> Result<Option<Box<dyn RepositoryScan + '_>>, String> {
        Ok(None)
    }

    /// Returns the current verified context of a managed repository session.
    fn repository_context(&self, _snapshot: &Snapshot) -> Option<String> {
        None
    }

    /// Whether equal live repository contexts verify equivalent project inputs across captures.
    fn reuses_repository_context_across_captures(&self) -> bool {
        false
    }

    /// Rechecks the live context before publishing reused results, including older captures.
    fn verify_repository_reuse(
        &self,
        snapshot: &Snapshot,
        _previous_capture: bool,
    ) -> Option<String> {
        self.repository_context(snapshot)
    }

    /// Configured provider identity used to find a previously completed matrix scan.
    fn matrix_configuration(&self) -> String {
        std::any::type_name::<Self>().to_owned()
    }

    /// Finds semantic references to a captured declaration identifier.
    fn references(
        &self,
        _snapshot: Arc<Snapshot>,
        _symbol: &Symbol,
        _identifier: usize,
    ) -> Result<Answer, String> {
        Err("Reference analysis is unavailable for this language".into())
    }
    /// Captured dependency sources admitted by this language provider, if supported.
    fn dependencies(&self) -> Option<&crate::dependency_sources::Catalog> {
        None
    }
    /// Workspace permission for a TOML-selected managed C# launcher, when applicable.
    fn csharp_project_loading(&self) -> Option<&crate::language_servers::CSharpProjectLoading> {
        None
    }
    /// Whether this provider offers managed Java project import.
    fn supports_java_project_import(&self) -> bool {
        false
    }
    /// Reports the captured Java build system available for explicit import.
    fn java_project_kind(&self, _snapshot: &Snapshot) -> Option<&'static str> {
        None
    }
    /// Loads captured Java project metadata following an explicit user action.
    fn import_java_project(
        &self,
        _snapshot: Arc<Snapshot>,
        _current: &dyn Fn() -> Option<Arc<Snapshot>>,
    ) -> Result<(), String> {
        Err("Java project import requires a managed JDT LS server".into())
    }
    /// Resolves the captured call; implementations must not substitute live source bytes.
    fn resolve(&self, snapshot: Arc<Snapshot>, call: &CallLookup) -> Result<Answer, String>;
}

fn line_starts(text: &str) -> impl Iterator<Item = usize> + '_ {
    std::iter::once(0).chain(text.bytes().enumerate().filter_map(move |(byte, value)| {
        let next = byte + 1;
        match value {
            b'\n' => Some(next),
            b'\r' if text.as_bytes().get(next) != Some(&b'\n') => Some(next),
            _ => None,
        }
    }))
}

/// Converts a captured byte offset to the negotiated LSP position.
pub fn position(text: &str, byte: usize) -> Result<Position, String> {
    let prefix = text.get(..byte).ok_or("Invalid captured UTF-8 position")?;
    if prefix.ends_with('\r') && text.as_bytes().get(byte) == Some(&b'\n') {
        return Err("Position splits a line ending".into());
    }
    let (line, start) = line_starts(prefix).enumerate().last().unwrap_or_default();
    Ok(Position {
        line: line.try_into().map_err(|_| "Line exceeds LSP bounds")?,
        character: prefix[start..]
            .encode_utf16()
            .count()
            .try_into()
            .map_err(|_| "Column exceeds LSP bounds")?,
    })
}
/// Converts an LSP definition position to an exact captured byte offset.
pub fn byte_offset(text: &str, position: Position) -> Result<usize, String> {
    let start = line_starts(text)
        .nth(position.line as usize)
        .ok_or("Definition line is outside captured source")?;
    let line = text[start..].split(['\r', '\n']).next().unwrap_or_default();
    let mut units = 0;
    for (byte, ch) in line.char_indices() {
        if units == position.character as usize {
            return Ok(start + byte);
        }
        units += ch.len_utf16();
        if units > position.character as usize {
            return Err("Definition splits a UTF-16 surrogate".into());
        }
    }
    if units == position.character as usize {
        Ok(start + line.len())
    } else {
        Err("Definition column is outside captured source".into())
    }
}

pub(crate) fn reference_offset(language: Option<&str>, name: &str) -> usize {
    if !matches!(language, Some("c" | "cpp")) {
        return 0;
    }
    name.rfind("::operator")
        .map(|at| at + 2)
        .or_else(|| name.starts_with("operator").then_some(0))
        .unwrap_or_else(|| name.rfind("::").map_or(0, |at| at + 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_round_trip_mixed_line_endings_and_empty_lines() {
        let text = "😀\rfirst\n\nsecond\r\n\rlast\r";
        for (byte, line, character) in [
            (0, 0, 0),
            (4, 0, 2),
            (5, 1, 0),
            (10, 1, 5),
            (11, 2, 0),
            (12, 3, 0),
            (18, 3, 6),
            (20, 4, 0),
            (21, 5, 0),
            (26, 6, 0),
        ] {
            let point = Position { line, character };
            assert_eq!(position(text, byte).unwrap(), point, "byte {byte}");
            assert_eq!(byte_offset(text, point).unwrap(), byte, "{point:?}");
        }
        assert!(position(text, 19).is_err());
        assert!(
            byte_offset(
                text,
                Position {
                    line: 2,
                    character: 1
                }
            )
            .is_err()
        );
        assert!(
            byte_offset(
                text,
                Position {
                    line: 7,
                    character: 0
                }
            )
            .is_err()
        );
    }

    #[test]
    fn positions_round_trip_utf8_and_utf16_without_splitting_a_surrogate() {
        let text = "// 😀\r\nfn café() {}\n";
        let byte = text.find("café").unwrap();
        assert_eq!(
            position(text, byte).unwrap(),
            Position {
                line: 1,
                character: 3
            }
        );
        assert_eq!(
            byte_offset(
                text,
                Position {
                    line: 1,
                    character: 7
                }
            )
            .unwrap(),
            text.find('(').unwrap()
        );
        assert_eq!(
            position(text, 7).unwrap(),
            Position {
                line: 0,
                character: 5
            }
        );
        assert_eq!(
            byte_offset(
                text,
                Position {
                    line: 1,
                    character: 12
                }
            )
            .unwrap(),
            text.len() - 1
        );
        assert_eq!(
            byte_offset(
                text,
                Position {
                    line: 2,
                    character: 0
                }
            )
            .unwrap(),
            text.len()
        );
        assert!(
            byte_offset(
                text,
                Position {
                    line: 0,
                    character: 4
                }
            )
            .is_err()
        );
        assert!(position(text, 4).is_err());
        assert!(
            byte_offset(
                text,
                Position {
                    line: 99,
                    character: 0
                }
            )
            .is_err()
        );
        assert!(
            byte_offset(
                text,
                Position {
                    line: 1,
                    character: 99
                }
            )
            .is_err()
        );
    }
}
