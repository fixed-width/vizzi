use super::{
    MAX_FILE_BYTES, MAX_PARSED_FILES, MAX_SOURCE_BYTES, admit_source,
    references::{Rules, WrittenReferences},
};
use crate::model::{ContentId, Document};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
};
use tree_sitter::{Language, Parser, Tree};

const CACHE_FILES: usize = 4096;
const CACHE_BYTES: usize = 4 * 1024 * 1024;
type Key = (Rules, ContentId);

#[derive(Default)]
pub(super) struct ScanCache {
    state: Mutex<CacheState>,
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

impl ScanCache {
    fn references(
        &self,
        key: Key,
        scan: impl FnOnce() -> Option<WrittenReferences>,
    ) -> Option<Arc<WrittenReferences>> {
        if let Ok(state) = self.state.lock()
            && let Some(found) = state.scans.get(&key)
        {
            return Some(found.clone());
        }
        let written = Arc::new(scan()?);
        let bytes = written.bytes();
        if bytes > CACHE_BYTES {
            return Some(written);
        }
        let Ok(mut state) = self.state.lock() else {
            return Some(written);
        };
        if let Some(found) = state.scans.get(&key) {
            return Some(found.clone());
        }
        while state.scans.len() >= CACHE_FILES || state.bytes + bytes > CACHE_BYTES {
            let Some(evicted) = state
                .oldest
                .pop_front()
                .and_then(|oldest| state.scans.remove(&oldest))
            else {
                return Some(written);
            };
            state.bytes -= evicted.bytes();
        }
        state.bytes += bytes;
        state.oldest.push_back(key.clone());
        state.scans.insert(key, written.clone());
        Some(written)
    }
}

struct LexicalFile {
    key: Key,
    written: Option<Arc<WrittenReferences>>,
}

pub(super) struct PageScan<'a, 'cache> {
    admitted: BTreeMap<&'a str, LexicalFile>,
    parser: Parser,
    cache: &'cache ScanCache,
}

impl<'a, 'cache> PageScan<'a, 'cache> {
    pub(super) fn new(groups: &[&'a [Arc<Document>]], cache: &'cache ScanCache) -> Self {
        let mut budget = (MAX_PARSED_FILES, MAX_SOURCE_BYTES);
        let mut admitted: BTreeMap<_, _> = groups
            .iter()
            .flat_map(|&row| row)
            .filter_map(|doc| {
                let rules = Rules::for_language(doc.classification().assigned_language()?)?;
                if doc.bytes() > MAX_FILE_BYTES {
                    return None;
                }
                #[cfg(test)]
                cache
                    .admission_text_reads
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let text = doc.resident_source()?;
                admit_source(&mut budget, text.len()).then(|| {
                    (
                        doc.path(),
                        LexicalFile {
                            key: (rules, doc.content().clone()),
                            written: None,
                        },
                    )
                })
            })
            .collect();
        // Keep the page's hits alive while its misses can evict them from the shared cache.
        if let Ok(state) = cache.state.lock() {
            for file in admitted.values_mut() {
                file.written = state.scans.get(&file.key).cloned();
            }
        }
        Self {
            admitted,
            parser: Parser::new(),
            cache,
        }
    }

    pub(super) fn admits(&self, doc: &Document) -> bool {
        self.admitted.contains_key(doc.path())
    }

    fn parse(&mut self, grammar: &Language, text: &str) -> Option<Tree> {
        self.parser.set_language(grammar).ok()?;
        #[cfg(test)]
        self.cache
            .parses
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.parser.parse(text, None)
    }

    pub(super) fn semantic_tree(
        &mut self,
        doc: &Document,
        grammar: &Language,
        text: &str,
    ) -> Option<Tree> {
        let tree = self.parse(grammar, text)?;
        if let Some(file) = self.admitted.get_mut(doc.path())
            && file.written.is_none()
        {
            file.written = self
                .cache
                .references(file.key.clone(), || Some(file.key.0.scan(&tree, text)));
        }
        Some(tree)
    }

    pub(super) fn lexical(&mut self, doc: &Document, text: &str) -> Option<Arc<WrittenReferences>> {
        let LexicalFile { key, written } = self.admitted.remove(doc.path())?;
        let rules = key.0;
        written.or_else(|| {
            self.cache.references(key, || {
                let tree = self.parse(&rules.grammar(), text)?;
                Some(rules.scan(&tree, text))
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(index: usize) -> Key {
        (Rules::Rust, ContentId::derive(&[&index.to_le_bytes()]))
    }

    #[test]
    fn evicts_old_scans_at_the_entry_limit() {
        let cache = ScanCache::default();
        for index in 0..=CACHE_FILES {
            assert!(
                cache
                    .references(key(index), || {
                        Some(WrittenReferences {
                            items: Box::new([]),
                            truncated: false,
                            recovered: false,
                        })
                    })
                    .is_some()
            );
        }
        assert!(cache.references(key(0), || None).is_none());
        assert!(cache.references(key(CACHE_FILES), || None).is_some());
    }

    #[test]
    fn evicts_old_scans_at_the_reference_data_limit() {
        let cache = ScanCache::default();
        let rules = Rules::Rust;
        let source = "mod dependency;\n".repeat(128);
        let mut parser = Parser::new();
        parser.set_language(&rules.grammar()).unwrap();
        let tree = parser.parse(&source, None).unwrap();
        let scans_fit = CACHE_BYTES / rules.scan(&tree, &source).bytes();
        assert!(scans_fit < CACHE_FILES);
        for index in 0..=scans_fit {
            assert!(
                cache
                    .references(key(index), || Some(rules.scan(&tree, &source)))
                    .is_some()
            );
        }
        assert!(cache.references(key(0), || None).is_none());
        assert!(cache.references(key(scans_fit), || None).is_some());
    }
}
