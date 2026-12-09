use super::MapFilter;
use crate::{
    model::{Document, FileId, Snapshot, SnapshotId},
    policy::{is_entry_module, is_manifest, is_readme},
};
use serde::{Deserialize, Serialize};
use std::ops::Range;
use std::{collections::BTreeMap, sync::Arc};

const PAGE_SIZE: usize = 100;

/// Visible contents of a directory or a page of repository-wide path matches.
#[derive(Debug, Serialize)]
pub struct BrowsePage {
    /// Current relative directory, or `.` for the root.
    pub directory: String,
    /// Number of captured files in the subtree or matching the search.
    pub files: usize,
    /// Number of immediate children or search matches across all pages.
    pub entries: usize,
    /// Offset of the returned page, clamped to the last available page.
    pub offset: usize,
    /// Maximum combined number of directories and files per page.
    pub size: usize,
    /// Directory cards on this page.
    pub directories: Vec<DirectorySummary>,
    /// Local documentation and manifests, plus entry points in the subtree.
    pub landmarks: Vec<Landmark>,
}

/// A child directory represented by all its captured descendant files.
#[derive(Debug, Serialize)]
pub struct DirectorySummary {
    /// Workspace-relative directory path.
    pub path: String,
    /// Full subtree file count.
    pub files: usize,
}

/// Read one folder in the captured repository tree.
#[derive(Debug, Deserialize)]
pub struct RepositoryQuery {
    /// Relative directory, or `.` for the root.
    pub directory: String,
    /// Requested entry offset.
    #[serde(default)]
    pub offset: usize,
    /// File whose immediate ancestor or row should appear on the page.
    pub reveal: Option<String>,
}

/// A page of immediate child directories and captured files.
#[derive(Debug, Serialize)]
pub struct RepositoryPage {
    snapshot: SnapshotId,
    directory: String,
    directories: Vec<DirectorySummary>,
    files: Vec<RepositoryFile>,
    offset: usize,
    previous: Option<usize>,
    next: Option<usize>,
}

#[derive(Debug, Serialize)]
struct RepositoryFile {
    path: String,
    id: FileId,
}

impl Snapshot {
    /// Reads a bounded page of folder contents from this immutable capture.
    pub fn repository_page(&self, query: &RepositoryQuery) -> RepositoryPage {
        let directory = query.directory.as_str();
        let docs = &self.documents()[exact_scope(self.documents(), directory)];
        let prefix_len = if matches!(directory, "" | ".") {
            0
        } else {
            directory.len() + 1
        };
        let reveal = query.reveal.as_deref().and_then(|path| {
            let relative = if prefix_len == 0 {
                path
            } else {
                path.strip_prefix(directory)?.strip_prefix('/')?
            };
            Some(immediate_path(path, prefix_len, relative))
        });
        let (page, files) = project_directory(
            directory,
            docs,
            prefix_len,
            query.offset,
            DirectoryProjection::Tree { reveal },
        );
        RepositoryPage {
            snapshot: self.id().clone(),
            directory: page.directory,
            directories: page.directories,
            files: files
                .into_iter()
                .map(|doc| RepositoryFile {
                    path: doc.path().into(),
                    id: doc.id().clone(),
                })
                .collect(),
            offset: page.offset,
            previous: (page.offset > 0).then(|| page.offset.saturating_sub(PAGE_SIZE)),
            next: (page.offset + PAGE_SIZE < page.entries).then_some(page.offset + PAGE_SIZE),
        }
    }
}

fn immediate_path<'a>(path: &'a str, prefix_len: usize, relative: &str) -> &'a str {
    relative
        .find('/')
        .map_or(path, |slash| &path[..prefix_len + slash])
}

/// Recognized repository documentation, project manifest, or execution entry point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LandmarkKind {
    /// Conventional README filename.
    Readme,
    /// A recognized project manifest.
    Manifest,
    /// A file with a recognized source-level execution entry point.
    EntryPoint,
}

impl LandmarkKind {
    pub(super) fn for_document(doc: &Document) -> Option<Self> {
        let filename = doc.path().rsplit('/').next().unwrap_or(doc.path());
        if is_readme(filename) {
            Some(Self::Readme)
        } else if is_manifest(filename) {
            Some(Self::Manifest)
        } else if is_entry_module(filename) || doc.analyses().iter().any(|a| a.has_entry_point) {
            Some(Self::EntryPoint)
        } else {
            None
        }
    }
}

/// A direct link to a captured landmark.
#[derive(Debug, Serialize)]
pub struct Landmark {
    /// Captured file identity.
    pub id: FileId,
    /// Workspace-relative file path.
    pub path: String,
    /// Reason the file appears as a landmark.
    pub kind: LandmarkKind,
}

pub(super) fn project<'a>(
    snapshot: &'a Snapshot,
    directory: &str,
    filter: &mut MapFilter<'_>,
    offset: usize,
) -> (BrowsePage, Vec<&'a Document>) {
    let (directory, docs, prefix_len) = scope(snapshot.documents(), directory);
    if !filter.path.is_empty() {
        let matches: Vec<_> = snapshot
            .documents()
            .iter()
            .map(Arc::as_ref)
            .filter(|doc| filter.collect_type_and_match(doc))
            .collect();
        return file_page(directory, matches.into_iter(), offset, None);
    }
    project_directory(
        directory,
        docs,
        prefix_len,
        offset,
        DirectoryProjection::Map(filter),
    )
}

enum DirectoryProjection<'a, 'b> {
    Map(&'a mut MapFilter<'b>),
    Tree { reveal: Option<&'a str> },
}

fn project_directory<'a>(
    directory: &str,
    docs: &'a [Arc<Document>],
    prefix_len: usize,
    offset: usize,
    mut projection: DirectoryProjection<'_, '_>,
) -> (BrowsePage, Vec<&'a Document>) {
    let mut page = BrowsePage {
        directory: directory.into(),
        files: 0,
        size: PAGE_SIZE,
        entries: 0,
        offset: 0,
        directories: vec![],
        landmarks: vec![],
    };
    let mut directories = BTreeMap::<&str, usize>::new();
    let mut files = Vec::new();
    let mut readme = None;
    for doc in docs.iter().map(Arc::as_ref) {
        if let DirectoryProjection::Map(filter) = &mut projection
            && !filter.collect_type_and_match(doc)
        {
            continue;
        }
        page.files += 1;
        let path = doc.path();
        let descendant_slash = path[prefix_len..].find('/');
        if let Some(slash) = descendant_slash {
            *directories.entry(&path[..prefix_len + slash]).or_default() += 1;
        } else {
            files.push(doc);
        }
        if matches!(projection, DirectoryProjection::Tree { .. }) {
            continue;
        }
        match LandmarkKind::for_document(doc) {
            Some(LandmarkKind::EntryPoint) => {
                page.landmarks.push(landmark(doc, LandmarkKind::EntryPoint));
            }
            Some(LandmarkKind::Readme) if descendant_slash.is_none() => {
                readme.get_or_insert(doc);
            }
            Some(LandmarkKind::Manifest) if descendant_slash.is_none() => {
                page.landmarks.push(landmark(doc, LandmarkKind::Manifest));
            }
            _ => {}
        }
    }
    if let Some(doc) = readme {
        page.landmarks
            .insert(0, landmark(doc, LandmarkKind::Readme));
    }

    let directory_count = directories.len();
    page.entries = directory_count + files.len();
    let offset = match projection {
        DirectoryProjection::Tree { reveal: Some(path) } => directories
            .keys()
            .position(|directory| *directory == path)
            .or_else(|| {
                files
                    .binary_search_by_key(&path, |doc| doc.path())
                    .ok()
                    .map(|index| directory_count + index)
            })
            .unwrap_or(offset),
        _ => offset,
    };
    page.offset = page_offset(offset, page.entries);
    page.directories = directories
        .into_iter()
        .skip(page.offset)
        .take(PAGE_SIZE)
        .map(|(path, files)| DirectorySummary {
            path: path.into(),
            files,
        })
        .collect();
    let files = files
        .into_iter()
        .skip(page.offset.saturating_sub(directory_count))
        .take(PAGE_SIZE - page.directories.len())
        .collect();
    (page, files)
}

fn page_offset(offset: usize, entries: usize) -> usize {
    (offset.min(entries.saturating_sub(1)) / PAGE_SIZE) * PAGE_SIZE
}

pub(super) fn file_page<'a>(
    directory: &str,
    matches: impl ExactSizeIterator<Item = &'a Document> + Clone,
    offset: usize,
    reveal: Option<&str>,
) -> (BrowsePage, Vec<&'a Document>) {
    let count = matches.len();
    let offset = reveal
        .and_then(|id| matches.clone().position(|doc| doc.id().as_str() == id))
        .unwrap_or(offset);
    let offset = page_offset(offset, count);
    let page = BrowsePage {
        directory: directory.into(),
        files: count,
        entries: count,
        offset,
        size: PAGE_SIZE,
        directories: vec![],
        landmarks: vec![],
    };
    let files = matches.skip(offset).take(PAGE_SIZE).collect();
    (page, files)
}

fn landmark(doc: &Document, kind: LandmarkKind) -> Landmark {
    Landmark {
        id: doc.id().clone(),
        path: doc.path().into(),
        kind,
    }
}

fn scope<'a, 'p>(
    docs: &'a [Arc<Document>],
    mut path: &'p str,
) -> (&'p str, &'a [Arc<Document>], usize) {
    while !matches!(path, "" | ".") {
        let scoped = &docs[exact_scope(docs, path)];
        if !scoped.is_empty() {
            return (path, scoped, path.len() + 1);
        }
        path = path.rsplit_once('/').map_or(".", |(parent, _)| parent);
    }
    (".", docs, 0)
}

pub(super) fn exact_scope(docs: &[Arc<Document>], path: &str) -> Range<usize> {
    if matches!(path, "" | ".") {
        return 0..docs.len();
    }
    let prefix = format!("{path}/");
    let start = docs.partition_point(|doc| doc.path() < prefix.as_str());
    let scoped = &docs[start..];
    let len = scoped.partition_point(|doc| doc.path().starts_with(&prefix));
    start..start + len
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{WorkspaceId, fixture_document, fixture_snapshot};

    #[test]
    fn repository_page_reveals_the_immediate_child_in_each_folder() {
        let workspace = WorkspaceId::derive(&[b"repository"]);
        let documents = (0..105)
            .map(|index| format!("dir-{index:03}/nested/example.py"))
            .chain((0..105).map(|index| format!("dir-104/file-{index:03}.rs")))
            .chain(["README.md".into(), "dir-1040/elsewhere.rs".into()])
            .map(|path| Arc::new(fixture_document(workspace.clone(), path, b"", vec![]).unwrap()))
            .collect();
        let snapshot = fixture_snapshot(workspace, documents).unwrap();

        let read = |directory: &str, offset, reveal: Option<&str>| {
            snapshot.repository_page(&RepositoryQuery {
                directory: directory.into(),
                offset,
                reveal: reveal.map(str::to_owned),
            })
        };
        let first = read(".", 0, None);
        assert_eq!(first.snapshot, *snapshot.id());
        assert_eq!(first.directories.len(), 100);
        assert!(first.files.is_empty());
        assert_eq!(first.previous, None);
        assert_eq!(first.next, Some(100));

        let path = "dir-104/file-102.rs";
        let root = read(".", 0, Some(path));
        assert_eq!(root.offset, 100);
        assert_eq!(root.previous, Some(0));
        assert_eq!(root.next, None);
        assert_eq!(root.directories[4].path, "dir-104");
        assert_eq!(root.directories[4].files, 106);
        assert_eq!(root.files[0].path, "README.md");

        let folder = read("dir-104", 0, Some(path));
        assert_eq!(folder.offset, 100);
        assert!(folder.directories.is_empty());
        assert_eq!(folder.files[3].path, path);
        assert_eq!(
            &folder.files[3].id,
            snapshot.file_by_path(path).unwrap().id()
        );
        assert_eq!(read("dir-104", usize::MAX, None).offset, 100);
        assert_eq!(read("dir-104", 0, Some("dir-1040/elsewhere.rs")).offset, 0);

        let nested = read("dir-104", 100, Some("dir-104/nested/example.py"));
        assert_eq!(nested.offset, 0);
        assert_eq!(nested.directories[0].path, "dir-104/nested");
        assert!(read("dir-104/missing", 0, None).files.is_empty());
    }
}
