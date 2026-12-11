//! Captured-source mirror and semantic lookup shared by non-Cargo adapters.
use super::inputs::Inputs;
use crate::{
    definitions::{self, Answer, Location, Position, Provider, RepositoryAnswer, RepositoryPhase},
    dependency_sources::{
        ARCHIVE_REPLAY_DEPTH, ArchiveCaller, ArchiveCallerSource, Capture, Catalog,
        DecompiledDocument, FILES as DEPENDENCY_FILES, Input,
    },
    ecmascript_dependencies::{Installations, manifest_id},
    lsp::{Client, DocumentSync},
    review_source::{DirectoryInput, ReadEntry, ReviewInput},
};
use serde_json::json;
use std::{
    cell::{Cell, OnceCell},
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use vizzi_core::{
    comparison::{EntryKind, ReviewPath},
    model::{ContentId, Document, Snapshot, SnapshotId},
    structure::{CallLookup, Symbol},
};

const FILE_BYTES: usize = 8 * 1024 * 1024;
const WORKSPACE_BYTES: usize = 128 * 1024 * 1024;
const ARCHIVES_PER_LOOKUP: usize = 4;
const MATRIX_MANIFESTS: usize = 512;
const DECOMPILED_USE_LIMIT: usize = 512;

pub(super) trait Profile: Send + Sync {
    fn languages(&self) -> &'static [&'static str];

    fn csharp_project_loading(&self) -> Option<&super::CSharpProjectLoading> {
        None
    }

    fn accepts(&self, language: &str) -> bool {
        self.languages().contains(&language)
    }

    fn includes_path(&self, _path: &str) -> bool {
        true
    }

    fn includes_document(&self, doc: &Document) -> bool {
        self.includes_path(doc.path()) && language(doc).is_some_and(|lang| self.accepts(lang))
    }

    fn mirror_root(&self, _workspace: &Path, temporary: &Path) -> PathBuf {
        temporary.into()
    }

    fn checks_mirror_source(&self) -> bool {
        false
    }

    fn reuses_repository_context_across_captures(&self) -> bool {
        true
    }

    fn omits_utf8_bom(&self) -> bool {
        false
    }

    fn inputs<'a>(&'a self, root: &'a Path, snapshot: &'a Snapshot) -> Result<Inputs<'a>, String>;
    fn java_project_kind(&self, _snapshot: &Snapshot) -> Option<&'static str> {
        None
    }
    fn imported_inputs<'a>(
        &'a self,
        _root: &'a Path,
        _snapshot: &'a Snapshot,
    ) -> Result<Inputs<'a>, String> {
        Err("Java project import is unavailable".into())
    }
    fn verify_import(
        &self,
        _client: &mut Client,
        _mirror: &Path,
        _snapshot: &Snapshot,
    ) -> Result<(), String> {
        Err("Java project import is unavailable".into())
    }
    fn external_source<'a>(&self, _path: &'a Path, _hint: &'a str) -> Option<ExternalSource<'a>> {
        None
    }

    fn dependency_input(
        &self,
        _workspace: &Path,
        path: &Path,
        configuration: &str,
        hint: &str,
    ) -> Result<Input, String> {
        let ExternalSource {
            root,
            language,
            package,
        } = self
            .external_source(path, hint)
            .ok_or("Unsupported external source language")?;
        if !self.accepts(language) {
            return Err("External source language differs".into());
        }
        Ok(Input {
            root: root.into(),
            path: path
                .strip_prefix(root)
                .map_err(|error| error.to_string())?
                .to_str()
                .ok_or("External filename is not UTF-8")?
                .replace('\\', "/"),
            language: language.into(),
            package: package.into(),
            version: None,
            configuration: configuration.into(),
            mirror_path: None,
            archive: None,
            installation: None,
        })
    }

    fn archive_input(
        &self,
        _client: &mut Client,
        _uri: &url::Url,
        _configuration: &str,
    ) -> Result<Option<Input>, String> {
        Ok(None)
    }

    fn verify_archive(&self, _client: &mut Client, _uri: &str, _text: &str) -> Result<(), String> {
        Err("Archive lookup is unavailable for this language".into())
    }

    fn decompiled_document(
        &self,
        _client: &mut Client,
        _mirror: &Path,
        _snapshot: &Snapshot,
        _uri: &url::Url,
    ) -> Result<Option<DecompiledDocument>, String> {
        Ok(None)
    }

    fn decompiled_local_definition(
        &self,
        _client: &mut Client,
        _capture: &Capture,
        _position: Position,
    ) -> Result<Option<Position>, String> {
        Ok(None)
    }

    fn document_language<'a>(&self, _path: &Path, language: &'a str) -> &'a str {
        language
    }

    fn project_error(
        &self,
        _client: &mut Client,
        _path: &Path,
        _rejected_configs: &BTreeMap<PathBuf, String>,
    ) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn signature_only(&self, _path: &Path) -> bool {
        false
    }

    fn filter_references(
        &self,
        _lookup: ReferenceLookup<'_>,
        locations: Vec<Location>,
    ) -> Result<Vec<Location>, String> {
        Ok(locations)
    }
}

pub(super) struct ExternalSource<'a> {
    pub root: &'a Path,
    pub language: &'a str,
    pub package: &'a str,
}

pub(super) struct ProjectServer {
    root: PathBuf,
    cache: PathBuf,
    executable: PathBuf,
    profile: Box<dyn Profile>,
    sources: Arc<Catalog>,
    state: Mutex<Session>,
    import_gate: Mutex<()>,
    imported_configuration: Mutex<Option<String>>,
}
#[derive(Default)]
struct Session {
    workspace: Option<Workspace>,
    imported: bool,
}
struct Workspace {
    client: Client,
    _directory: tempfile::TempDir,
    mirror: PathBuf,
    _private_state: Option<tempfile::TempDir>,
    configuration: String,
    mirrored_snapshot: SnapshotId,
    mirrored_source: Option<blake3::Hash>,
    rejected_configs: BTreeMap<PathBuf, String>,
    files: BTreeMap<String, String>,
    opened: BTreeSet<PathBuf>,
    external: BTreeSet<PathBuf>,
    archives: BTreeMap<String, String>,
    decompiled_uses: BTreeMap<String, DecompiledUse>,
    reached_manifests: BTreeMap<PathBuf, ContentId>,
    matrix_manifests: BTreeMap<PathBuf, ContentId>,
    installations: Option<Installations>,
    next: i32,
    #[cfg(test)]
    reconciliations: usize,
}

#[derive(Clone)]
struct DecompiledUse {
    path: String,
    position: Position,
    destination: Position,
}

#[derive(Clone, Copy)]
enum LookupKind<'a> {
    Definition,
    References,
    RepositoryDefinition {
        report: &'a dyn Fn(RepositoryPhase),
        scan: Option<&'a OnceCell<ScanConfiguration>>,
    },
}

impl<'a> LookupKind<'a> {
    fn progress(self) -> Option<&'a dyn Fn(RepositoryPhase)> {
        match self {
            Self::RepositoryDefinition { report, .. } => Some(report),
            _ => None,
        }
    }

    fn scan(self) -> Option<&'a OnceCell<ScanConfiguration>> {
        match self {
            Self::RepositoryDefinition { scan, .. } => scan,
            _ => None,
        }
    }
}

struct ScanConfiguration {
    digest: String,
    imported: bool,
    changed: Cell<bool>,
}

impl ScanConfiguration {
    fn check_installations(&self, workspace: &Workspace) -> Result<(), String> {
        if workspace
            .installations
            .as_ref()
            .is_none_or(Installations::unchanged)
        {
            return Ok(());
        }
        self.changed.set(true);
        Err("Installed package roots changed during semantic scan".into())
    }
}

struct RepositoryScan<'a> {
    provider: &'a ProjectServer,
    snapshot: Arc<Snapshot>,
    configuration: OnceCell<ScanConfiguration>,
}

impl definitions::RepositoryScan for RepositoryScan<'_> {
    fn definition(
        &self,
        path: &str,
        byte: usize,
        report: &dyn Fn(RepositoryPhase),
    ) -> Result<RepositoryAnswer, String> {
        self.provider.repository_lookup(
            &self.snapshot,
            path,
            byte,
            LookupKind::RepositoryDefinition {
                report,
                scan: Some(&self.configuration),
            },
        )
    }

    fn verify(&self, context: Option<&str>, previous_capture: Option<bool>) -> bool {
        if self
            .configuration
            .get()
            .is_some_and(|scan| scan.changed.get())
        {
            return false;
        }
        context.is_none_or(|context| {
            self.provider
                .checked_repository_context(&self.snapshot, previous_capture, false)
                .as_deref()
                == Some(context)
        })
    }
}

struct Lookup<'a> {
    snapshot: &'a Snapshot,
    doc: &'a Document,
    text: &'a str,
    position: Position,
    language: &'a str,
    external: Option<&'a Capture>,
    kind: LookupKind<'a>,
    imported: bool,
}

type DefinitionLocations = Vec<(Option<PathBuf>, Position)>;
type DecompiledDocuments = BTreeMap<url::Url, (Vec<Position>, DecompiledDocument)>;

pub(super) struct ReferenceLookup<'a> {
    pub path: &'a Path,
    pub position: Position,
    language: &'a str,
    snapshot: &'a Snapshot,
    sources: &'a Catalog,
    workspace: &'a mut Workspace,
}

impl ReferenceLookup<'_> {
    pub(super) fn definitions_at(
        &mut self,
        location: &Location,
        include: impl FnOnce(&Document, usize) -> bool,
    ) -> Result<Option<DefinitionLocations>, String> {
        let external = location
            .capture
            .as_ref()
            .map(|id| self.sources.get(id))
            .transpose()?
            .flatten();
        let doc = external
            .as_ref()
            .map(|capture| capture.doc())
            .or_else(|| {
                self.snapshot
                    .file_by_path(&location.path)
                    .map(AsRef::as_ref)
            })
            .ok_or("Reference source expired")?;
        let text = source(doc)?;
        let byte = definitions::byte_offset(&text, location.position)?;
        if !include(doc, byte) {
            return Ok(None);
        }
        let path = match &external {
            Some(capture) => self.workspace.dependency_path(capture)?,
            None => self.workspace.mirror.as_path().join(&location.path),
        };
        self.workspace.open(&path, self.language, &text)?;
        self.workspace
            .client
            .definitions(&path, location.position)
            .map(Some)
    }
}

fn source(doc: &Document) -> Result<String, String> {
    doc.captured()
        .read_text(FILE_BYTES)
        .map_err(|e| e.to_string())?
        .map(|text| text.into_owned())
        .ok_or_else(|| "Captured semantic source is not UTF-8".into())
}
pub(super) fn verify_mirror_source(
    reader: &mut DirectoryInput,
    doc: &Document,
) -> Result<(), String> {
    let path = ReviewPath::parse(doc.path().as_bytes().to_vec()).map_err(|e| e.to_string())?;
    let entry = reader
        .read(&path, FILE_BYTES, &|| false)
        .map_err(|e| e.to_string())?;
    if let ReadEntry::Present {
        kind: EntryKind::Regular { .. },
        bytes,
        ..
    } = entry
        && ContentId::derive(&[&bytes]) == *doc.content()
    {
        return Ok(());
    }
    Err(format!(
        "Mirrored project source differs from the capture: {}",
        doc.path()
    ))
}
fn language(doc: &Document) -> Option<&str> {
    doc.analyses()
        .first()
        .map(|analysis| analysis.context.language.as_str())
}
pub(super) fn write(root: &Path, path: &str, bytes: &[u8]) -> Result<(), String> {
    if path.is_empty()
        || path.contains('\\')
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return Err("Invalid captured project path".into());
    }
    let target = root.join(path);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(target, bytes).map_err(|e| e.to_string())
}
impl ProjectServer {
    pub(super) fn new(
        root: PathBuf,
        cache: PathBuf,
        executable: PathBuf,
        profile: impl Profile + 'static,
        sources: Arc<Catalog>,
    ) -> Self {
        Self {
            root,
            cache,
            executable,
            profile: Box::new(profile),
            sources,
            state: Mutex::new(Session::default()),
            import_gate: Mutex::new(()),
            imported_configuration: Mutex::default(),
        }
    }
    fn workspace(&self, snapshot: &Snapshot, inputs: Inputs<'_>) -> Result<Workspace, String> {
        fs::create_dir_all(&self.cache).map_err(|e| e.to_string())?;
        let cache = self.cache.canonicalize().map_err(|e| e.to_string())?;
        let directory = tempfile::Builder::new()
            .prefix("captured-")
            .tempdir_in(cache)
            .map_err(|e| e.to_string())?;
        let mirror = self.profile.mirror_root(&self.root, directory.path());
        fs::create_dir_all(&mirror).map_err(|e| e.to_string())?;
        let mut files = BTreeMap::new();
        let mut total = 0;
        let documents = || {
            snapshot
                .documents()
                .iter()
                .filter(|doc| self.profile.includes_document(doc))
        };
        for doc in documents() {
            let text = source(doc)?;
            total += text.len();
            if total > WORKSPACE_BYTES {
                return Err("Captured workspace exceeds semantic allowance".into());
            }
            write(&mirror, doc.path(), text.as_bytes())?;
            files.insert(doc.path().into(), doc.version().as_str().into());
        }
        let configuration = inputs.digest().to_owned();
        let prepared = inputs.prepare(&mirror)?;
        let client = if let Some(permission) = self.profile.csharp_project_loading() {
            Client::configured_with_permit(
                &self.executable,
                &mirror,
                prepared.setup,
                Some(|| permission.authorize_launch()),
            )?
        } else {
            Client::configured(&self.executable, &mirror, prepared.setup)?
        };
        Ok(Workspace {
            _directory: directory,
            mirror,
            client,
            _private_state: prepared.private_state,
            configuration,
            mirrored_snapshot: snapshot.id().clone(),
            mirrored_source: Some(definitions::repository_source_fingerprint(documents())),
            rejected_configs: prepared.rejected_configs,
            files,
            opened: BTreeSet::new(),
            external: BTreeSet::new(),
            archives: BTreeMap::new(),
            decompiled_uses: BTreeMap::new(),
            reached_manifests: BTreeMap::new(),
            matrix_manifests: BTreeMap::new(),
            installations: prepared.installations,
            next: 0,
            #[cfg(test)]
            reconciliations: 0,
        })
    }
    fn lookup_source(&self, doc: &Document, external: bool) -> Result<String, String> {
        if !external && !self.profile.includes_path(doc.path()) {
            return Err("Captured source is outside the configured source roots".into());
        }
        source(doc)
    }
    fn archive_uri(
        &self,
        workspace: &mut Workspace,
        snapshot: &Snapshot,
        capture: &Capture,
        text: &str,
        imported: bool,
        remaining: usize,
    ) -> Result<String, String> {
        capture.verify()?;
        if let Some(uri) = workspace
            .archives
            .iter()
            .find_map(|(uri, id)| (id == &capture.origin.capture).then(|| uri.clone()))
        {
            self.profile
                .verify_archive(&mut workspace.client, &uri, text)?;
            return Ok(uri);
        }
        if remaining == 0 {
            return Err(
                "Archive caller trail exceeds the replay allowance; reopen from its caller".into(),
            );
        }
        let witness = capture
            .archive_caller
            .as_ref()
            .ok_or("Reopen archive source from its caller to continue navigation")?;
        let caller_uri = match &witness.source {
            ArchiveCallerSource::Repository { path, content } => {
                let doc = snapshot
                    .file_by_path(path)
                    .filter(|doc| self.profile.includes_document(doc) && doc.content() == content)
                    .ok_or("Archive caller changed or is unavailable; reopen from its caller")?;
                if imported {
                    let mut reader = DirectoryInput::open(workspace.mirror.as_path())
                        .map_err(|e| e.to_string())?;
                    verify_mirror_source(&mut reader, doc)?;
                }
                let path = workspace.mirror.as_path().join(doc.path());
                let caller_text = source(doc)?;
                definitions::byte_offset(&caller_text, witness.position)?;
                workspace.open(
                    &path,
                    self.profile
                        .document_language(&path, &capture.input.language),
                    &caller_text,
                )?;
                crate::lsp::uri(&path)?
            }
            ArchiveCallerSource::Archive { capture: id } => {
                let parent = self
                    .sources
                    .get(id)?
                    .filter(|parent| {
                        parent.input.archive.is_some()
                            && parent.input.language == capture.input.language
                    })
                    .ok_or("Archive caller expired; reopen it from the repository")?;
                let caller_text = source(parent.doc())?;
                definitions::byte_offset(&caller_text, witness.position)?;
                self.archive_uri(
                    workspace,
                    snapshot,
                    &parent,
                    &caller_text,
                    imported,
                    remaining - 1,
                )?
            }
        };
        let results = workspace
            .client
            .lookup_locations(&caller_uri, witness.position, false)?;
        let candidates = results
            .into_iter()
            .filter(|(uri, position)| uri.scheme() != "file" && *position == witness.destination)
            .take(ARCHIVES_PER_LOOKUP + 1)
            .collect::<Vec<_>>();
        if candidates.len() > ARCHIVES_PER_LOOKUP {
            return Err("Archive caller has too many destinations; reopen from its caller".into());
        }
        let mut matched = None;
        for (uri, _) in candidates {
            let Ok(Some(input)) =
                self.profile
                    .archive_input(&mut workspace.client, &uri, &workspace.configuration)
            else {
                continue;
            };
            if input.root != capture.input.root
                || input.path != capture.input.path
                || input.archive != capture.input.archive
                || input.language != capture.input.language
                || input.package != capture.input.package
                || input.version != capture.input.version
            {
                continue;
            }
            if matched.replace(String::from(uri)).is_some() {
                return Err(
                    "Archive caller has multiple matching destinations; reopen from its caller"
                        .into(),
                );
            }
        }
        let uri = matched.ok_or("Archive destination changed; reopen from its caller")?;
        workspace
            .archives
            .insert(uri.clone(), capture.origin.capture.clone());
        Ok(uri)
    }
    fn inputs<'a>(&'a self, snapshot: &'a Snapshot, imported: bool) -> Result<Inputs<'a>, String> {
        if imported {
            self.profile.imported_inputs(&self.root, snapshot)
        } else {
            self.profile.inputs(&self.root, snapshot)
        }
    }

    fn verified_decompiled_use<'a>(
        &self,
        workspace: &mut Workspace,
        snapshot: &'a Snapshot,
        source: &Capture,
        uri: &url::Url,
        position: Position,
    ) -> Result<(&'a Document, String, Position), String> {
        let usage = source
            .decompiled_definition(position)
            .and_then(|symbol| workspace.decompiled_uses.get(&symbol.id))
            .cloned()
            .ok_or(
                "Semantic references need a verified, unambiguous use of this assembly declaration",
            )?;
        let caller = snapshot
            .file_by_path(&usage.path)
            .filter(|doc| self.profile.includes_document(doc))
            .ok_or("The verified assembly caller is outside the capture")?;
        let mirror = workspace.mirror.as_path();
        let mut reader = DirectoryInput::open(mirror).map_err(|e| e.to_string())?;
        verify_mirror_source(&mut reader, caller)?;
        let caller_uri = crate::lsp::uri(&mirror.join(caller.path()))?;
        let definitions = workspace
            .client
            .lookup_locations(&caller_uri, usage.position, false)?;
        verify_mirror_source(&mut reader, caller)?;
        if definitions.as_slice() != [(uri.clone(), usage.destination)] {
            return Err(
                "The assembly caller no longer resolves unambiguously to this declaration".into(),
            );
        }
        Ok((caller, caller_uri, usage.position))
    }

    fn decompiled_documents(
        &self,
        workspace: &mut Workspace,
        snapshot: &Snapshot,
        request_doc: Option<&Document>,
        locations: &[(url::Url, Position)],
        remaining: &mut usize,
    ) -> Result<DecompiledDocuments, String> {
        let mirror = workspace.mirror.as_path();
        let mut pending = BTreeMap::<_, (Vec<_>, _)>::new();
        for (uri, position) in locations.iter().filter(|(uri, _)| uri.scheme() == "csharp") {
            if let Some((positions, _)) = pending.get_mut(uri) {
                positions.push(*position);
            } else if *remaining > 0 {
                *remaining -= 1;
                let document = self
                    .profile
                    .decompiled_document(&mut workspace.client, mirror, snapshot, uri)
                    .ok()
                    .flatten();
                pending.insert(uri.clone(), (vec![*position], document));
            }
        }
        if pending.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut reader = DirectoryInput::open(mirror).map_err(|error| error.to_string())?;
        if let Some(doc) = request_doc {
            verify_mirror_source(&mut reader, doc)?;
        }
        let mut projects = BTreeSet::new();
        for (_, doc) in pending.values() {
            if let Some(doc) = doc
                && projects.insert(doc.project.as_str())
            {
                let project = snapshot
                    .file_by_path(&doc.project)
                    .ok_or("Decompiled project is outside the capture")?;
                verify_mirror_source(&mut reader, project)?;
            }
        }
        Ok(pending
            .into_iter()
            .filter_map(|(uri, (positions, document))| Some((uri, (positions, document?))))
            .collect())
    }

    fn capture_decompiled_locations(
        &self,
        workspace: &mut Workspace,
        snapshot: &Snapshot,
        request_doc: Option<&Document>,
        locations: &[(url::Url, Position)],
    ) -> Result<BTreeMap<url::Url, Arc<Capture>>, String> {
        let mut remaining = ARCHIVES_PER_LOOKUP;
        let pending =
            self.decompiled_documents(workspace, snapshot, request_doc, locations, &mut remaining)?;
        let mirror = workspace.mirror.as_path();
        Ok(pending
            .into_iter()
            .filter_map(|(uri, (positions, document))| {
                let source = self
                    .sources
                    .capture_decompiled(
                        mirror,
                        &workspace.configuration,
                        uri.clone(),
                        document,
                        &positions,
                    )
                    .ok()?;
                Some((uri, source))
            })
            .collect())
    }
    fn lookup(
        &self,
        snapshot: Arc<Snapshot>,
        doc: &Document,
        text: &str,
        byte: usize,
        external: Option<&Capture>,
        kind: LookupKind<'_>,
    ) -> Result<RepositoryAnswer, String> {
        let lang = language(doc).ok_or("Semantic language is unavailable")?;
        if !self.profile.accepts(lang) {
            return Err("Unsupported semantic language".into());
        }
        let (text, byte) = if self.profile.omits_utf8_bom()
            && external.is_none_or(|capture| capture.decompiled_uri.is_none())
            && let Some(text) = text.strip_prefix('\u{feff}')
        {
            (
                text,
                byte.checked_sub(3)
                    .ok_or("Semantic location is inside the UTF-8 BOM")?,
            )
        } else {
            (text, byte)
        };
        let position = definitions::position(text, byte)?;
        let archived = external.filter(|capture| capture.input.archive.is_some());
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(permission) = self.profile.csharp_project_loading() {
            permission.require_allowed()?;
        }
        let imported = state.imported;
        let scan = kind.scan().and_then(OnceCell::get);
        if state
            .workspace
            .as_mut()
            .is_some_and(|workspace| !workspace.client.is_open())
        {
            if scan.is_some() {
                return Err("Language server stopped during semantic scan".into());
            }
            state.workspace = None;
        }
        if imported && state.workspace.is_none() {
            return Err("The imported Java server stopped. Import the project again".into());
        }
        let (configuration, inputs) = match scan {
            Some(prepared) if prepared.imported == imported => (prepared.digest.clone(), None),
            Some(prepared) => {
                prepared.changed.set(true);
                return Err("Project mode changed during semantic scan".into());
            }
            None => {
                let inputs = self.inputs(&snapshot, imported)?;
                (inputs.digest().to_owned(), Some(inputs))
            }
        };
        if archived
            .and_then(|capture| capture.archive_caller.as_ref())
            .is_some_and(|caller| caller.imported && !imported)
        {
            return Err("Import the Java project before continuing from this archive".into());
        }
        if external.is_some_and(|capture| {
            capture.archive_caller.is_none() && capture.input.configuration != configuration
        }) {
            return Err("Dependency configuration changed; reopen from its caller".into());
        }
        let mut workspace = match state.workspace.take() {
            Some(workspace)
                if workspace.configuration == configuration
                    && workspace.reached_manifests.len() < DEPENDENCY_FILES
                    && workspace.matrix_manifests.len() < MATRIX_MANIFESTS
                    && workspace.manifests_unchanged() =>
            {
                workspace
            }
            previous if imported => {
                state.workspace = previous;
                return Err("Java build configuration changed; import the project again".into());
            }
            previous if external.is_some_and(|capture| capture.decompiled_uri.is_some()) => {
                state.workspace = previous;
                return Err(
                    "Reopen decompiled source from its caller in the current project".into(),
                );
            }
            previous if archived.is_some_and(|capture| capture.archive_caller.is_none()) => {
                state.workspace = previous;
                return Err("Reopen archive source from its caller to continue navigation".into());
            }
            _ => {
                let inputs = match inputs {
                    Some(inputs) => inputs,
                    None => {
                        let inputs = self.inputs(&snapshot, imported)?;
                        if inputs.digest() != configuration {
                            if let Some(scan) = scan {
                                scan.changed.set(true);
                            }
                            return Err("Project inputs changed during semantic scan".into());
                        }
                        inputs
                    }
                };
                if let Some(report) = kind.progress() {
                    report(RepositoryPhase::Starting);
                }
                self.workspace(&snapshot, inputs)?
            }
        };
        if let Some(scan) = kind.scan() {
            scan.get_or_init(|| ScanConfiguration {
                digest: configuration,
                imported,
                changed: Cell::new(false),
            });
        }
        let mut keep_on_error = false;
        let answer = self.lookup_workspace(
            &mut workspace,
            Lookup {
                snapshot: &snapshot,
                doc,
                text,
                position,
                language: lang,
                external,
                kind,
                imported,
            },
            &mut keep_on_error,
        );
        if imported && !workspace.client.is_open() {
            if kind.scan().is_some() && (keep_on_error || answer.is_ok()) {
                state.workspace = Some(workspace);
            }
            return answer.map_err(|error| format!("{error}. Import the Java project again"));
        }
        if imported || keep_on_error || answer.is_ok() {
            state.workspace = Some(workspace);
        }
        answer
    }

    fn lookup_workspace(
        &self,
        workspace: &mut Workspace,
        query: Lookup<'_>,
        keep_on_error: &mut bool,
    ) -> Result<RepositoryAnswer, String> {
        let Lookup {
            snapshot,
            doc,
            text,
            position,
            language: lang,
            external,
            kind,
            imported,
        } = query;
        let references = matches!(kind, LookupKind::References);
        let repository_only = matches!(kind, LookupKind::RepositoryDefinition { .. });
        let go_matrix = repository_only && lang == "go";
        let go_import = go_matrix
            && super::go::import_position(doc, text, definitions::byte_offset(text, position)?);
        let configuration = workspace.configuration.clone();
        let archived = external.filter(|capture| capture.input.archive.is_some());
        workspace.sync(snapshot, self.profile.as_ref(), imported)?;
        let mut mirror_source = (imported || self.profile.checks_mirror_source())
            .then(|| DirectoryInput::open(workspace.mirror.as_path()))
            .transpose()
            .map_err(|e| e.to_string())?;
        if let Some(reader) = &mut mirror_source
            && external.is_none()
        {
            verify_mirror_source(reader, doc)?;
        }
        let importer = external.map_or(Some(doc.path()), |capture| {
            capture
                .input
                .installation
                .as_ref()
                .and_then(|package| package.importer.as_deref())
        });
        let mut request_doc = external.is_none().then_some(doc);
        let mut request_position = position;
        let mut decompiled_project = None;
        let (path, request_uri) = if let Some(capture) = external
            && let Some(uri) = &capture.decompiled_uri
        {
            let mirror = workspace.mirror.as_path();
            if capture.input.root != mirror {
                *keep_on_error = workspace.client.is_open();
                return Err(
                    "Reopen decompiled source from its caller in the current project".into(),
                );
            }
            let original_use = if references {
                Some(
                    self.verified_decompiled_use(workspace, snapshot, capture, uri, position)
                        .inspect_err(|_| *keep_on_error = workspace.client.is_open())?,
                )
            } else {
                None
            };
            let mirror = workspace.mirror.as_path();
            let document = self
                .profile
                .decompiled_document(&mut workspace.client, mirror, snapshot, uri)?
                .filter(|doc| {
                    doc.path == capture.doc().path()
                        && doc.assembly == capture.origin.label
                        && doc.text == text
                });
            let Some(document) = document else {
                *keep_on_error = workspace.client.is_open();
                return Err("Decompiled source changed; reopen it from its caller".into());
            };
            decompiled_project = Some(
                snapshot
                    .file_by_path(&document.project)
                    .ok_or("Decompiled project is outside the capture")?,
            );
            if let Some((caller, caller_uri, caller_position)) = original_use {
                request_doc = Some(caller);
                request_position = caller_position;
                (None, caller_uri)
            } else {
                (None, uri.to_string())
            }
        } else if let Some(capture) = archived {
            let uri = self
                .archive_uri(
                    workspace,
                    snapshot,
                    capture,
                    text,
                    imported,
                    ARCHIVE_REPLAY_DEPTH,
                )
                .inspect_err(|_| {
                    *keep_on_error = workspace.client.is_open();
                })?;
            (None, uri)
        } else {
            let path = if let Some(capture) = external {
                capture.verify()?;
                let path = workspace.dependency_path(capture)?;
                if let Some(importer) = importer {
                    let document = snapshot
                        .file_by_path(importer)
                        .ok_or("The package importer is outside the current capture")?;
                    let lang = language(document)
                        .filter(|lang| self.profile.accepts(lang))
                        .ok_or("The package importer's language changed")?;
                    let importer = workspace.mirror.as_path().join(importer);
                    workspace.open(
                        &importer,
                        self.profile.document_language(&importer, lang),
                        &source(document)?,
                    )?;
                }
                workspace.remember_manifest(&capture.input)?;
                workspace.external.insert(path.clone());
                path
            } else {
                workspace.mirror.as_path().join(doc.path())
            };
            workspace.open(&path, self.profile.document_language(&path, lang), text)?;
            if let Some(error) = self.profile.project_error(
                &mut workspace.client,
                &path,
                &workspace.rejected_configs,
            )? {
                *keep_on_error = true;
                return Err(error);
            }
            let uri = crate::lsp::uri(&path)?;
            (Some(path), uri)
        };
        let captures = self.sources.sources()?;
        let retained = captures
            .iter()
            .filter(|capture| {
                self.profile.accepts(&capture.input.language)
                    && capture.input.archive.is_none()
                    && capture.input.configuration == configuration
                    && capture.verify().is_ok()
            })
            .filter_map(|capture| workspace.dependency_path(capture).ok())
            .collect::<BTreeSet<_>>();
        workspace.prune_external(&retained)?;
        for capture in captures {
            if self.profile.accepts(&capture.input.language)
                && capture.input.archive.is_none()
                && capture.input.configuration == configuration
                && capture.verify().is_ok()
                && let Ok(path) = workspace.dependency_path(&capture)
            {
                workspace.open_dependency(&path, &capture, self.profile.as_ref())?;
            }
        }
        let mut locations = vec![];
        let mut dependencies = vec![];
        let mut dependency_budget = definitions::MATRIX_DEPENDENCIES_PER_LOOKUP;
        let mut outside = 0;
        let mut signatures = 0;
        let mut archive_budget = ARCHIVES_PER_LOOKUP;
        let mut stable = false;
        let caller_position = position;
        let scan = kind.scan().and_then(OnceCell::get);
        for _ in 0..3 {
            if let Some(scan) = scan {
                scan.check_installations(workspace)?;
            }
            let mut raw = workspace.client.lookup_locations_with_progress(
                &request_uri,
                request_position,
                references,
                kind.progress(),
            );
            if go_matrix
                && raw
                    .as_ref()
                    .is_err_and(|error| super::go::missing_definition(error, go_import))
            {
                raw = Ok(Vec::new());
            }
            if let Some(scan) = scan {
                scan.check_installations(workspace)?;
                *keep_on_error |= raw.is_err();
            }
            let mut raw = raw?;
            if go_import {
                let mut directories = BTreeSet::new();
                raw.retain(|(uri, _)| {
                    uri.to_file_path()
                        .ok()
                        .and_then(|path| path.parent().map(Path::to_owned))
                        .is_none_or(|path| directories.insert(path))
                });
            }
            if let (Some(reader), Some(request_doc)) = (&mut mirror_source, request_doc) {
                verify_mirror_source(reader, request_doc)?;
            }
            locations.clear();
            outside = 0;
            signatures = 0;
            let mut changed = false;
            let mut verified = BTreeSet::new();
            if raw.is_empty()
                && !references
                && let Some(source) = external.filter(|source| source.decompiled_uri.is_some())
                && let Some(position) = self.profile.decompiled_local_definition(
                    &mut workspace.client,
                    source,
                    position,
                )?
            {
                locations.push(Location {
                    capture: Some(source.origin.capture.clone()),
                    path: source.doc().path().into(),
                    position,
                });
            }
            let mut matrix_decompiled = BTreeMap::new();
            let decompiled = if repository_only {
                let documents = self.decompiled_documents(
                    workspace,
                    snapshot,
                    request_doc,
                    &raw,
                    &mut dependency_budget,
                )?;
                for (uri, (positions, document)) in documents {
                    if let Ok((dependency, checked)) = crate::dependency_sources::matrix_assembly(
                        snapshot,
                        workspace.mirror.as_path(),
                        &configuration,
                        uri.clone(),
                        document,
                        &positions,
                    ) {
                        dependencies.push(dependency);
                        matrix_decompiled.insert(uri, checked);
                    }
                }
                BTreeMap::new()
            } else if references {
                BTreeMap::new()
            } else {
                self.capture_decompiled_locations(workspace, snapshot, request_doc, &raw)?
            };
            for (target, mut position) in raw {
                if target.scheme() == "csharp" {
                    if repository_only {
                        if !matrix_decompiled
                            .get(&target)
                            .is_some_and(|checked| checked.contains(&position))
                        {
                            outside += 1;
                        }
                        continue;
                    }
                    if let Some(capture) = decompiled.get(&target)
                        && capture.decompiled_definition(position).is_some()
                    {
                        locations.push(Location {
                            capture: Some(capture.origin.capture.clone()),
                            path: capture.doc().path().into(),
                            position,
                        });
                    } else {
                        outside += 1;
                    }
                    continue;
                }
                let Ok(reported) = target.to_file_path() else {
                    if repository_only {
                        if target.scheme() != "jdt"
                            || !definitions::admit_matrix_dependency(
                                &mut dependencies,
                                &mut dependency_budget,
                                || {
                                    let input = self
                                        .profile
                                        .archive_input(
                                            &mut workspace.client,
                                            &target,
                                            &configuration,
                                        )?
                                        .ok_or("The provider did not name a source archive")?;
                                    crate::dependency_sources::matrix_dependency(
                                        &input, position, None,
                                    )
                                },
                            )
                        {
                            outside += 1;
                        }
                        continue;
                    }
                    let caller_source = match (references, external) {
                        (false, None) => Some(ArchiveCallerSource::Repository {
                            path: doc.path().into(),
                            content: doc.content().clone(),
                        }),
                        (false, Some(parent)) if parent.archive_caller.is_some() => {
                            Some(ArchiveCallerSource::Archive {
                                capture: parent.origin.capture.clone(),
                            })
                        }
                        _ => None,
                    };
                    let caller = caller_source.map(|source| ArchiveCaller {
                        source,
                        position: caller_position,
                        destination: position,
                        imported,
                    });
                    let captured = if let Some(id) = workspace.archives.get(target.as_str())
                        && let Some(capture) = self.sources.get(id)?
                        && capture.verify().is_ok()
                    {
                        if caller.is_some() && caller != capture.archive_caller {
                            self.sources
                                .capture_archive(capture.input.clone(), caller, snapshot)
                                .ok()
                        } else {
                            Some(capture)
                        }
                    } else if !references && archive_budget > 0 {
                        archive_budget -= 1;
                        self.profile
                            .archive_input(&mut workspace.client, &target, &configuration)
                            .ok()
                            .flatten()
                            .and_then(|input| {
                                self.sources.capture_archive(input, caller, snapshot).ok()
                            })
                    } else {
                        None
                    };
                    if let Some(capture) = captured {
                        workspace
                            .archives
                            .insert(target.into(), capture.origin.capture.clone());
                        locations.push(Location {
                            capture: Some(capture.origin.capture.clone()),
                            path: capture.doc().path().into(),
                            position,
                        });
                    } else {
                        outside += 1;
                    }
                    continue;
                };
                let target = fs::canonicalize(&reported).unwrap_or_else(|_| reported.clone());
                if !references && self.profile.signature_only(&target) {
                    signatures += 1;
                    continue;
                }
                if let Ok(relative) = target.strip_prefix(workspace.mirror.as_path()) {
                    let relative = relative
                        .to_str()
                        .ok_or("Semantic path is not UTF-8")?
                        .replace('\\', "/");
                    if self.profile.includes_path(&relative)
                        && let Some(document) = snapshot.file_by_path(&relative)
                    {
                        if let Some(reader) = &mut mirror_source
                            && verified.insert(document.path())
                        {
                            verify_mirror_source(reader, document)?;
                        }
                        if self.profile.omits_utf8_bom()
                            && position.line == 0
                            && document.bytes() >= 3
                            && document
                                .captured()
                                .reader()
                                .read(0..3, 3)
                                .map_err(|e| e.to_string())?
                                .as_ref()
                                == b"\xef\xbb\xbf"
                        {
                            position.character = position
                                .character
                                .checked_add(1)
                                .ok_or("C# semantic column exceeds UTF-16 bounds")?;
                        }
                        locations.push(Location {
                            capture: None,
                            path: relative,
                            position,
                        });
                    } else {
                        outside += 1;
                    }
                } else if repository_only {
                    if !definitions::admit_matrix_dependency(
                        &mut dependencies,
                        &mut dependency_budget,
                        || {
                            let input = self.profile.dependency_input(
                                &self.root,
                                &target,
                                &configuration,
                                lang,
                            )?;
                            let dependency = crate::dependency_sources::matrix_dependency(
                                &input, position, None,
                            )?;
                            if fs::canonicalize(&reported).ok().as_ref() != Some(&target) {
                                return Err("Dependency path changed during lookup".into());
                            }
                            Ok(dependency)
                        },
                    ) {
                        outside += 1;
                    }
                } else {
                    let mut input = match self.profile.dependency_input(
                        &self.root,
                        &target,
                        &configuration,
                        lang,
                    ) {
                        Ok(input) => input,
                        Err(_) => {
                            outside += 1;
                            continue;
                        }
                    };
                    input.mirror_path = reported
                        .strip_prefix(workspace.mirror.as_path())
                        .ok()
                        .and_then(Path::to_str)
                        .map(|path| path.replace('\\', "/"));
                    if let Some(package) = &mut input.installation {
                        package.importer = importer.map(str::to_owned);
                    }
                    workspace.remember_manifest(&input)?;
                    let captured = match self.sources.capture(input) {
                        Ok(capture) => capture,
                        Err(_) => {
                            outside += 1;
                            continue;
                        }
                    };
                    captured.verify()?;
                    let path = workspace.dependency_path(&captured)?;
                    changed |=
                        workspace.open_dependency(&path, &captured, self.profile.as_ref())?;
                    locations.push(Location {
                        capture: Some(captured.origin.capture.clone()),
                        path: captured.doc().path().into(),
                        position,
                    });
                }
            }
            if !changed {
                stable = true;
                break;
            }
        }
        if !stable {
            return Err("Dependency source did not stabilize during semantic lookup".into());
        }
        if let (Some(reader), Some(project)) = (&mut mirror_source, decompiled_project) {
            verify_mirror_source(reader, project)?;
        }
        let mut verified = Vec::with_capacity(locations.len());
        for location in locations {
            if let Some(id) = &location.capture
                && !self.sources.get(id)?.is_some_and(|source| {
                    source.verify().is_ok()
                        && (source.input.archive.is_some()
                            || source.decompiled_uri.is_some()
                                && source.input.root == workspace.mirror.as_path()
                            || workspace.dependency_path(&source).is_ok())
                })
            {
                outside += 1;
                continue;
            }
            verified.push(location);
        }
        let mut locations = verified;
        let mut seen_locations = BTreeSet::new();
        locations.retain(|location| {
            seen_locations.insert((
                location.capture.clone(),
                location.path.clone(),
                location.position.line,
                location.position.character,
            ))
        });
        if locations.is_empty() && dependencies.is_empty() {
            outside += signatures;
        }
        if references && let Some(path) = &path {
            locations = self.profile.filter_references(
                ReferenceLookup {
                    path,
                    position,
                    language: lang,
                    snapshot,
                    sources: &self.sources,
                    workspace,
                },
                locations,
            )?;
        }
        let sources = self.sources.sources()?;
        workspace
            .archives
            .retain(|_, id| sources.iter().any(|source| &source.origin.capture == id));
        let retained = sources
            .into_iter()
            .filter(|capture| {
                self.profile.accepts(&capture.input.language)
                    && capture.input.archive.is_none()
                    && capture.input.configuration == configuration
                    && capture.verify().is_ok()
            })
            .filter_map(|capture| workspace.dependency_path(&capture).ok())
            .collect();
        workspace.prune_external(&retained)?;
        for (root, manifest) in dependencies
            .iter()
            .filter_map(|dependency| dependency.manifest.as_ref())
        {
            let expected = workspace
                .matrix_manifests
                .entry(root.clone())
                .or_insert_with(|| manifest.clone());
            if expected != manifest {
                return Err("Installed package manifests changed during semantic lookup".into());
            }
        }
        if !workspace.manifests_unchanged() {
            return Err(
                "Installed package manifests changed during semantic lookup; retry navigation"
                    .into(),
            );
        }
        if kind.scan().is_none() && self.inputs(snapshot, imported)?.digest() != configuration {
            return Err("Project inputs changed during semantic lookup".into());
        }
        if !references
            && external.is_none()
            && outside == 0
            && let [location] = locations.as_slice()
            && let Some(id) = &location.capture
            && let Some(source) = self
                .sources
                .get(id)?
                .filter(|source| source.decompiled_uri.is_some())
            && let Some(symbol) = source.decompiled_definition(location.position)
            && (workspace.decompiled_uses.len() < DECOMPILED_USE_LIMIT
                || workspace.decompiled_uses.contains_key(&symbol.id))
        {
            workspace.decompiled_uses.insert(
                symbol.id,
                DecompiledUse {
                    path: doc.path().into(),
                    position,
                    destination: location.position,
                },
            );
        }
        let context = if repository_only {
            workspace.repository_context()?
        } else {
            workspace.context(snapshot.id().as_str())?
        };
        Ok(RepositoryAnswer {
            definitions: Answer {
                locations,
                outside,
                context,
            },
            dependencies,
        })
    }
    fn checked_repository_context(
        &self,
        snapshot: &Snapshot,
        verify_reuse: Option<bool>,
        require_open: bool,
    ) -> Option<String> {
        if let Some(permission) = self.profile.csharp_project_loading() {
            permission.require_allowed().ok()?;
        }
        let mut state = self.state.lock().ok()?;
        let checks_mirror = state.imported || self.profile.checks_mirror_source();
        let configuration = self
            .inputs(snapshot, state.imported)
            .ok()?
            .digest()
            .to_owned();
        let workspace = state.workspace.as_mut()?;
        if workspace.configuration != configuration
            || (require_open && !workspace.client.is_open())
            || !workspace.manifests_unchanged()
        {
            return None;
        }
        let documents = || {
            snapshot
                .documents()
                .iter()
                .filter(|doc| self.profile.includes_document(doc))
        };
        let different_mirror_capture = workspace.mirrored_snapshot != *snapshot.id();
        if different_mirror_capture
            && workspace.mirrored_source
                != Some(definitions::repository_source_fingerprint(documents()))
        {
            return None;
        }
        if checks_mirror
            && verify_reuse
                .is_some_and(|previous_capture| previous_capture || different_mirror_capture)
        {
            let mut reader = DirectoryInput::open(workspace.mirror.as_path()).ok()?;
            for doc in documents() {
                verify_mirror_source(&mut reader, doc).ok()?;
            }
        }
        workspace.repository_context().ok()
    }

    fn repository_lookup(
        &self,
        snapshot: &Arc<Snapshot>,
        path: &str,
        byte: usize,
        kind: LookupKind<'_>,
    ) -> Result<RepositoryAnswer, String> {
        let doc = snapshot
            .file_by_path(path)
            .ok_or("Repository source is unavailable")?;
        let text = self.lookup_source(doc, false)?;
        self.lookup(snapshot.clone(), doc, &text, byte, None, kind)
    }
}
impl Provider for ProjectServer {
    fn matrix_configuration(&self) -> String {
        self.imported_configuration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map_or_else(
                || "standalone".into(),
                |configuration| format!("imported:{configuration}"),
            )
    }

    fn repository_provider(&self, document: &Document) -> Option<&dyn Provider> {
        self.profile.includes_document(document).then_some(self)
    }

    fn repository_context(&self, snapshot: &Snapshot) -> Option<String> {
        self.checked_repository_context(snapshot, None, true)
    }

    fn reuses_repository_context_across_captures(&self) -> bool {
        self.profile.reuses_repository_context_across_captures()
    }

    fn verify_repository_reuse(
        &self,
        snapshot: &Snapshot,
        previous_capture: bool,
    ) -> Option<String> {
        self.checked_repository_context(snapshot, Some(previous_capture), true)
    }

    fn repository_definition(
        &self,
        snapshot: Arc<Snapshot>,
        path: &str,
        byte: usize,
    ) -> Result<RepositoryAnswer, String> {
        self.repository_definition_with_progress(snapshot, path, byte, &|_| {})
    }

    fn repository_definition_with_progress(
        &self,
        snapshot: Arc<Snapshot>,
        path: &str,
        byte: usize,
        report: &dyn Fn(RepositoryPhase),
    ) -> Result<RepositoryAnswer, String> {
        self.repository_lookup(
            &snapshot,
            path,
            byte,
            LookupKind::RepositoryDefinition { report, scan: None },
        )
    }

    fn prepare_repository_scan(
        &self,
        snapshot: Arc<Snapshot>,
    ) -> Result<Option<Box<dyn definitions::RepositoryScan + '_>>, String> {
        Ok(Some(Box::new(RepositoryScan {
            provider: self,
            snapshot,
            configuration: OnceCell::new(),
        })))
    }

    fn supports_java_project_import(&self) -> bool {
        self.profile.accepts("java")
    }

    fn java_project_kind(&self, snapshot: &Snapshot) -> Option<&'static str> {
        self.profile.java_project_kind(snapshot)
    }

    fn import_java_project(
        &self,
        snapshot: Arc<Snapshot>,
        current: &dyn Fn() -> Option<Arc<Snapshot>>,
    ) -> Result<(), String> {
        let _import = self
            .import_gate
            .try_lock()
            .map_err(|_| "A Java project import is already running")?;
        let inputs = self.profile.imported_inputs(&self.root, &snapshot)?;
        let mut workspace = self.workspace(&snapshot, inputs)?;
        workspace.client.wait_ready_for(Duration::from_secs(120))?;
        self.profile
            .verify_import(&mut workspace.client, workspace.mirror.as_path(), &snapshot)?;
        let mut source =
            DirectoryInput::open(workspace.mirror.as_path()).map_err(|e| e.to_string())?;
        for doc in snapshot
            .documents()
            .iter()
            .filter(|doc| self.profile.includes_document(doc))
        {
            verify_mirror_source(&mut source, doc)?;
        }
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let current =
            current().ok_or("Source capture is unavailable; retry Java project import")?;
        if self.profile.imported_inputs(&self.root, &current)?.digest() != workspace.configuration {
            return Err(
                "Java build configuration changed during import; import the project again".into(),
            );
        }
        state.imported = true;
        let configuration = workspace.configuration.clone();
        state.workspace = Some(workspace);
        *self
            .imported_configuration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(configuration);
        Ok(())
    }

    fn dependencies(&self) -> Option<&Catalog> {
        Some(&self.sources)
    }
    fn resolve(&self, snapshot: Arc<Snapshot>, call: &CallLookup) -> Result<Answer, String> {
        let external = if snapshot.file(&call.invocation.source.file).is_none() {
            self.sources
                .sources()?
                .into_iter()
                .find(|source| source.index.call(&call.invocation.id).is_some())
        } else {
            None
        };
        let doc = external
            .as_ref()
            .map(|source| source.doc())
            .or_else(|| {
                snapshot
                    .file(&call.invocation.source.file)
                    .map(AsRef::as_ref)
            })
            .ok_or("Captured caller is unavailable")?;
        if doc.version().as_str() != call.invocation.source.version {
            return Err("Captured caller version differs".into());
        }
        let span = call
            .identifier
            .as_ref()
            .ok_or("Captured call identifier is unavailable")?;
        let text = self.lookup_source(doc, external.is_some())?;
        if text.get(span.clone()) != call.invocation.name.as_deref() {
            return Err("Captured call identifier differs".into());
        }
        self.lookup(
            snapshot.clone(),
            doc,
            &text,
            span.start,
            external.as_deref(),
            LookupKind::Definition,
        )
        .map(|answer| answer.definitions)
    }
    fn references(
        &self,
        snapshot: Arc<Snapshot>,
        symbol: &Symbol,
        identifier: usize,
    ) -> Result<Answer, String> {
        let external = symbol
            .origin
            .as_ref()
            .map(|origin| self.sources.get(&origin.capture))
            .transpose()?
            .flatten();
        let doc = external
            .as_ref()
            .map(|source| source.doc())
            .or_else(|| snapshot.file(&symbol.source.file).map(AsRef::as_ref))
            .ok_or("Reference target is unavailable")?;
        if doc.version().as_str() != symbol.source.version {
            return Err("Reference target version differs".into());
        }
        let name = doc
            .analyses()
            .iter()
            .filter(|analysis| analysis.context.id.as_str() == symbol.source.context)
            .flat_map(|analysis| &analysis.facts)
            .find(|fact| {
                fact.kind == symbol.kind
                    && fact
                        .name_span
                        .as_ref()
                        .is_some_and(|span| span.start == identifier)
            })
            .map(|fact| fact.name.as_str())
            .ok_or("Reference declaration is unavailable")?;
        let text = self.lookup_source(doc, external.is_some())?;
        if !name.starts_with(&symbol.name)
            || text.get(identifier..identifier.saturating_add(name.len())) != Some(name)
        {
            return Err("Reference target identifier differs".into());
        }
        let offset = definitions::reference_offset(language(doc), name);
        self.lookup(
            snapshot.clone(),
            doc,
            &text,
            identifier + offset,
            external.as_deref(),
            LookupKind::References,
        )
        .map(|answer| answer.definitions)
    }
}
impl Workspace {
    fn repository_context(&self) -> Result<String, String> {
        let source = self
            .mirrored_source
            .ok_or("Semantic mirror is incomplete")?;
        self.context(source.to_hex().as_str())
    }

    fn context(&self, source: &str) -> Result<String, String> {
        let mut hash = blake3::Hasher::new();
        hash.update(include_bytes!("project.rs"));
        hash.update(include_bytes!("inputs.rs"));
        hash.update(include_bytes!("../lsp.rs"));
        for value in [
            source,
            &self.configuration,
            &self.client.version,
            self.mirror
                .to_str()
                .ok_or("Semantic directory is not UTF-8")?,
        ] {
            hash.update(value.as_bytes());
        }
        for path in &self.external {
            let path = path.to_string_lossy();
            if let Some(version) = self.files.get(path.as_ref()) {
                hash.update(path.as_bytes());
                hash.update(version.as_bytes());
            }
        }
        for (root, manifest) in &self.reached_manifests {
            hash.update(root.as_os_str().as_encoded_bytes());
            hash.update(manifest.as_str().as_bytes());
        }
        Ok(hash.finalize().to_hex().to_string())
    }

    fn manifests_unchanged(&self) -> bool {
        self.reached_manifests
            .iter()
            .chain(&self.matrix_manifests)
            .all(|(root, expected)| manifest_id(root).ok().as_ref() == Some(expected))
    }

    fn remember_manifest(&mut self, input: &Input) -> Result<(), String> {
        if let Some(package) = &input.installation {
            let expected = self
                .reached_manifests
                .entry(input.root.clone())
                .or_insert_with(|| package.manifest.clone());
            if *expected != package.manifest {
                return Err(
                    "Installed package manifest changed during semantic lookup; retry navigation"
                        .into(),
                );
            }
        }
        Ok(())
    }

    fn dependency_path(&self, capture: &Capture) -> Result<PathBuf, String> {
        if let Some(package) = &capture.input.installation
            && manifest_id(&capture.input.root).ok().as_ref() != Some(&package.manifest)
        {
            return Err("Installed package manifest changed; reopen it from its caller".into());
        }
        let file = capture
            .path()
            .ok_or("Dependency source needs a local file")?;
        let Some(relative) = &capture.input.mirror_path else {
            return Ok(file);
        };
        let path = self.mirror.as_path().join(relative);
        if fs::canonicalize(&path).ok().as_ref() != Some(&file) {
            return Err("Dependency resolution path changed; reopen it from its caller".into());
        }
        Ok(path)
    }

    fn open_dependency(
        &mut self,
        path: &Path,
        capture: &Capture,
        profile: &dyn Profile,
    ) -> Result<bool, String> {
        self.remember_manifest(&capture.input)?;
        self.external.insert(path.to_owned());
        self.open(
            path,
            profile.document_language(path, &capture.input.language),
            &source(capture.doc())?,
        )
    }

    fn prune_external(&mut self, retained: &BTreeSet<PathBuf>) -> Result<(), String> {
        let removed = self
            .external
            .difference(retained)
            .cloned()
            .collect::<Vec<_>>();
        for path in removed {
            self.client.notify(
                "textDocument/didClose",
                json!({"textDocument":{"uri":crate::lsp::uri(&path)?}}),
            )?;
            self.opened.remove(&path);
            self.external.remove(&path);
            self.files.remove(&path.to_string_lossy().to_string());
        }
        Ok(())
    }
    fn open(&mut self, path: &Path, language: &str, text: &str) -> Result<bool, String> {
        if self.client.document_sync == DocumentSync::Disk {
            return Ok(false);
        }
        // Versioned text, rather than didOpen count, decides whether an external capture changed.
        let version = blake3::hash(text.as_bytes()).to_hex().to_string();
        let key = path.to_string_lossy().to_string();
        if self.files.get(&key).is_some_and(|old| old == &version) {
            return Ok(false);
        }
        self.next = self
            .next
            .checked_add(1)
            .ok_or("Semantic document versions exhausted")?;
        let uri = crate::lsp::uri(path)?;
        // Reopen full captures when the server requires ranged incremental edits.
        let reopen = self.client.document_sync == DocumentSync::ReopenWithSymbols
            && self.opened.contains(path);
        if reopen {
            self.client
                .notify("textDocument/didClose", json!({"textDocument":{"uri":uri}}))?;
        }
        if self.opened.insert(path.into()) || reopen {
            self.client.notify("textDocument/didOpen",json!({"textDocument":{"uri":uri,"languageId":language,"version":self.next,"text":text}}))?;
        } else {
            self.client.notify("textDocument/didChange",json!({"textDocument":{"uri":uri,"version":self.next},"contentChanges":[{"text":text}]}))?;
        }
        self.client.wait_document(path, self.next)?;
        self.files.insert(key, version);
        Ok(true)
    }
    fn sync(
        &mut self,
        snapshot: &Snapshot,
        profile: &dyn Profile,
        imported: bool,
    ) -> Result<(), String> {
        // Imported sessions can remain active after a partial reconciliation.
        if self.client.document_sync == DocumentSync::Disk
            || (!imported
                && self.mirrored_snapshot == *snapshot.id()
                && self.mirrored_source.is_some())
        {
            return Ok(());
        }
        self.mirrored_source = None;
        #[cfg(test)]
        {
            self.reconciliations += 1;
        }
        let docs = snapshot
            .documents()
            .iter()
            .filter(|doc| profile.includes_document(doc))
            .collect::<Vec<_>>();
        let fingerprint = definitions::repository_source_fingerprint(docs.iter().copied());
        let current = docs.iter().map(|doc| doc.path()).collect::<BTreeSet<_>>();
        let deleted = self
            .files
            .keys()
            .filter(|path| !Path::new(path).is_absolute() && !current.contains(path.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        for path in deleted {
            let absolute = self.mirror.as_path().join(&path);
            fs::remove_file(&absolute).map_err(|e| e.to_string())?;
            if self.opened.remove(&absolute) {
                self.client.notify(
                    "textDocument/didClose",
                    json!({"textDocument":{"uri":crate::lsp::uri(&absolute)?}}),
                )?;
            }
            self.client.notify(
                "workspace/didChangeWatchedFiles",
                json!({"changes":[{"uri":crate::lsp::uri(&absolute)?,"type":3}]}),
            )?;
            self.files.remove(&path);
            self.files.remove(&absolute.to_string_lossy().to_string());
        }
        let mut total = 0;
        for doc in docs {
            total += doc.captured().len();
            if total > WORKSPACE_BYTES {
                return Err("Captured workspace exceeds semantic allowance".into());
            }
            if self
                .files
                .get(doc.path())
                .is_some_and(|version| version == doc.version().as_str())
            {
                continue;
            }
            let text = source(doc)?;
            write(self.mirror.as_path(), doc.path(), text.as_bytes())?;
            let absolute = self.mirror.as_path().join(doc.path());
            self.client.notify("workspace/didChangeWatchedFiles",json!({"changes":[{"uri":crate::lsp::uri(&absolute)?,"type":if self.files.contains_key(doc.path()){2}else{1}}]}))?;
            self.open(
                &absolute,
                profile
                    .document_language(&absolute, language(doc).ok_or("Source language missing")?),
                &text,
            )?;
            self.files
                .insert(doc.path().into(), doc.version().as_str().into());
        }
        self.mirrored_snapshot.clone_from(snapshot.id());
        self.mirrored_source = Some(fingerprint);
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn empty_snapshot() -> &'static Snapshot {
    use std::sync::OnceLock;
    use vizzi_core::model::{CapturePolicyId, WorkspaceId};
    static SNAPSHOT: OnceLock<Snapshot> = OnceLock::new();
    SNAPSHOT.get_or_init(|| {
        Snapshot::new(
            WorkspaceId::derive(&[b"project-input-test"]),
            vec![],
            CapturePolicyId::derive(&[b"fixture"]),
        )
        .unwrap()
    })
}

#[cfg(all(test, unix))]
mod mirror_tests {
    use super::*;
    use crate::{
        cache::Cache,
        engine::Engine,
        language_servers::inputs::InputFiles,
        lsp::{Readiness, Setup},
        source::Directory,
    };

    #[derive(Default)]
    struct TypeScriptFixture {
        server_path: Option<std::ffi::OsString>,
    }

    struct JavaFixture;

    impl Profile for JavaFixture {
        fn languages(&self) -> &'static [&'static str] {
            &["java"]
        }

        fn inputs<'a>(&'a self, _: &'a Path, _: &'a Snapshot) -> Result<Inputs<'a>, String> {
            Ok(InputFiles::default().freeze("java-fixture", &[], |_| {
                Ok(Setup {
                    arguments: vec![],
                    initialization: json!({}),
                    configuration: json!({}),
                    readiness: Readiness::Immediate,
                    document_sync: DocumentSync::Ordered,
                    environment: vec![],
                })
            }))
        }

        fn imported_inputs<'a>(
            &'a self,
            root: &'a Path,
            snapshot: &'a Snapshot,
        ) -> Result<Inputs<'a>, String> {
            self.inputs(root, snapshot)
        }

        fn verify_import(&self, _: &mut Client, _: &Path, _: &Snapshot) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn importing_java_changes_the_matrix_configuration_in_the_same_host() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        fs::write(root.path().join("App.java"), "class App {}").unwrap();
        let engine = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(cache.path().join("analysis")),
            1,
        )
        .unwrap();
        let snapshot = engine.refresh(None, &|| false).unwrap().unwrap().snapshot;
        let mut servers = super::super::Servers::new(
            root.path().into(),
            cache.path().into(),
            super::super::Configuration::default(),
        )
        .unwrap();
        let launcher = crate::lsp::mirror_test_peer(cache.path());
        servers.add_project(
            root.path().into(),
            cache.path().join("java"),
            launcher,
            JavaFixture,
        );
        let standalone = servers.matrix_configuration();
        servers
            .import_java_project(snapshot.clone(), &|| Some(snapshot.clone()))
            .unwrap();
        assert_ne!(servers.matrix_configuration(), standalone);
    }

    fn publish_fixture(engine: &Engine, app: &crate::application::Application) -> Arc<Snapshot> {
        let previous = app.snapshot();
        let refresh = engine
            .refresh(previous.as_deref(), &|| false)
            .unwrap()
            .unwrap();
        app.publish(app.request(), refresh);
        app.snapshot().unwrap()
    }

    async fn scan_fixture(
        app: Arc<crate::application::Application>,
        provider: Arc<dyn Provider>,
    ) -> serde_json::Value {
        use axum::{Extension, body::Body, http::Request};
        use http_body_util::BodyExt;
        use tower::ServiceExt;

        let snapshot = app.snapshot().unwrap();
        let response = crate::server::router(app)
            .layer(Extension(provider))
            .oneshot(
                Request::get(format!(
                    "/api/dependency-matrix?snapshot={}&stream=true&resume=true",
                    snapshot.id().as_str()
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let end = std::str::from_utf8(&bytes).unwrap().lines().last().unwrap();
        serde_json::from_str(end).unwrap()
    }

    #[tokio::test]
    async fn prepared_scans_reject_changed_live_project_inputs() {
        use super::super::{Configuration, Servers};

        for extension in ["ts", "cpp"] {
            let root = tempfile::tempdir().unwrap();
            let cache = tempfile::tempdir().unwrap();
            let executable = crate::lsp::mirror_test_peer(cache.path());
            let path = json!(root.path());
            let (caller, target, change, configuration) = if extension == "ts" {
                (
                    "import './helper.ts';",
                    "export function target() {}",
                    format!("(Path({path}) / 'node_modules').mkdir(exist_ok=True)"),
                    Configuration {
                        typescript_server: Some(executable.clone()),
                        ..Configuration::default()
                    },
                )
            } else {
                fs::write(root.path().join("compile_flags.txt"), "-std=c++20\n").unwrap();
                (
                    "int run() { return target(); }",
                    "int target() { return 1; }",
                    format!("(Path({path}) / 'compile_flags.txt').write_text('-std=c++23\\n')"),
                    Configuration {
                        clangd: Some(executable.clone()),
                        ..Configuration::default()
                    },
                )
            };
            for (stem, text) in [("app", caller), ("helper", target)] {
                fs::write(root.path().join(format!("{stem}.{extension}")), text).unwrap();
            }
            let peer = fs::read_to_string(&executable)
                .unwrap()
                .replace(
                    "opened.add(message['params']['textDocument']['uri'])",
                    "doc = message['params']['textDocument']\n        opened.add(doc['uri'])\n        send({'method': 'textDocument/publishDiagnostics', 'params': {'uri': doc['uri'], 'version': doc['version'], 'diagnostics': []}})",
                )
                .replace(
                    "target = Path.cwd() / ('helper' + Path(caller).suffix)",
                    &format!("{change}\n        target = Path.cwd() / ('helper' + Path(caller).suffix)"),
                );
            fs::write(&executable, peer).unwrap();
            let engine = Engine::new(
                Directory::open(root.path()).unwrap(),
                Cache::new(cache.path().join("index")),
                1,
            )
            .unwrap();
            let app = Arc::new(crate::application::Application::new("matrix".into()).unwrap());
            publish_fixture(&engine, &app);
            let provider = Arc::new(
                Servers::new(
                    root.path().into(),
                    cache.path().join("semantic"),
                    configuration,
                )
                .unwrap(),
            );

            let stale = scan_fixture(app.clone(), provider.clone()).await;
            assert_eq!(stale["status"], 409, "{extension}: {stale}");

            let refreshed = scan_fixture(app, provider).await;
            assert_eq!(
                refreshed["matrix"]["semantic_errors"],
                json!({}),
                "{refreshed}"
            );
            assert_eq!(
                refreshed["matrix"]["cells"][0]["evidence"][0]["target"],
                format!("helper.{extension}"),
            );
        }
    }

    fn lookup_failure_fixture(
        scenario: &str,
        root: &Path,
        cache: &Path,
    ) -> (Arc<crate::application::Application>, Arc<dyn Provider>) {
        use super::super::{Configuration, Servers};

        for (path, text) in [
            (
                "app/main.ts",
                "import '../helper.ts';\nimport 'widget';\nimport '../other.ts';\n",
            ),
            ("helper.ts", "export const target = 1;"),
            ("other.ts", "export const target = 2;"),
            ("cpp/app.cpp", "int run() { return target(); }"),
            ("cpp/helper.cpp", "int target() { return 1; }"),
            ("compile_flags.txt", "-std=c++20\n"),
            (
                "node_modules/widget/package.json",
                r#"{"name":"widget","version":"1.0.0","types":"index.d.ts"}"#,
            ),
            (
                "node_modules/widget/index.d.ts",
                "export const target: number;",
            ),
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let executable = crate::lsp::mirror_test_peer(cache);
        let script = fs::read_to_string(&executable)
            .unwrap()
            .replace("opened.add(message['params']['textDocument']['uri'])", r#"doc = message['params']['textDocument']
        opened.add(doc['uri'])
        send({'method': 'textDocument/publishDiagnostics', 'params': {'uri': doc['uri'], 'version': doc['version'], 'diagnostics': []}})"#)
            .replace("target = Path.cwd() / ('helper' + Path(caller).suffix)", &format!(r#"root = Path({})
        staging = Path(__file__).parent / 'staged-packages'
        scenario = '{}'
        if caller.endswith('.ts'):
            line = message['params']['position']['line']
            if line == 1 and scenario == 'error':
                send({{'id': message['id'], 'error': {{'code': -32603, 'message': 'fixture lookup failure'}}}})
                continue
            if line == 1 and scenario == 'exit':
                sys.exit(0)
            if line == 1 and not (Path(__file__).parent / 'stable').exists():
                (root / 'node_modules').rename(staging)
            target = Path.cwd() / ['helper.ts', 'node_modules/widget/index.d.ts', 'other.ts'][line]
            if not target.exists():
                send({{'id': message['id'], 'result': None}})
                continue
        else:
            if scenario != 'persistent' and staging.exists():
                staging.rename(root / 'node_modules')
            target = Path.cwd() / 'cpp/helper.cpp'"#, json!(root), scenario));
        fs::write(&executable, script).unwrap();
        let engine = Engine::new(
            Directory::open(root).unwrap(),
            Cache::new(cache.join("index")),
            1,
        )
        .unwrap();
        let app = Arc::new(crate::application::Application::new("matrix".into()).unwrap());
        publish_fixture(&engine, &app);
        let provider = Arc::new(
            Servers::new(
                root.into(),
                cache.join("semantic"),
                Configuration {
                    typescript_server: Some(executable.clone()),
                    clangd: Some(executable),
                    ..Configuration::default()
                },
            )
            .unwrap(),
        );
        (app, provider)
    }

    #[tokio::test]
    async fn prepared_typescript_scans_reject_live_installation_changes_and_retry_cleanly() {
        for scenario in ["transient", "persistent"] {
            let root = tempfile::tempdir().unwrap();
            let cache = tempfile::tempdir().unwrap();
            let (app, provider) = lookup_failure_fixture(scenario, root.path(), cache.path());
            let changed = scan_fixture(app.clone(), provider.clone()).await;
            assert_eq!(changed["status"], 409, "{scenario}: {changed}");
            let staging = cache.path().join("staged-packages");
            if scenario == "transient" {
                assert!(root.path().join("node_modules").is_dir());
            } else {
                fs::rename(staging, root.path().join("node_modules")).unwrap();
            }
            fs::write(cache.path().join("stable"), "").unwrap();
            let retry = scan_fixture(app, provider).await;
            assert_eq!(retry["matrix"]["semantic_errors"], json!({}), "{retry}");
            assert_eq!(
                retry["matrix"]["external_columns"][0]["label"], "widget",
                "{retry}"
            );
        }
    }

    #[tokio::test]
    async fn prepared_scans_keep_other_languages_after_a_provider_error() {
        for scenario in ["error", "exit"] {
            let root = tempfile::tempdir().unwrap();
            let cache = tempfile::tempdir().unwrap();
            let (app, provider) = lookup_failure_fixture(scenario, root.path(), cache.path());
            let result = scan_fixture(app, provider).await;
            let matrix = &result["matrix"];
            assert!(
                matrix["semantic_errors"]["typescript"].is_string(),
                "{scenario}: {result}"
            );
            assert_eq!(matrix["coverage"]["typescript"]["deferred"], 1, "{result}");
            let evidence = matrix["cells"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|cell| cell["evidence"].as_array().unwrap());
            let matched: BTreeSet<_> = evidence
                .filter(|entry| entry["semantic_context"].is_string())
                .filter_map(|entry| entry["target"].as_str())
                .collect();
            assert_eq!(matched, BTreeSet::from(["cpp/helper.cpp", "helper.ts"]));
        }
    }

    #[tokio::test]
    async fn imported_java_reuse_checks_the_mirror_after_another_lookup_syncs_it() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let caller = "class App { void run() { target(); } }";
        let other = "class Other { void target() {} }";
        for (path, text) in [
            ("App.java", caller),
            ("helper.java", "class Helper { void target() {} }"),
            ("Other.java", other),
        ] {
            fs::write(root.path().join(path), text).unwrap();
        }
        let engine = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(cache.path().join("index")),
            1,
        )
        .unwrap();
        let app = Arc::new(crate::application::Application::new("matrix".into()).unwrap());
        let executable = crate::lsp::mirror_test_peer(cache.path());
        let script = fs::read_to_string(&executable).unwrap().replace(
            "target = Path.cwd() / ('helper' + Path(caller).suffix)",
            "target = Path.cwd() / ('Other.java' if caller.endswith('/Other.java') else 'helper.java')",
        );
        fs::write(&executable, script).unwrap();
        let provider = Arc::new(ProjectServer::new(
            root.path().into(),
            cache.path().join("semantic"),
            executable,
            JavaFixture,
            Arc::new(Catalog::new(cache.path().join("dependencies.json"))),
        ));
        let first = publish_fixture(&engine, &app);
        provider
            .import_java_project(first.clone(), &|| Some(first.clone()))
            .unwrap();
        let initial = scan_fixture(app.clone(), provider.clone()).await;
        assert_eq!(
            initial["matrix"]["cells"][0]["evidence"][0]["target"],
            "helper.java"
        );

        let mirrored_target = provider
            .state
            .lock()
            .unwrap()
            .workspace
            .as_ref()
            .unwrap()
            .mirror
            .join("helper.java");
        fs::write(mirrored_target, "class Helper { void replacement() {} }").unwrap();
        fs::write(root.path().join("README.md"), "# Updated\n").unwrap();
        let second = publish_fixture(&engine, &app);
        assert_ne!(first.id(), second.id());
        let unrelated = provider
            .repository_definition(second, "Other.java", other.find("target").unwrap())
            .unwrap();
        assert_eq!(unrelated.definitions.locations[0].path, "Other.java");
        let result = scan_fixture(app, provider).await;
        assert_eq!(result["status"], 409, "{result}");
    }

    #[tokio::test]
    async fn clangd_rechecks_c_and_cpp_calls_after_an_external_header_changes() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let includes = tempfile::tempdir().unwrap();
        let header = includes.path().join("binding.h");
        fs::write(&header, "#define target helper\n").unwrap();
        fs::write(
            root.path().join("compile_flags.txt"),
            format!("-I{}\n", includes.path().display()),
        )
        .unwrap();
        for extension in ["c", "cpp"] {
            for (stem, source) in [
                (
                    "app",
                    "#include <binding.h>\nint run(void) { return target(); }",
                ),
                ("helper", "int target(void) { return 1; }"),
                ("replacement", "int target(void) { return 2; }"),
            ] {
                fs::write(root.path().join(format!("{stem}.{extension}")), source).unwrap();
            }
        }
        let executable = crate::lsp::mirror_test_peer(cache.path());
        let script = fs::read_to_string(&executable).unwrap()
            .replace("opened.add(message['params']['textDocument']['uri'])", r#"doc = message['params']['textDocument']
        opened.add(doc['uri'])
        send({'method': 'textDocument/publishDiagnostics', 'params': {'uri': doc['uri'], 'version': doc['version'], 'diagnostics': []}})"#)
            .replace("target = Path.cwd() / ('helper' + Path(caller).suffix)", r#"flags = Path('compile_flags.txt').read_text().splitlines()
        includes = Path(next(flag[2:] for flag in flags if flag.startswith('-I')))
        name = (includes / 'binding.h').read_text().split()[-1]
        target = Path.cwd() / (name + Path(caller).suffix)"#);
        fs::write(&executable, script).unwrap();
        let engine = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(cache.path().join("index")),
            1,
        )
        .unwrap();
        let app = Arc::new(crate::application::Application::new("matrix".into()).unwrap());
        let provider = Arc::new(ProjectServer::new(
            root.path().into(),
            cache.path().join("semantic"),
            executable,
            super::super::c_family::Clangd { database: None },
            Arc::new(Catalog::new(cache.path().join("dependencies.json"))),
        ));
        let original = publish_fixture(&engine, &app);
        let first = scan_fixture(app.clone(), provider.clone()).await;
        let targets = |result: &serde_json::Value| {
            assert_eq!(result["matrix"]["semantic_errors"], json!({}), "{result}");
            result["matrix"]["cells"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|cell| cell["evidence"].as_array().unwrap())
                .map(|evidence| evidence["target"].as_str().unwrap().to_owned())
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(
            targets(&first),
            BTreeSet::from(["helper.c".into(), "helper.cpp".into()])
        );

        fs::write(&header, "#define target replacement\n").unwrap();
        fs::write(root.path().join("README.md"), "# Updated\n").unwrap();
        let updated = publish_fixture(&engine, &app);
        assert_ne!(updated.id(), original.id());
        let second = scan_fixture(app, provider).await;
        assert_eq!(second["matrix"]["lookup_counts"]["reused"], 0);
        assert_eq!(
            targets(&second),
            BTreeSet::from(["replacement.c".into(), "replacement.cpp".into()])
        );
    }

    impl Profile for TypeScriptFixture {
        fn languages(&self) -> &'static [&'static str] {
            &["typescript"]
        }

        fn inputs<'a>(&'a self, _: &'a Path, _: &'a Snapshot) -> Result<Inputs<'a>, String> {
            Ok(InputFiles::default().freeze("mirror-fixture", &[], |_| {
                Ok(Setup {
                    arguments: vec![],
                    initialization: json!({}),
                    configuration: json!({}),
                    readiness: Readiness::Immediate,
                    document_sync: DocumentSync::Ordered,
                    environment: self
                        .server_path
                        .iter()
                        .map(|path| ("PATH".into(), Some(path.clone())))
                        .collect(),
                })
            }))
        }
    }

    #[test]
    fn a_bare_server_name_uses_the_launch_environment_path() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        fs::write(root.path().join("app.ts"), "import './helper';\n").unwrap();
        fs::write(root.path().join("helper.ts"), "export const target = 1;\n").unwrap();
        let executable = crate::lsp::mirror_test_peer(cache.path());
        let first = cache.path().join("first");
        let second = cache.path().join("second");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        for (directory, permissions) in [(&first, 0o010), (&second, 0o700)] {
            let path = directory.join("sh");
            fs::copy(&executable, &path).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(permissions)).unwrap();
        }
        let inherited = std::env::var_os("PATH").unwrap();
        let path = std::env::join_paths(
            [first, second]
                .into_iter()
                .chain(std::env::split_paths(&inherited)),
        )
        .unwrap();
        let engine = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(cache.path().join("analysis")),
            1,
        )
        .unwrap();
        let snapshot = engine.refresh(None, &|| false).unwrap().unwrap().snapshot;
        let provider = ProjectServer::new(
            root.path().into(),
            cache.path().join("semantic"),
            "sh".into(),
            TypeScriptFixture {
                server_path: Some(path),
            },
            Arc::new(Catalog::new(cache.path().join("dependencies.json"))),
        );
        let answer = provider
            .repository_definition(snapshot, "app.ts", 9)
            .unwrap();
        assert_eq!(answer.definitions.locations[0].path, "helper.ts");
    }

    #[tokio::test]
    async fn matrix_rechecks_definitions_when_a_launcher_backend_changes() {
        use axum::{Extension, body::Body, http::Request};
        use http_body_util::BodyExt;
        use tower::ServiceExt;

        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        use std::os::unix::fs::PermissionsExt;

        let backend = crate::lsp::mirror_test_peer(cache.path());
        let executable = cache.path().join("tsc");
        fs::write(
            &executable,
            r#"#!/bin/sh
exec "$(dirname "$0")/mirror-peer" "$@"
"#,
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let app_path = root.path().join("app.ts");
        fs::write(&app_path, "import './helper.ts';\n").unwrap();
        fs::write(root.path().join("helper.ts"), "export const target = 1;\n").unwrap();
        fs::write(root.path().join("other.ts"), "export const target = 2;\n").unwrap();

        let fetch = || {
            let root = root.path();
            let cache = cache.path();
            let executable = &executable;
            async move {
                let engine = Engine::new(
                    Directory::open(root).unwrap(),
                    Cache::new(cache.join("index")),
                    1,
                )
                .unwrap();
                let app = Arc::new(crate::application::Application::new("matrix".into()).unwrap());
                app.set_matrix_cache_file(cache.join("matrix.json"))
                    .unwrap();
                app.publish(
                    app.request(),
                    engine.refresh(None, &|| false).unwrap().unwrap(),
                );
                let snapshot = app.snapshot().unwrap().id().clone();
                let provider: Arc<dyn Provider> = Arc::new(
                    crate::language_servers::Servers::new(
                        root.into(),
                        cache.join("semantic"),
                        crate::language_servers::Configuration {
                            typescript_server: Some(executable.clone()),
                            ..Default::default()
                        },
                    )
                    .unwrap(),
                );
                let request = Request::get(format!(
                    "/api/dependency-matrix?snapshot={}&stream=true",
                    snapshot.as_str()
                ))
                .body(Body::empty())
                .unwrap();
                let response = crate::server::router(app)
                    .layer(Extension(provider))
                    .oneshot(request)
                    .await
                    .unwrap();
                let bytes = response.into_body().collect().await.unwrap().to_bytes();
                let last = std::str::from_utf8(&bytes).unwrap().lines().last().unwrap();
                let response: serde_json::Value = serde_json::from_str(last).unwrap();
                assert!(response.get("matrix").is_some(), "{response}");
                response["matrix"].clone()
            }
        };

        let first = fetch().await;
        assert_eq!(first["lookup_counts"]["reused"], 0);
        assert_eq!(first["cells"][0]["evidence"][0]["target"], "helper.ts");

        let source = fs::read_to_string(&backend)
            .unwrap()
            .replace("'helper'", "'other'");
        fs::write(&backend, source).unwrap();
        let reopened = fetch().await;
        assert_eq!(reopened["lookup_counts"]["reused"], 0);
        assert_eq!(reopened["cells"][0]["evidence"][0]["target"], "other.ts");
    }

    #[test]
    fn project_mirror_reuses_an_applied_capture_and_syncs_a_saved_edit() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        fs::write(root.path().join("app.ts"), "import './helper';\n").unwrap();
        fs::write(root.path().join("helper.ts"), "export const target = 1;\n").unwrap();
        let engine = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(cache.path().join("index")),
            1,
        )
        .unwrap();
        let provider = ProjectServer::new(
            root.path().into(),
            cache.path().join("semantic"),
            crate::lsp::mirror_test_peer(cache.path()),
            TypeScriptFixture::default(),
            Arc::new(Catalog::new(cache.path().join("dependencies.json"))),
        );
        let capture = |previous| {
            engine
                .refresh(previous, &|| false)
                .unwrap()
                .unwrap()
                .snapshot
        };
        let first = capture(None);
        let stages = std::cell::RefCell::new(Vec::new());
        let definition = |snapshot| {
            provider
                .repository_definition_with_progress(snapshot, "app.ts", 9, &|phase| {
                    stages.borrow_mut().push(match phase {
                        definitions::RepositoryPhase::Starting => "starting",
                        definitions::RepositoryPhase::Waiting => "waiting",
                    });
                })
                .unwrap()
                .definitions
                .locations[0]
                .position
                .line
        };
        let reconciliations = || {
            provider
                .state
                .lock()
                .unwrap()
                .workspace
                .as_ref()
                .unwrap()
                .reconciliations
        };
        assert_eq!(definition(first.clone()), 0);
        assert_eq!(stages.take(), ["starting", "waiting"]);
        assert_eq!(definition(first.clone()), 0);
        assert_eq!(stages.take(), ["waiting"]);
        assert_eq!(reconciliations(), 0);

        fs::write(
            root.path().join("helper.ts"),
            "\nexport const target = 1;\n",
        )
        .unwrap();
        assert_eq!(definition(capture(Some(&first))), 1);
        assert_eq!(reconciliations(), 1);
        assert_eq!(definition(first), 0);
        assert_eq!(reconciliations(), 2);
    }
}
