//! Read-only directory snapshots, independent of source-control systems.

use std::sync::Arc;
use std::{
    collections::BTreeSet,
    io::{self, Read},
    path::{Component, Path, PathBuf},
};
use vizzi_core::{
    analysis::{Language, Languages},
    capture::CapturePlan,
    model::{CapturedSource, Snapshot, WorkspaceId},
    policy::{Classification, PolicyConfig, SourcePolicy},
};

pub(crate) fn workspace_root(root: &Path) -> io::Result<(PathBuf, WorkspaceId)> {
    let root = root
        .canonicalize()
        .map_err(|error| path_error(root, error))?;
    if !root.is_dir() {
        return Err(io::Error::other("workspace root is not a directory"));
    }
    let workspace = WorkspaceId::derive(&[root.as_os_str().as_encoded_bytes()]);
    Ok((root, workspace))
}

/// Input verification scope; paths are hints relative to the canonical workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CaptureScope {
    /// Rediscover and verify every supported source file.
    #[default]
    Reconcile,
    /// Verify these candidates while retaining other captured documents.
    Paths(BTreeSet<PathBuf>),
}

/// Maximum retained path hints before promoting work to a full reconciliation.
pub const MAX_PATH_HINTS: usize = 4096;
const BROWSE_JSON_FILE_BYTES: usize = 8 * 1024 * 1024;
pub(crate) const BROWSE_JSON_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const BROWSE_JSON_FILES: usize = 1024;

impl CaptureScope {
    pub(crate) fn merge(&mut self, next: Self) {
        match (&mut *self, next) {
            (Self::Paths(paths), Self::Paths(next)) => {
                paths.extend(next);
            }
            (current, _) => *current = Self::Reconcile,
        }
        if matches!(self, Self::Paths(paths) if paths.len() > MAX_PATH_HINTS) {
            *self = Self::Reconcile;
        }
    }
}

/// One captured file awaiting analysis or reuse.
pub struct CapturedFile {
    /// Normalized workspace-relative path.
    pub path: String,
    /// Verified immutable bytes and line index, shared with resulting documents.
    pub source: Arc<CapturedSource>,
    /// Frozen source-selection metadata.
    pub classification: Classification,
}
/// Permission failures in the source tree. Keep status notifications bounded.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct PermissionDenied {
    /// Number of denied operations, counting a blocked subtree once.
    pub count: usize,
    /// First eight affected paths in workspace-relative lexical order.
    pub paths: BTreeSet<String>,
}

impl PermissionDenied {
    pub(crate) fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn inspect<T>(
        &mut self,
        root: &Path,
        path: &Path,
        result: io::Result<T>,
    ) -> io::Result<Option<T>> {
        match result {
            Ok(value) => Ok(Some(value)),
            Err(error) if path != root && error.kind() == io::ErrorKind::PermissionDenied => {
                self.count += 1;
                let relative = path.strip_prefix(root).map_err(io::Error::other)?;
                self.paths.insert(relative.to_string_lossy().into_owned());
                if self.paths.len() > 8 {
                    self.paths.pop_last();
                }
                Ok(None)
            }
            Err(error) => Err(path_error(path, error)),
        }
    }
}

fn path_error(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

fn read_directory(path: &Path) -> io::Result<std::fs::ReadDir> {
    // Unix can allow listing names while denying lookup of every child.
    #[cfg(unix)]
    std::fs::metadata(path.join("."))?;
    std::fs::read_dir(path)
}

fn read_json(path: &Path, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)?;
    Ok((bytes.len() <= limit).then_some(bytes))
}

/// Captured supported inputs and the directories to observe for changes.
pub struct Capture {
    /// Inaccessible source paths skipped during discovery.
    pub permission_denied: PermissionDenied,
    /// Supported source files in path order.
    pub files: Vec<CapturedFile>,
    /// Traversed directories, excluding root build/VCS dependencies.
    pub directories: Option<Vec<PathBuf>>,
    /// Paths removed from a partial capture's baseline; empty for reconciliation.
    pub removed: Vec<String>,
}
/// Initial source adapter: a canonical local directory with no SCM dependency.
pub struct Directory {
    root: PathBuf,
    workspace: WorkspaceId,
    languages: Arc<Languages>,
    plan: CapturePlan,
    spool: Option<Arc<crate::source_spool::SourceSpool>>,
}
impl Directory {
    pub(crate) fn maintenance(&self) -> Option<Arc<dyn crate::maintenance::SourceMaintenance>> {
        self.spool
            .as_ref()
            .map(|spool| spool.clone() as Arc<dyn crate::maintenance::SourceMaintenance>)
    }
    /// Opens a directory; never executes project build scripts.
    pub fn open(root: &Path) -> io::Result<Self> {
        Self::with_languages(
            root,
            Arc::new(Languages::builtin().map_err(io::Error::other)?),
        )
    }
    /// Enables private source backing outside the analysed directory.
    pub fn with_spool(mut self, spool: Arc<crate::source_spool::SourceSpool>) -> io::Result<Self> {
        if spool.directory().starts_with(&self.root) {
            return Err(io::Error::other(
                "source spool must be outside analysed workspace",
            ));
        }
        self.spool = Some(spool);
        Ok(self)
    }
    /// Opens a directory with an explicit shared source and analysis policy.
    pub fn with_languages(root: &Path, languages: Arc<Languages>) -> io::Result<Self> {
        Self::with_policy(root, PolicyConfig::default(), languages)
    }
    /// Opens a directory with a portable source policy and registered analyzers.
    pub fn with_policy(
        root: &Path,
        config: PolicyConfig,
        languages: Arc<Languages>,
    ) -> io::Result<Self> {
        let plan = CapturePlan::new(config, &languages).map_err(io::Error::other)?;
        let (root, workspace) = workspace_root(root)?;
        Ok(Self {
            root,
            workspace,
            languages,
            plan,
            spool: None,
        })
    }
    /// Returns the canonical root.
    pub fn root(&self) -> &Path {
        &self.root
    }
    /// Returns the directory adapter's workspace identity.
    pub fn workspace(&self) -> &WorkspaceId {
        &self.workspace
    }
    /// Tests whether a native event could affect discovered source.
    pub fn relevant(&self, path: &Path) -> bool {
        path.strip_prefix(&self.root).is_ok_and(|relative| {
            self.relative_key(relative).is_ok_and(|key| key.is_some())
                && (self.source_path(relative) || path.extension().is_none())
        })
    }
    /// Reads supported files without following symlinks, reporting denied descendants.
    pub fn capture(&self) -> io::Result<Capture> {
        self.capture_full(None, &|| false)?
            .ok_or_else(|| io::Error::other("uncancelled capture was interrupted"))
    }
    /// Reads and hashes current bytes, sharing matching source from an old observation.
    /// Cancellation abandons all partial work; metadata never establishes reuse.
    pub fn capture_reusing(
        &self,
        previous: Option<&Snapshot>,
        scope: &CaptureScope,
        cancelled: &dyn Fn() -> bool,
    ) -> io::Result<Option<Capture>> {
        match scope {
            CaptureScope::Reconcile => self.capture_full(previous, cancelled),
            CaptureScope::Paths(paths) => self.capture_hints(paths, previous, cancelled),
        }
    }
    /// Visit policy-selected candidates by metadata, without opening source,
    /// loading analyzers, or admitting JSON to the bounded browse capture.
    pub fn visit_sizes(
        &self,
        cancelled: &dyn Fn() -> bool,
        mut visit: impl FnMut(&str, &Classification, u64),
    ) -> io::Result<Option<PermissionDenied>> {
        let mut denied = PermissionDenied::default();
        let complete = self.walk(
            &mut denied,
            cancelled,
            |_| {},
            |key, path, kind, denied| {
                if let Some(meta) =
                    denied.inspect(&self.root, &path, std::fs::symlink_metadata(&path))?
                    && meta.is_file()
                {
                    visit(&key, &kind, meta.len());
                }
                Ok(true)
            },
        )?;
        Ok(complete.then_some(denied))
    }

    fn walk(
        &self,
        denied: &mut PermissionDenied,
        cancelled: &dyn Fn() -> bool,
        mut directory_done: impl FnMut(PathBuf),
        mut visit: impl FnMut(
            String,
            PathBuf,
            Classification,
            &mut PermissionDenied,
        ) -> io::Result<bool>,
    ) -> io::Result<bool> {
        if cancelled() {
            return Ok(false);
        }
        self.check_root()?;
        let mut pending = vec![self.root.clone()];
        while let Some(directory) = pending.pop() {
            if cancelled() {
                return Ok(false);
            }
            let Some(entries) =
                denied.inspect(&self.root, &directory, read_directory(&directory))?
            else {
                continue;
            };
            for entry in entries {
                if cancelled() {
                    return Ok(false);
                }
                let Some(entry) = denied.inspect(&self.root, &directory, entry)? else {
                    break;
                };
                let path = entry.path();
                let Some(kind) = denied.inspect(&self.root, &path, entry.file_type())? else {
                    continue;
                };
                if !kind.is_dir() && !kind.is_file() {
                    continue;
                }
                let relative = path.strip_prefix(&self.root).map_err(io::Error::other)?;
                let Some(key) = self.relative_key(relative)? else {
                    continue;
                };
                if kind.is_dir() {
                    pending.push(path);
                } else if let Some(classification) = self
                    .plan
                    .policy()
                    .classify(&key)
                    .map_err(io::Error::other)?
                    && !visit(key, path, classification, denied)?
                {
                    return Ok(false);
                }
            }
            directory_done(directory);
        }
        Ok(!cancelled())
    }

    fn capture_full(
        &self,
        previous: Option<&Snapshot>,
        cancelled: &dyn Fn() -> bool,
    ) -> io::Result<Option<Capture>> {
        let mut capture = Capture {
            permission_denied: PermissionDenied::default(),
            files: Vec::new(),
            directories: None,
            removed: Vec::new(),
        };
        let mut directories = Vec::new();
        let mut browse_json = Vec::new();
        let complete = self.walk(
            &mut capture.permission_denied,
            cancelled,
            |path| directories.push(path),
            |key, path, classification, denied| {
                if classification.is_browse_only_json() {
                    browse_json.push((key.split('/').count(), key, path, classification));
                    return Ok(true);
                }
                let read = self.read_source(&key, &path, previous, cancelled);
                let Some(result) = denied.inspect(&self.root, &path, read)? else {
                    return Ok(true);
                };
                let Some(source) = result else {
                    return Ok(false);
                };
                capture.files.push(CapturedFile {
                    path: key,
                    source,
                    classification,
                });
                Ok(true)
            },
        )?;
        if !complete {
            return Ok(None);
        }
        browse_json.sort_unstable_by(|(depth, key, _, _), (other_depth, other_key, _, _)| {
            depth.cmp(other_depth).then_with(|| key.cmp(other_key))
        });
        let mut remaining = BROWSE_JSON_BYTES;
        let mut admitted = 0;
        for (_, key, path, classification) in browse_json {
            if cancelled() {
                return Ok(None);
            }
            if admitted == BROWSE_JSON_FILES {
                break;
            }
            let limit = remaining.min(BROWSE_JSON_FILE_BYTES);
            let Some(Some(mut bytes)) =
                capture
                    .permission_denied
                    .inspect(&self.root, &path, read_json(&path, limit))?
            else {
                continue;
            };
            remaining -= bytes.len();
            admitted += 1;
            bytes.shrink_to_fit();
            let old = previous
                .and_then(|snapshot| snapshot.file_by_path(&key))
                .map(|file| file.captured());
            capture.files.push(CapturedFile {
                path: key,
                source: CapturedSource::capture(bytes, old),
                classification,
            });
        }
        capture.files.sort_by(|a, b| a.path.cmp(&b.path));
        capture.directories = Some(directories);
        Ok((!cancelled()).then_some(capture))
    }

    /// Reopens hinted files, reconciling inventory when browse-only JSON may change admission.
    pub fn capture_paths(&self, paths: &BTreeSet<PathBuf>) -> io::Result<Capture> {
        self.capture_hints(paths, None, &|| false)?
            .ok_or_else(|| io::Error::other("uncancelled capture was interrupted"))
    }
    fn capture_hints(
        &self,
        paths: &BTreeSet<PathBuf>,
        previous: Option<&Snapshot>,
        cancelled: &dyn Fn() -> bool,
    ) -> io::Result<Option<Capture>> {
        if cancelled() {
            return Ok(None);
        }
        self.check_root()?;
        let mut capture = Capture {
            permission_denied: PermissionDenied::default(),
            files: Vec::new(),
            directories: None,
            removed: Vec::new(),
        };
        let mut reads = Vec::new();
        for path in paths {
            if cancelled() {
                return Ok(None);
            }
            let key = match self.relative_key(path) {
                Ok(Some(key)) => key,
                Ok(None) => continue,
                Err(_) => return self.capture_full(previous, cancelled),
            };
            let classification = self.policy().classify(&key).map_err(io::Error::other)?;
            if classification
                .as_ref()
                .is_some_and(Classification::is_browse_only_json)
            {
                return self.capture_full(previous, cancelled);
            }
            let mut absolute = self.root.clone();
            let components: Vec<_> = path.components().collect();
            for (index, component) in components.iter().enumerate() {
                if cancelled() {
                    return Ok(None);
                }
                absolute.push(component.as_os_str());
                let leaf = index + 1 == components.len();
                let metadata = match std::fs::symlink_metadata(&absolute) {
                    Ok(metadata) => metadata,
                    Err(error) if error.kind() == io::ErrorKind::NotFound && leaf => {
                        if classification.is_some() {
                            capture.removed.push(key.clone());
                        }
                        break;
                    }
                    Err(_) => return self.capture_full(previous, cancelled),
                };
                if !leaf {
                    if !metadata.file_type().is_dir() {
                        return self.capture_full(previous, cancelled);
                    }
                    continue;
                }
                if metadata.file_type().is_dir() {
                    return self.capture_full(previous, cancelled);
                }
                if let Some(classification) = classification {
                    if metadata.file_type().is_file() {
                        reads.push((key.clone(), absolute.clone(), classification));
                    } else {
                        capture.removed.push(key.clone());
                    }
                }
                break;
            }
        }
        for (path, absolute, classification) in reads {
            let source = match self.read_source(&path, &absolute, previous, cancelled) {
                Ok(Some(source)) => source,
                Ok(None) => return Ok(None),
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    // Release spool space before rereading the hinted files.
                    drop(capture);
                    return self.capture_full(previous, cancelled);
                }
                Err(error) => return Err(path_error(&absolute, error)),
            };
            capture.files.push(CapturedFile {
                path,
                source,
                classification,
            });
        }
        Ok((!cancelled()).then_some(capture))
    }
    fn read_source(
        &self,
        key: &str,
        path: &Path,
        previous: Option<&Snapshot>,
        cancelled: &dyn Fn() -> bool,
    ) -> io::Result<Option<Arc<CapturedSource>>> {
        if cancelled() {
            return Ok(None);
        }
        let old = previous
            .and_then(|snapshot| snapshot.file_by_path(key))
            .map(|file| file.captured());
        if let Some(spool) = &self.spool {
            let mut file = std::fs::File::open(path)?;
            return spool
                .capture(&mut file, old, cancelled)
                .map_err(io::Error::from);
        }
        let bytes = std::fs::read(path)?;
        if cancelled() {
            return Ok(None);
        }
        let source = CapturedSource::capture(bytes, old);
        if cancelled() {
            return Ok(None);
        }
        Ok((!cancelled()).then_some(source))
    }

    fn check_root(&self) -> io::Result<()> {
        if !std::fs::symlink_metadata(&self.root)
            .map_err(|error| path_error(&self.root, error))?
            .file_type()
            .is_dir()
        {
            return Err(io::Error::other("workspace root is no longer a directory"));
        }
        Ok(())
    }
    /// Returns the frozen source policy.
    pub fn policy(&self) -> &SourcePolicy {
        self.plan.policy()
    }
    /// Returns the frozen policy/context validation plan.
    pub fn plan(&self) -> &CapturePlan {
        &self.plan
    }
    pub(crate) fn source_path(&self, path: &Path) -> bool {
        self.classification(path).ok().flatten().is_some()
    }
    pub(crate) fn classification(&self, path: &Path) -> io::Result<Option<Classification>> {
        let path = if path.is_absolute() {
            path.strip_prefix(&self.root).map_err(io::Error::other)?
        } else {
            path
        };
        match self.relative_key(path)? {
            Some(key) => self.plan.policy().classify(&key).map_err(io::Error::other),
            None => Ok(None),
        }
    }
    pub(crate) fn language(&self, classification: &Classification) -> Option<&Language> {
        self.languages.select(classification.assigned_language()?)
    }
    pub(crate) fn call_languages(&self) -> &[String] {
        self.languages.call_languages()
    }
    pub(crate) fn relative_key(&self, path: &Path) -> io::Result<Option<String>> {
        let mut parts = Vec::new();
        for component in path.components() {
            let Component::Normal(part) = component else {
                return Err(io::Error::other("expected a relative source hint"));
            };
            parts.push(
                part.to_str()
                    .ok_or_else(|| io::Error::other("source path is not UTF-8"))?,
            );
        }
        if parts.is_empty() {
            return Err(io::Error::other("empty source hint"));
        }
        if self
            .plan
            .policy()
            .excludes(&parts.join("/"))
            .map_err(io::Error::other)?
        {
            return Ok(None);
        }
        Ok(Some(parts.join("/")))
    }
    pub(crate) fn event_path(&self, path: &Path) -> Option<PathBuf> {
        let relative = path.strip_prefix(&self.root).ok()?;
        match self.relative_key(relative) {
            Ok(Some(_)) => Some(relative.to_path_buf()),
            Ok(None) => None,
            Err(_) => Some(PathBuf::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_excludes_root_build_trees_but_preserves_nested_source() {
        let temp = tempfile::tempdir().unwrap();
        for name in ["src", "target", ".git", "node_modules", "drivers/target"] {
            std::fs::create_dir_all(temp.path().join(name)).unwrap();
        }
        for name in [
            "src/main.rs",
            "target/build.rs",
            ".git/a.rs",
            "node_modules/b.rs",
            "drivers/target/real.rs",
            "src/lpc.lpc",
        ] {
            std::fs::write(temp.path().join(name), "fn f() {}").unwrap();
        }
        let directory = Directory::open(temp.path()).unwrap();
        let capture = directory.capture().unwrap();
        assert_eq!(
            capture
                .files
                .iter()
                .map(|file| file.path.as_str())
                .collect::<Vec<_>>(),
            ["drivers/target/real.rs", "src/main.rs"]
        );
        assert_eq!(
            capture.files[0]
                .source
                .read_all(usize::MAX)
                .unwrap()
                .bytes(),
            b"fn f() {}"
        );
        assert!(!directory.relevant(&directory.root().join("target/build.rs")));
        assert!(directory.relevant(&directory.root().join("drivers/target/real.rs")));
        assert!(!directory.relevant(Path::new("/elsewhere/a.rs")));
        assert!(!directory.relevant(&directory.root().join("notes.txt")));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(temp.path().join("src"), temp.path().join("linked"))
                .unwrap();
            std::os::unix::fs::symlink(
                temp.path().join("src/main.rs"),
                temp.path().join("link.rs"),
            )
            .unwrap();
            assert_eq!(directory.capture().unwrap().files.len(), 2);
        }
    }

    #[test]
    fn path_capture_only_returns_candidates_and_detects_removal() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("a.rs"), "fn a() {}").unwrap();
        std::fs::write(temp.path().join("b.rs"), "fn b() {}").unwrap();
        let directory = Directory::open(temp.path()).unwrap();
        let capture = directory
            .capture_paths(&BTreeSet::from(["a.rs".into(), "gone.rs".into()]))
            .unwrap();
        assert!(capture.directories.is_none());
        assert_eq!(capture.files.len(), 1);
        assert_eq!(capture.files[0].path, "a.rs");
        assert_eq!(
            capture.files[0]
                .source
                .read_all(usize::MAX)
                .unwrap()
                .bytes(),
            b"fn a() {}"
        );
        assert_eq!(capture.removed, ["gone.rs"]);
    }

    #[test]
    fn excluded_hints_are_silent_and_hint_capacity_promotes_to_reconciliation() {
        let temp = tempfile::tempdir().unwrap();
        let dir = Directory::open(temp.path()).unwrap();
        std::fs::create_dir(temp.path().join("target")).unwrap();
        std::fs::write(temp.path().join("target/a.rs"), "fn ignored() {}").unwrap();
        let capture = dir
            .capture_paths(&BTreeSet::from(["target/a.rs".into()]))
            .unwrap();
        assert!(capture.files.is_empty());
        assert!(capture.removed.is_empty());
        assert!(capture.directories.is_none());
        let mut scope = CaptureScope::Paths(
            (0..MAX_PATH_HINTS)
                .map(|i| format!("f{i}.rs").into())
                .collect(),
        );
        scope.merge(CaptureScope::Paths(["f0.rs".into()].into()));
        assert!(matches!(&scope, CaptureScope::Paths(paths) if paths.len() == MAX_PATH_HINTS));
        scope.merge(CaptureScope::Paths(["extra.rs".into()].into()));
        assert_eq!(scope, CaptureScope::Reconcile);
        scope.merge(CaptureScope::Paths(["a.rs".into()].into()));
        assert_eq!(scope, CaptureScope::Reconcile);
    }
    #[test]
    fn directory_and_invalid_hints_reconcile_without_reading_outside_root() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("nested")).unwrap();
        std::fs::write(temp.path().join("nested/a.rs"), "fn a() {}").unwrap();
        let directory = Directory::open(temp.path()).unwrap();
        for path in ["nested", "../outside.rs", "/outside.rs", ""] {
            let capture = directory
                .capture_paths(&BTreeSet::from([path.into()]))
                .unwrap();
            assert!(capture.directories.is_some());
            assert_eq!(capture.files[0].path, "nested/a.rs");
        }
    }

    #[test]
    fn missing_and_non_directory_ancestors_require_discovery() {
        let root = tempfile::tempdir().unwrap();
        let directory = Directory::open(root.path()).unwrap();
        std::fs::write(root.path().join("live.rs"), "fn live() {}").unwrap();
        std::fs::write(root.path().join("file"), "plain").unwrap();
        for hint in ["missing/a.rs", "file/a.rs"] {
            let capture = directory
                .capture_paths(&BTreeSet::from([hint.into()]))
                .unwrap();
            assert!(capture.directories.is_some());
            assert_eq!(capture.files[0].path, "live.rs");
        }
    }
    #[cfg(unix)]
    #[test]
    fn replaced_root_and_unreadable_parents_cannot_be_treated_as_leaf_deletions() {
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("root");
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir(&root).unwrap();
        std::fs::write(outside.path().join("secret.rs"), "secret").unwrap();
        let directory = Directory::open(&root).unwrap();
        std::fs::remove_dir(&root).unwrap();
        std::os::unix::fs::symlink(outside.path(), &root).unwrap();
        assert!(directory.capture().is_err());
        assert!(
            directory
                .capture_paths(&["secret.rs".into()].into())
                .is_err()
        );
        std::fs::remove_file(&root).unwrap();
        std::fs::create_dir(&root).unwrap();
        let locked = root.join("locked");
        std::fs::create_dir(&locked).unwrap();
        std::fs::write(locked.join("a.rs"), "fn a() {}").unwrap();
        let permissions = std::fs::metadata(&locked).unwrap().permissions();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o0)).unwrap();
        let inaccessible = std::fs::symlink_metadata(locked.join("a.rs")).is_err();
        let result = directory.capture_paths(&["locked/a.rs".into()].into());
        std::fs::set_permissions(&locked, permissions).unwrap();
        if inaccessible {
            let capture = result.unwrap();
            assert!(capture.directories.is_some());
            assert!(capture.removed.is_empty());
            assert_eq!(
                capture.permission_denied.paths,
                BTreeSet::from(["locked".into()])
            );
        }
    }
    #[cfg(unix)]
    #[test]
    fn path_capture_excludes_leaf_symlinks_and_reconciles_changed_ancestors() {
        let source = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.rs"), "fn outside() {}").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret.rs"),
            source.path().join("leaf.rs"),
        )
        .unwrap();
        std::os::unix::fs::symlink(outside.path(), source.path().join("parent")).unwrap();
        let directory = Directory::open(source.path()).unwrap();
        let leaf = directory
            .capture_paths(&BTreeSet::from(["leaf.rs".into()]))
            .unwrap();
        assert!(leaf.files.is_empty());
        assert_eq!(leaf.removed, ["leaf.rs"]);
        assert!(leaf.directories.is_none());
        let parent = directory
            .capture_paths(&BTreeSet::from(["parent/secret.rs".into()]))
            .unwrap();
        assert!(parent.files.is_empty());
        assert!(parent.directories.is_some());
    }
}
