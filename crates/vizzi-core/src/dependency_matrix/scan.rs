use super::{
    CoverageReason, DEFAULT_SEMANTIC_POSITIONS, MAX_REFERENCES, admit_source, cargo,
    references::{Rules, WrittenReferences},
    semantic::FileSites,
};
use crate::model::{ContentId, Document, DocumentVersion, Snapshot};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    ops::ControlFlow,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use tree_sitter::{Language, ParseOptions, ParseState, Parser, Tree};

const CACHE_FILES: usize = 4096;
const CACHE_BYTES: usize = 4 * 1024 * 1024;
const CACHE_POSITIONS: usize = CACHE_FILES * DEFAULT_SEMANTIC_POSITIONS;
type Key = (Rules, ContentId);

/// Retention limits for written-reference scans and prepared semantic positions.
#[derive(Clone, Copy)]
pub struct ScanCacheLimits {
    /// Maximum number of written-reference scans retained.
    pub reference_scans: usize,
    /// Maximum bytes of written-reference data retained.
    pub reference_bytes: usize,
    /// Maximum number of files with prepared semantic positions retained.
    pub position_files: usize,
    /// Maximum number of prepared positions and excluded spans retained.
    pub positions: usize,
}

impl Default for ScanCacheLimits {
    fn default() -> Self {
        Self {
            reference_scans: CACHE_FILES,
            reference_bytes: CACHE_BYTES,
            position_files: CACHE_FILES,
            positions: CACHE_POSITIONS,
        }
    }
}

#[derive(Default)]
pub(super) struct ScanCache {
    limits: ScanCacheLimits,
    state: Mutex<CacheState>,
    site_cache: Mutex<SiteCache>,
    dirty: AtomicBool,
    #[cfg(test)]
    pub(super) parses: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    pub(super) admission_text_reads: std::sync::atomic::AtomicUsize,
}

#[derive(Default)]
struct CacheState {
    scans: BTreeMap<Key, Arc<WrittenReferences>>,
    oldest: VecDeque<Key>,
    bytes: usize,
}

type SiteKey = (DocumentVersion, ContentId, usize);

/// A portable checkpoint of the Dependency matrix's bounded source scans.
#[derive(Clone, Serialize, Deserialize)]
pub struct MatrixScans {
    version: String,
    #[serde(default)]
    semantic_positions_per_file: usize,
    references: Vec<(Key, Arc<WrittenReferences>)>,
    sites: Vec<((DocumentVersion, ContentId), Arc<FileSites>)>,
}

impl MatrixScans {
    /// Retains recent entries from both caches that fit a serialized checkpoint budget.
    pub fn retain_for_json(&mut self, byte_limit: usize) -> serde_json::Result<bool> {
        let references = std::mem::take(&mut self.references);
        let sites = std::mem::take(&mut self.sites);
        let Some(mut remaining) = byte_limit.checked_sub(serde_json::to_vec(self)?.len()) else {
            return Ok(false);
        };
        let count = references.len().max(sites.len());
        let mut references = references.into_iter().rev();
        let mut sites = sites.into_iter().rev();
        for _ in 0..count {
            retain_fitting(references.next(), &mut self.references, &mut remaining)?;
            retain_fitting(sites.next(), &mut self.sites, &mut remaining)?;
        }
        self.references.reverse();
        self.sites.reverse();
        Ok(!self.references.is_empty() || !self.sites.is_empty())
    }
}

fn retain_fitting<T: Serialize>(
    entry: Option<T>,
    retained: &mut Vec<T>,
    remaining: &mut usize,
) -> serde_json::Result<()> {
    if let Some(entry) = entry {
        let bytes = serde_json::to_vec(&entry)?.len() + usize::from(!retained.is_empty());
        if bytes <= *remaining {
            *remaining -= bytes;
            retained.push(entry);
        }
    }
    Ok(())
}

pub(super) fn scan_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        let mut hash = blake3::Hasher::new();
        for input in [
            include_bytes!("../../../../Cargo.lock").as_slice(),
            include_bytes!("../dependency_matrix.rs").as_slice(),
            include_bytes!("evidence.rs").as_slice(),
            include_bytes!("references.rs").as_slice(),
            include_bytes!("semantic.rs").as_slice(),
            include_bytes!("scan.rs").as_slice(),
            include_bytes!("cargo.rs").as_slice(),
            include_bytes!("go.rs").as_slice(),
            include_bytes!("../go_module.rs").as_slice(),
        ] {
            hash.update(input);
        }
        hash.finalize().to_hex().to_string()
    })
}

impl ScanCache {
    pub(super) fn new(limits: ScanCacheLimits) -> Self {
        Self {
            limits,
            ..Self::default()
        }
    }

    pub(super) fn restore(&self, scans: MatrixScans, positions_per_file: usize) {
        if scans.version != scan_version() {
            return;
        }
        if let Ok(mut state) = self.state.lock()
            && state.scans.is_empty()
        {
            for (key, written) in scans.references {
                if written.items.len() <= super::MAX_REFERENCES {
                    state.insert(key, written, self.limits);
                }
            }
        }
        if scans.semantic_positions_per_file == positions_per_file
            && let Ok(mut cache) = self.site_cache.lock()
            && cache.files.is_empty()
        {
            for (key, sites) in scans.sites {
                if sites.sites.len() <= positions_per_file {
                    cache.insert((key.0, key.1, positions_per_file), sites, self.limits);
                }
            }
        }
    }

    pub(super) fn checkpoint(&self, positions_per_file: usize) -> Option<MatrixScans> {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return None;
        }
        self.retained(positions_per_file)
    }

    pub(super) fn retained(&self, positions_per_file: usize) -> Option<MatrixScans> {
        let state = self.state.lock().ok()?;
        let sites = self.site_cache.lock().ok()?;
        if state.scans.is_empty() && sites.files.is_empty() {
            return None;
        }
        Some(MatrixScans {
            version: scan_version().to_owned(),
            semantic_positions_per_file: positions_per_file,
            references: state
                .oldest
                .iter()
                .filter_map(|key| Some((key.clone(), state.scans.get(key)?.clone())))
                .collect(),
            sites: sites
                .oldest
                .iter()
                .filter(|key| key.2 == positions_per_file)
                .filter_map(|key| {
                    Some((
                        (key.0.clone(), key.1.clone()),
                        sites.files.get(key)?.clone(),
                    ))
                })
                .collect(),
        })
    }

    fn references(
        &self,
        key: Key,
        limit: usize,
        scan: impl FnOnce() -> Option<WrittenReferences>,
    ) -> Option<Arc<WrittenReferences>> {
        if let Ok(state) = self.state.lock()
            && let Some(found) = state.lookup(&key, limit)
        {
            return Some(found.clone());
        }
        let written = Arc::new(scan()?);
        let Ok(mut state) = self.state.lock() else {
            return Some(written);
        };
        if let Some(found) = state.lookup(&key, limit) {
            return Some(found.clone());
        }
        // Keep the bounded initial-grid cache independent of project size.
        // A full scan can return all references from the same parse.
        let retained = if written.items.len() > MAX_REFERENCES {
            Arc::new(WrittenReferences {
                items: written.items[..MAX_REFERENCES].into(),
                truncated: true,
                recovered: written.recovered,
            })
        } else {
            written.clone()
        };
        if state.insert(key, retained, self.limits) {
            self.dirty.store(true, Ordering::Release);
        }
        Some(written)
    }
}

impl CacheState {
    fn lookup(&self, key: &Key, limit: usize) -> Option<&Arc<WrittenReferences>> {
        self.scans
            .get(key)
            .filter(|hit| !hit.truncated || limit <= hit.items.len())
    }

    fn insert(
        &mut self,
        key: Key,
        written: Arc<WrittenReferences>,
        limits: ScanCacheLimits,
    ) -> bool {
        let bytes = written.bytes();
        if limits.reference_scans == 0
            || limits.reference_bytes == 0
            || bytes > limits.reference_bytes
            || self.scans.contains_key(&key)
        {
            return false;
        }
        while self.scans.len() >= limits.reference_scans
            || self.bytes > limits.reference_bytes - bytes
        {
            let Some(evicted) = self
                .oldest
                .pop_front()
                .and_then(|oldest| self.scans.remove(&oldest))
            else {
                return false;
            };
            self.bytes -= evicted.bytes();
        }
        self.oldest.push_back(key.clone());
        self.bytes += bytes;
        self.scans.insert(key, written);
        true
    }
}

#[derive(Default)]
struct SiteCache {
    files: BTreeMap<SiteKey, Arc<FileSites>>,
    oldest: VecDeque<SiteKey>,
    positions: usize,
}

impl SiteCache {
    fn insert(&mut self, key: SiteKey, sites: Arc<FileSites>, limits: ScanCacheLimits) -> bool {
        let count = sites.retained_positions();
        if limits.position_files == 0
            || limits.positions == 0
            || count > limits.positions
            || self.files.contains_key(&key)
        {
            return false;
        }
        while self.files.len() >= limits.position_files || self.positions > limits.positions - count
        {
            let Some(evicted) = self
                .oldest
                .pop_front()
                .and_then(|key| self.files.remove(&key))
            else {
                return false;
            };
            self.positions -= evicted.retained_positions();
        }
        self.positions += count;
        self.oldest.push_back(key.clone());
        self.files.insert(key, sites);
        true
    }
}

#[derive(Default)]
pub(super) struct Manifest<'a> {
    pub(super) input: std::borrow::Cow<'a, str>,
    pub(super) paths: Vec<cargo::DeclaredPath<'a>>,
}

impl<'a> Manifest<'a> {
    fn read(snapshot: &'a Snapshot, doc: &'a Document) -> Result<Self, CoverageReason> {
        let input = doc
            .captured()
            .read_text(cargo::MAX_BYTES)
            .map_err(|_| CoverageReason::SourceUnavailable)?
            .ok_or(CoverageReason::UnsupportedEncoding)?;
        let paths = cargo::paths(snapshot, doc.path(), &input)
            .map_err(|_| CoverageReason::MalformedManifest)?;
        Ok(Self { input, paths })
    }
}

enum LexicalFile<'a> {
    Source {
        key: Key,
        written: Option<Arc<WrittenReferences>>,
    },
    Manifest(Option<Result<Manifest<'a>, CoverageReason>>),
}

pub(super) struct PageScan<'a, 'cache> {
    admitted: BTreeMap<&'a str, LexicalFile<'a>>,
    retained_sites: BTreeMap<SiteKey, Arc<FileSites>>,
    budget: (usize, usize),
    pub(super) semantic_budget: (usize, usize),
    pub(super) max_file_bytes: usize,
    pub(super) reference_limit: usize,
    parser: Parser,
    cache: &'cache ScanCache,
    cancelled: &'cache dyn Fn() -> bool,
}

fn lexical_candidate(doc: &Document, max_file_bytes: usize) -> Option<LexicalFile<'_>> {
    if cargo::is_manifest(doc) {
        return (doc.bytes() <= cargo::MAX_BYTES).then_some(LexicalFile::Manifest(None));
    }
    let rules = Rules::for_language(doc.classification().assigned_language()?)?;
    (doc.bytes() <= max_file_bytes).then(|| LexicalFile::Source {
        key: (rules, doc.content().clone()),
        written: None,
    })
}

impl<'a, 'cache> PageScan<'a, 'cache> {
    pub(super) fn new(
        groups: &[&'a [Arc<Document>]],
        cache: &'cache ScanCache,
        mut budget: (usize, usize),
        max_file_bytes: usize,
        reference_limit: usize,
        cancelled: &'cache dyn Fn() -> bool,
    ) -> Option<Self> {
        let semantic_budget = budget;
        let documents = || groups.iter().flat_map(|&row| row).map(Arc::as_ref);
        let reserved = super::reserve_initial(
            &mut budget,
            documents().filter(|doc| lexical_candidate(doc, max_file_bytes).is_some()),
            cancelled,
        )?;
        let mut admitted = BTreeMap::new();
        for doc in documents() {
            if cancelled() {
                return None;
            }
            let Some(file) = lexical_candidate(doc, max_file_bytes) else {
                continue;
            };
            #[cfg(test)]
            cache
                .admission_text_reads
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if doc.encoding() == crate::model::SourceEncoding::Utf8
                && (reserved.contains(doc.path()) || admit_source(&mut budget, doc.bytes()))
            {
                admitted.insert(doc.path(), file);
            }
        }
        // Keep the page's hits alive while its misses can evict them from the shared cache.
        if let Ok(state) = cache.state.lock() {
            for file in admitted.values_mut() {
                if let LexicalFile::Source { key, written } = file {
                    *written = state.lookup(key, reference_limit).cloned();
                }
            }
        }
        Some(Self {
            admitted,
            retained_sites: BTreeMap::new(),
            budget,
            semantic_budget,
            max_file_bytes,
            reference_limit,
            parser: Parser::new(),
            cache,
            cancelled,
        })
    }

    pub(super) fn admits(&self, doc: &Document) -> bool {
        self.admitted.contains_key(doc.path())
    }

    pub(super) fn admit_manifest_metadata(&mut self, doc: &'a Document) {
        if !self.admits(doc)
            && doc.bytes() <= cargo::MAX_BYTES
            && doc.encoding() == crate::model::SourceEncoding::Utf8
            && admit_source(&mut self.budget, doc.bytes())
        {
            self.admitted
                .insert(doc.path(), LexicalFile::Manifest(None));
        }
    }

    // Admission precedes I/O. Semantic selection and lexical evidence
    // share the same verified text, parsed paths or read failure.
    pub(super) fn manifest(
        &mut self,
        snapshot: &'a Snapshot,
        doc: &'a Document,
    ) -> Option<Result<&mut Manifest<'a>, CoverageReason>> {
        let LexicalFile::Manifest(entry) = self.admitted.get_mut(doc.path())? else {
            return None;
        };
        Some(
            entry
                .get_or_insert_with(|| Manifest::read(snapshot, doc))
                .as_mut()
                .map_err(|reason| *reason),
        )
    }

    pub(super) fn failed_manifests(&self) -> impl Iterator<Item = &'a str> {
        self.admitted.iter().filter_map(|(&path, entry)| {
            matches!(
                entry,
                LexicalFile::Manifest(Some(Err(CoverageReason::SourceUnavailable)))
            )
            .then_some(path)
        })
    }

    fn parse(&mut self, grammar: &Language, text: &str) -> Option<Tree> {
        self.parser.set_language(grammar).ok()?;
        #[cfg(test)]
        self.cache
            .parses
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut progress = |_: &ParseState| {
            if (self.cancelled)() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let tree = self.parser.parse_with_options(
            &mut |offset, _| text.as_bytes().get(offset..).unwrap_or_default(),
            None,
            Some(ParseOptions::new().progress_callback(&mut progress)),
        );
        if tree.is_none() {
            self.parser.reset();
        }
        tree
    }

    pub(super) fn retain_semantic_sites<'docs>(
        &mut self,
        files: impl Iterator<Item = (&'docs Document, &'docs ContentId)>,
        positions_per_file: usize,
    ) {
        if let Ok(cache) = self.cache.site_cache.lock() {
            for (doc, dependencies) in files {
                let key = (
                    doc.version().clone(),
                    dependencies.clone(),
                    positions_per_file,
                );
                if let Some(sites) = cache.files.get(&key) {
                    self.retained_sites.insert(key, sites.clone());
                }
            }
        }
    }

    pub(super) fn semantic_sites(
        &mut self,
        doc: &Document,
        dependencies: &ContentId,
        positions_per_file: usize,
        prepare: impl FnOnce(&mut Self) -> Option<FileSites>,
    ) -> Option<Arc<FileSites>> {
        let key = (
            doc.version().clone(),
            dependencies.clone(),
            positions_per_file,
        );
        if let Some(sites) = self.retained_sites.remove(&key) {
            return Some(sites);
        }
        if let Ok(cache) = self.cache.site_cache.lock()
            && let Some(sites) = cache.files.get(&key)
        {
            return Some(sites.clone());
        }
        let sites = Arc::new(prepare(self)?);
        let Ok(mut cache) = self.cache.site_cache.lock() else {
            return Some(sites);
        };
        if let Some(existing) = cache.files.get(&key) {
            return Some(existing.clone());
        }
        if cache.insert(key, sites.clone(), self.cache.limits) {
            self.cache.dirty.store(true, Ordering::Release);
        }
        Some(sites)
    }

    pub(super) fn semantic_tree(
        &mut self,
        doc: &Document,
        grammar: &Language,
        text: &str,
    ) -> Option<Tree> {
        let tree = self.parse(grammar, text)?;
        if let Some(LexicalFile::Source { key, written }) = self.admitted.get_mut(doc.path())
            && written.is_none()
        {
            *written = self
                .cache
                .references(key.clone(), self.reference_limit, || {
                    key.0
                        .scan_with_limit(&tree, text, self.reference_limit, self.cancelled)
                });
        }
        Some(tree)
    }

    pub(super) fn lexical(&mut self, doc: &Document, text: &str) -> Option<Arc<WrittenReferences>> {
        let LexicalFile::Source { key, written } = self.admitted.remove(doc.path())? else {
            return None;
        };
        let rules = key.0;
        written.or_else(|| {
            self.cache.references(key, self.reference_limit, || {
                let tree = self.parse(&rules.grammar(), text)?;
                rules.scan_with_limit(&tree, text, self.reference_limit, self.cancelled)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn key(index: usize) -> Key {
        (Rules::Rust, ContentId::derive(&[&index.to_le_bytes()]))
    }

    #[test]
    fn cancelled_parse_returns_no_tree_and_can_parse_new_input() {
        let polls = Cell::new(0);
        let cancelled = || {
            let poll = polls.get() + 1;
            polls.set(poll);
            poll == 8
        };
        let cache = ScanCache::default();
        let mut scan = PageScan::new(&[], &cache, (0, 0), 0, MAX_REFERENCES, &cancelled).unwrap();
        let grammar = Rules::TypeScript.grammar();
        let source = "let value = 0;\n".repeat(4096);
        assert!(scan.parse(&grammar, &source).is_none());

        let replacement = "export const target = 1;";
        let tree = scan.parse(&grammar, replacement).unwrap();
        assert!(!tree.root_node().has_error());
        assert_eq!(tree.root_node().end_byte(), replacement.len());
    }

    #[test]
    fn evicts_old_scans_at_the_entry_limit() {
        let cache = ScanCache::new(ScanCacheLimits {
            reference_scans: 2,
            ..ScanCacheLimits::default()
        });
        for index in 0..=2 {
            assert!(
                cache
                    .references(key(index), MAX_REFERENCES, || {
                        Some(WrittenReferences {
                            items: Box::new([]),
                            truncated: false,
                            recovered: false,
                        })
                    })
                    .is_some()
            );
        }
        assert!(cache.references(key(0), MAX_REFERENCES, || None).is_none());
        assert!(cache.references(key(2), MAX_REFERENCES, || None).is_some());
    }

    #[test]
    fn evicts_old_scans_at_the_reference_data_limit() {
        let rules = Rules::Rust;
        let source = "mod dependency;\n".repeat(128);
        let mut parser = Parser::new();
        parser.set_language(&rules.grammar()).unwrap();
        let tree = parser.parse(&source, None).unwrap();
        let cache = ScanCache::new(ScanCacheLimits {
            reference_bytes: 2 * rules.scan(&tree, &source, &|| false).unwrap().bytes(),
            ..ScanCacheLimits::default()
        });
        for index in 0..=2 {
            assert!(
                cache
                    .references(key(index), MAX_REFERENCES, || rules.scan(
                        &tree,
                        &source,
                        &|| false
                    ))
                    .is_some()
            );
        }
        assert!(cache.references(key(0), MAX_REFERENCES, || None).is_none());
        assert!(cache.references(key(2), MAX_REFERENCES, || None).is_some());
    }
}
