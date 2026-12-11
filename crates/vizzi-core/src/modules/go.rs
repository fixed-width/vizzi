//! Go package identity from a package clause and its nearest captured go.mod.
use super::{
    MANIFEST_BYTES, Module, ModuleEvidence, ModuleIndex, ModuleKind, ModuleRule, TOTAL_BYTES,
    parent,
};
use crate::{
    go_module::{captured_module, manifests, nearest_manifest, package_name},
    model::{Document, Snapshot, WorkspaceId},
};
use std::{collections::BTreeMap, sync::Arc};

pub(super) const RULE: ModuleRule = ModuleRule {
    languages: &["go"],
    kind: ModuleKind {
        language: "go",
        basis: "go_package",
        tooltip: "Go package",
    },
    fact: |index, doc, _, _| index.go.get(doc.path()).cloned(),
    history: Some(history),
};

fn package(
    workspace: &WorkspaceId,
    doc: &Document,
    module: Option<(&str, &str)>,
) -> Option<Module> {
    let name = package_name(doc)?;
    let directory = parent(doc.path());
    let label = if let Some((manifest, module)) = module {
        let base = parent(manifest);
        let relative = if base.is_empty() {
            directory
        } else {
            directory.strip_prefix(base)?.trim_start_matches('/')
        };
        let path = if relative.is_empty() {
            module.into()
        } else {
            format!("{module}/{relative}")
        };
        if path.rsplit('/').next() == Some(name) {
            path
        } else {
            format!("{path} ({name})")
        }
    } else {
        name.to_owned()
    };
    let id = blake3::hash(
        format!(
            "{}\0{}\0{directory}\0{label}",
            workspace.as_str(),
            RULE.kind.basis
        )
        .as_bytes(),
    );
    let root = if directory.is_empty() { "." } else { directory };
    (label.len() <= 512).then(|| {
        RULE.kind
            .describe(id.to_hex().to_string(), label, root.into())
    })
}

pub(super) fn bindings<'a>(
    snapshot: &Snapshot,
    documents: impl Iterator<Item = &'a Document>,
) -> BTreeMap<String, Module> {
    let mut budget = TOTAL_BYTES;
    let mut manifests = BTreeMap::new();
    documents
        .filter_map(|doc| {
            if doc.classification().assigned_language() != Some("go") {
                return None;
            }
            let module = match nearest_manifest(snapshot, doc.path()) {
                Some(manifest) => {
                    let module = manifests.entry(manifest.path()).or_insert_with(|| {
                        let name = captured_module(manifest, MANIFEST_BYTES)?;
                        budget = budget.checked_sub(manifest.bytes())?;
                        Some(name)
                    });
                    Some((manifest.path(), module.as_deref()?))
                }
                None => None,
            };
            Some((
                doc.path().into(),
                package(snapshot.workspace(), doc, module)?,
            ))
        })
        .collect()
}

fn history(
    workspace: &WorkspaceId,
    selected: &Arc<Document>,
    evidence: &dyn ModuleEvidence,
) -> Option<ModuleIndex> {
    let paths: Vec<_> = manifests(selected.path()).collect();
    let regular = evidence.regular_paths(&mut paths.iter().cloned())?;
    let closest = paths.iter().find(|path| regular.contains(*path));
    let manifest;
    let name;
    let module = if let Some(path) = closest {
        manifest = evidence.captured_file(path, MANIFEST_BYTES)?;
        name = captured_module(&manifest, MANIFEST_BYTES)?;
        Some((path.as_str(), name.as_ref()))
    } else {
        None
    };
    let mut index = ModuleIndex::empty(workspace);
    index.go.insert(
        selected.path().into(),
        package(workspace, selected, module)?,
    );
    Some(index)
}
