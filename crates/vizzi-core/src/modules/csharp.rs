//! C# cues from declared namespaces and enclosing project paths.

use super::{DOCUMENTS, Module, ModuleEvidence, ModuleIndex, ModuleKind, ModuleRule, parent};
use crate::{
    model::{Analysis, Document, Snapshot, WorkspaceId},
    policy::{CSHARP_PROJECT_METADATA, Classification, SourceOnlyReason},
};
use icu_properties::{
    CodePointMapData, CodePointSetData,
    props::{GeneralCategory, XidContinue, XidStart},
};
use std::{collections::BTreeMap, sync::Arc};

const LABEL_BYTES: usize = 512;

pub(super) const RULE: ModuleRule = ModuleRule {
    languages: &["csharp"],
    kind: ModuleKind {
        language: "csharp",
        basis: "csharp_source_context",
        tooltip: "C# namespace or enclosing project file",
    },
    fact: binding,
    history: Some(history),
};

fn is_project(path: &str, classification: &Classification) -> bool {
    path.ends_with(".csproj")
        && path.len() <= 4096
        && !path.chars().any(char::is_control)
        && matches!(classification, Classification::SourceOnly {
            language: Some(language),
            reason: SourceOnlyReason::ProjectMetadata,
            ..
        } if language == CSHARP_PROJECT_METADATA)
}

pub(super) fn projects<'a>(
    snapshot: &Snapshot,
    documents: impl Iterator<Item = &'a Document>,
) -> BTreeMap<String, Arc<str>> {
    if snapshot.documents().len() > DOCUMENTS {
        return BTreeMap::new();
    }
    let mut directories = BTreeMap::new();
    for doc in snapshot
        .documents()
        .iter()
        .filter(|doc| is_project(doc.path(), doc.classification()))
    {
        directories
            .entry(parent(doc.path()))
            .and_modify(|project| *project = None)
            .or_insert_with(|| Some(Arc::from(doc.path())));
    }
    documents
        .filter(|doc| doc.classification().assigned_language() == Some("csharp"))
        .filter_map(|doc| {
            let project = std::iter::successors(Some(parent(doc.path())), |dir| {
                (!dir.is_empty()).then(|| parent(dir))
            })
            .take(64)
            .find_map(|dir| directories.get(dir))?
            .as_ref()?;
            Some((doc.path().into(), Arc::clone(project)))
        })
        .collect()
}

fn history(
    workspace: &WorkspaceId,
    selected: &Arc<Document>,
    evidence: &dyn ModuleEvidence,
) -> Option<ModuleIndex> {
    let mut index = ModuleIndex::empty(workspace);
    if let Some(paths) = evidence.nearest_regular_files(selected.path(), is_project)
        && let [path] = paths.as_slice()
    {
        index
            .csharp_projects
            .insert(selected.path().into(), Arc::from(path.as_str()));
    }
    Some(index)
}

fn binding(
    index: &ModuleIndex,
    doc: &Document,
    analysis: &Analysis,
    ordinal: usize,
) -> Option<Module> {
    let namespace = namespace(analysis, ordinal)?;
    let project = index.csharp_projects.get(doc.path()).and_then(|path| {
        let name = path.rsplit('/').next()?.strip_suffix(".csproj")?;
        (!name.is_empty()).then_some((name, path.as_ref()))
    });
    let (root, label) = match (project, namespace.is_empty()) {
        (Some((name, path)), true) => (path, name.into()),
        (Some((name, path)), false) => (path, format!("{name}/{namespace}")),
        (None, false) => (".", namespace.clone()),
        (None, true) => return None,
    };
    if label.len() > LABEL_BYTES {
        return None;
    }
    let id = blake3::hash(
        format!(
            "{}\0{}\0{root}\0{namespace}",
            index.workspace, RULE.kind.basis
        )
        .as_bytes(),
    );
    Some(
        RULE.kind
            .describe(id.to_hex().to_string(), label, root.into()),
    )
}

fn namespace(analysis: &Analysis, ordinal: usize) -> Option<String> {
    let mut cursor = Some(ordinal);
    let mut names = Vec::new();
    let mut remaining = LABEL_BYTES + 1;
    for _ in 0..32 {
        let Some(ordinal) = cursor else {
            names.reverse();
            return Some(names.join("."));
        };
        let fact = analysis.facts.get(ordinal)?;
        if fact.kind == "namespace" {
            let name = namespace_name(&fact.name)?;
            remaining = remaining.checked_sub(name.len() + 1)?;
            names.push(name);
        }
        cursor = fact.parent;
    }
    None
}

fn trivia(mut text: &str) -> Option<&str> {
    let mut line_start = false;
    loop {
        let trimmed = text.trim_start();
        line_start |= text[..text.len() - trimmed.len()].contains(['\r', '\n']);
        if let Some(comment) = trimmed.strip_prefix("/*") {
            text = comment.split_once("*/")?.1;
            line_start = false;
        } else if trimmed.starts_with("//") || (line_start && trimmed.starts_with('#')) {
            // The parser has already recognized directives in this namespace name as trivia.
            let Some((_, tail)) = trimmed.split_once(['\r', '\n']) else {
                return Some("");
            };
            text = tail;
            line_start = true;
        } else {
            return Some(trimmed);
        }
    }
}

fn namespace_name(mut text: &str) -> Option<String> {
    if text.len() > 4096 {
        return None;
    }
    let mut name = String::new();
    loop {
        text = trivia(text)?;
        let end = text
            .find(|ch: char| ch.is_whitespace() || matches!(ch, '.' | '/'))
            .unwrap_or(text.len());
        append_identifier(&mut name, &text[..end])?;
        text = trivia(&text[end..])?;
        if text.is_empty() {
            return Some(name);
        }
        text = text.strip_prefix('.')?;
        name.push('.');
    }
}

fn append_identifier(output: &mut String, token: &str) -> Option<()> {
    let mut chars = token.strip_prefix('@').unwrap_or(token).chars();
    let categories = CodePointMapData::<GeneralCategory>::new();
    let mut first = true;
    while let Some(mut ch) = chars.next() {
        if ch == '\\' {
            let digits = match chars.next()? {
                'u' => 4,
                'U' => 8,
                _ => return None,
            };
            let value = (0..digits).try_fold(0, |value, _| {
                Some((value << 4) | chars.next()?.to_digit(16)?)
            })?;
            ch = char::from_u32(value)?;
        }
        if !first && categories.get(ch) == GeneralCategory::Format {
            continue;
        }
        let valid = if first {
            ch == '_' || CodePointSetData::new::<XidStart>().contains(ch)
        } else {
            CodePointSetData::new::<XidContinue>().contains(ch)
        };
        if !valid {
            return None;
        }
        output.push(ch);
        first = false;
    }
    (!first).then_some(())
}
