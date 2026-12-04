//! Host definition providers with captured-source positions and explicit semantic context.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use vizzi_core::{
    dependency_matrix::ExternalTarget,
    model::{ContentId, Document, FileId, Snapshot, SnapshotId},
    structure::{CallLookup, Symbol},
};

/// LSP position measured in UTF-16 code units, with zero-based lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    /// Zero-based line.
    pub line: u32,
    /// UTF-16 units from the start of the line.
    pub character: u32,
}
/// A provider definition within the captured workspace.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Location {
    /// Independent dependency capture, absent for repository source.
    pub capture: Option<String>,
    /// Normalized workspace-relative source path.
    pub path: String,
    /// Exact provider position in the captured declaration.
    pub position: Position,
}
/// Semantic results, distinct from terminal-name matches.
#[derive(Clone, Debug)]
pub struct Answer {
    /// Captured-workspace definitions.
    pub locations: Vec<Location>,
    /// Additional known definitions outside the captured source.
    pub outside: usize,
    /// Provider/configuration/source context identity.
    pub context: String,
}
/// A named external destination verified by the active provider.
#[derive(Debug)]
pub struct RepositoryDependency {
    /// Public matrix evidence with an opaque dependency identity.
    pub target: ExternalTarget,
    pub(crate) manifest: Option<(PathBuf, ContentId)>,
}

/// A repository lookup with optional verified external origin metadata.
#[derive(Debug)]
pub struct RepositoryAnswer {
    /// Captured definitions, unresolved external destinations, and provider context.
    pub definitions: Answer,
    /// Named external destinations, without dependency-source captures.
    pub dependencies: Vec<RepositoryDependency>,
}

/// Stable project identity and the live context to attach to a restored answer.
#[derive(PartialEq, Eq)]
pub struct MatrixCacheContext {
    /// Fingerprint of source, provider and all supported resolution inputs.
    pub fingerprint: Arc<str>,
    /// Verified identity of the current provider session.
    pub session: String,
}

type PositionKey = (FileId, usize);
const MATRIX_ANSWER_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct MatrixAnswers(Mutex<MatrixAnswerState>);

#[derive(Default)]
struct MatrixAnswerState {
    snapshot: Option<SnapshotId>,
    answers: BTreeMap<PositionKey, (Arc<RepositoryAnswer>, usize)>,
    oldest: VecDeque<PositionKey>,
    bytes: usize,
}

impl MatrixAnswers {
    pub(crate) fn get(
        &self,
        snapshot: &Snapshot,
        doc: &Document,
        byte: usize,
    ) -> Option<Arc<RepositoryAnswer>> {
        let state = self.0.lock().ok()?;
        if state.snapshot.as_ref() != Some(snapshot.id()) {
            return None;
        }
        state
            .answers
            .get(&(doc.id().clone(), byte))
            .map(|(answer, _)| answer.clone())
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut state) = self.0.lock() {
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
        let bytes = size_of::<RepositoryAnswer>()
            + 2 * (size_of::<PositionKey>() + doc.id().as_str().len())
            + answer.definitions.context.len()
            + answer
                .definitions
                .locations
                .iter()
                .map(|location| {
                    size_of::<Location>()
                        + location.path.len()
                        + location.capture.as_ref().map_or(0, String::len)
                })
                .sum::<usize>()
            + answer
                .dependencies
                .iter()
                .map(|dependency| {
                    let column = &dependency.target.column;
                    size_of::<RepositoryDependency>()
                        + dependency.target.path.len()
                        + column.id.len()
                        + column.label.len()
                        + column.language.len()
                        + column.version.as_ref().map_or(0, String::len)
                        + dependency.manifest.as_ref().map_or(0, |(path, content)| {
                            path.as_os_str().len() + content.as_str().len()
                        })
                })
                .sum::<usize>();
        if bytes > MATRIX_ANSWER_BYTES {
            return;
        }
        let Ok(mut state) = self.0.lock() else {
            return;
        };
        if state.snapshot.as_ref() != Some(snapshot.id()) {
            *state = MatrixAnswerState {
                snapshot: Some(snapshot.id().clone()),
                ..MatrixAnswerState::default()
            };
        }
        let key = (doc.id().clone(), byte);
        if let Some((previous, _)) = state.answers.get(&key) {
            if answer.definitions.context == previous.definitions.context {
                return;
            }
            let previous_context = previous.definitions.context.clone();
            let MatrixAnswerState {
                answers,
                oldest,
                bytes,
                ..
            } = &mut *state;
            answers.retain(|_, (entry, weight)| {
                if entry.definitions.context == previous_context {
                    *bytes -= *weight;
                    false
                } else {
                    true
                }
            });
            oldest.retain(|key| answers.contains_key(key));
        }
        while state.bytes + bytes > MATRIX_ANSWER_BYTES {
            let Some(oldest) = state.oldest.pop_front() else {
                return;
            };
            if let Some((_, weight)) = state.answers.remove(&oldest) {
                state.bytes -= weight;
            }
        }
        state.bytes += bytes;
        state.oldest.push_back(key.clone());
        state.answers.insert(key, (answer, bytes));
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

    /// Returns the current verified context of a managed repository session.
    fn repository_context(&self, _snapshot: &Snapshot) -> Option<String> {
        None
    }

    /// Verifies inputs for reuse across launches, stopping when cancelled.
    /// A startup reporter permits a lazy start.
    fn matrix_cache_context(
        &self,
        _snapshot: &Snapshot,
        _cancelled: &dyn Fn() -> bool,
        _start: Option<&dyn Fn(RepositoryPhase)>,
    ) -> Option<MatrixCacheContext> {
        None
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
