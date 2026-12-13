//! Build paths suggest search scopes only. Never open the context or Dockerfile.
use super::{Variables, key, mapping, scalar};
use crate::{architecture::implementation::source_language, model::Snapshot};
use std::collections::BTreeMap;
use tree_sitter::Node;

pub(super) struct Build<'a> {
    context: Option<&'a str>,
    origin: Option<&'a str>,
    dockerfile: Option<&'a str>,
}

impl Default for Build<'_> {
    fn default() -> Self {
        Self {
            context: Some("."),
            origin: None,
            dockerfile: None,
        }
    }
}

impl<'a> Build<'a> {
    pub fn apply(&mut self, text: &'a str, field: Node<'_>, origin: Option<&'a str>) {
        let Some(value) = field.child_by_field_name("value") else {
            self.context = None;
            self.dockerfile = None;
            return;
        };
        if let Some(fields) = mapping(value) {
            if self.context == Some(".") && self.origin.is_none() {
                self.origin = origin;
            }
            for pair in fields {
                let raw = pair
                    .child_by_field_name("value")
                    .and_then(|n| scalar(text, n));
                match key(text, pair) {
                    Some("context") => {
                        self.context = raw;
                        self.origin = origin;
                    }
                    Some("dockerfile") => self.dockerfile = raw,
                    _ => {}
                }
            }
        } else {
            self.context = scalar(text, value);
            self.origin = origin;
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

pub(super) fn roots<'a>(
    builds: &BTreeMap<&'a str, Build<'_>>,
    variables: &Variables,
    snapshot: &Snapshot,
    path: &str,
) -> impl Iterator<Item = (&'a str, String, &'static str)> {
    let docs = snapshot.documents();
    builds.iter().filter_map(move |(&name, build)| {
        let parent = build
            .origin
            .unwrap_or(path)
            .rsplit_once('/')
            .map_or("", |(name, _)| name);
        let folder = build.folder(parent, variables)?;
        if folder.is_empty() {
            return None;
        }
        let prefix = format!("{folder}/");
        let start = docs.partition_point(|d| d.path() < prefix.as_str());
        let reason = if build.dockerfile.is_some() {
            "Compose Dockerfile directory"
        } else {
            "Compose build context"
        };
        docs[start..]
            .iter()
            .take_while(|d| d.path().starts_with(&prefix))
            .any(|d| source_language(d).is_some())
            .then_some((name, folder, reason))
    })
}
