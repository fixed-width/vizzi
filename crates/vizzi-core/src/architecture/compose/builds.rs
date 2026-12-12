//! Build paths suggest search scopes only. Never open the context or Dockerfile.
use super::{Variables, key, mapping, scalar};
use crate::model::Snapshot;
use std::collections::BTreeMap;
use tree_sitter::Node;

pub(super) struct Build<'a> {
    context: Option<&'a str>,
    dockerfile: Option<&'a str>,
}

impl Default for Build<'_> {
    fn default() -> Self {
        Self {
            context: Some("."),
            dockerfile: None,
        }
    }
}

impl<'a> Build<'a> {
    pub fn apply(&mut self, text: &'a str, field: Node<'_>) {
        let Some(value) = field.child_by_field_name("value") else {
            self.context = None;
            self.dockerfile = None;
            return;
        };
        if let Some(fields) = mapping(value) {
            for pair in fields {
                let raw = pair
                    .child_by_field_name("value")
                    .and_then(|n| scalar(text, n));
                match key(text, pair) {
                    Some("context") => self.context = raw,
                    Some("dockerfile") => self.dockerfile = raw,
                    _ => {}
                }
            }
        } else {
            self.context = scalar(text, value);
        }
    }

    fn folder(&self, parent: &str, variables: &Variables) -> Option<String> {
        let mut parts: Vec<_> = parent.split('/').filter(|s| !s.is_empty()).collect();
        let context = variables.resolve("", Some(self.context?)).ok()?;
        append_path(&mut parts, &context.text)?;
        if let Some(path) = self.dockerfile {
            let file = variables.resolve("", Some(path)).ok()?;
            append_path(&mut parts, &file.text)?;
            parts.pop()?;
            return Some(parts.join("/"));
        }
        Some(parts.join("/"))
    }
}

fn append_path<'a>(parts: &mut Vec<&'a str>, path: &'a str) -> Option<()> {
    if path.is_empty() || path.starts_with('/') || path.contains(['\\', ':', '$']) {
        return None;
    }
    for item in path.split('/') {
        match item {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    Some(())
}

pub(super) fn roots(
    builds: &BTreeMap<&str, Build<'_>>,
    variables: &Variables,
    snapshot: &Snapshot,
    path: &str,
) -> BTreeMap<String, String> {
    let parent = path.rsplit_once('/').map_or("", |(name, _)| name);
    let docs = snapshot.documents();
    builds
        .iter()
        .filter_map(|(&name, build)| {
            let folder = build.folder(parent, variables)?;
            if folder.is_empty() {
                return None;
            }
            let prefix = format!("{folder}/");
            let start = docs.partition_point(|d| d.path() < prefix.as_str());
            docs[start..]
                .iter()
                .take_while(|d| d.path().starts_with(&prefix))
                .any(|d| d.classification().assigned_language().is_some())
                .then(|| (name.to_owned(), folder))
        })
        .collect()
}
