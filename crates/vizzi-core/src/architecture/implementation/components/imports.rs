//! File-level references use captured syntax only. Name matches never imply a build.
use super::{
    Coverage, Member, Occurrence, Result,
    build::{File, Groups, Links},
};
use crate::{
    dependency_matrix::{Kind, SourceReferences, source_grammar},
    model::{Document, Snapshot},
};
use std::{collections::BTreeMap, ops::Range};

const BYTES: usize = 8 * 1024 * 1024;
const FILE_BYTES: usize = 256 * 1024;

fn labels(kind: Kind) -> &'static str {
    match kind {
        Kind::QuotedInclude | Kind::RustInclude => "include",
        Kind::EcmaExport => "re_export",
        Kind::RustModule => "module",
        Kind::RubyRelative => "require",
        _ => "import",
    }
}

// C# directives can occur inside namespaces and conditional compilation branches.
// Walk in source order without recursing on the native stack.
fn directives(root: tree_sitter::Node<'_>) -> impl Iterator<Item = tree_sitter::Node<'_>> {
    let mut cursor = root.walk();
    std::iter::from_fn(move || {
        loop {
            if !cursor.goto_first_child() {
                while !cursor.goto_next_sibling() {
                    if !cursor.goto_parent() {
                        return None;
                    }
                }
            }
            let node = cursor.node();
            if matches!(node.kind(), "import_declaration" | "using_directive") {
                return Some(node);
            }
        }
    })
}

fn enclosing_namespace(file: &File, offset: usize) -> Option<usize> {
    file.declarations
        .iter()
        .filter_map(|(&(a, n), destination)| {
            let fact = &file.doc.analyses()[a].facts[n];
            (fact.kind == "namespace" && fact.span.contains(&offset))
                .then_some((fact.span.len(), destination.group))
        })
        .min()
        .map(|(_, group)| group)
}

#[derive(Clone, Copy)]
struct NamespaceMatch {
    group: usize,
    // A Java import can identify a type. A C# using names the namespace.
    declaration: Option<Member>,
}

#[derive(Default)]
struct Namespaces<'a>(BTreeMap<(&'a str, String), Option<NamespaceMatch>>);
impl<'a> Namespaces<'a> {
    fn new(files: &'a [File], groups: &Groups) -> Self {
        let mut names = Self::default();
        for file in files.iter().filter(|f| f.whole) {
            for (&(a, n), d) in &file.declarations {
                let g = &groups.entries[d.group];
                let fact = &file.doc.analyses()[a].facts[n];
                let package = g.label.rsplit('/').next().unwrap_or_default();
                let key = match g.basis {
                    "java_package"
                        if fact.parent.is_none()
                            && super::type_kind(&fact.kind)
                            && fact.name.len() <= 512 =>
                    {
                        ("java", format!("{package}.{}", fact.name))
                    }
                    "csharp_source_context" if fact.kind == "namespace" => {
                        ("csharp", package.to_string())
                    }
                    _ => continue,
                };
                let declaration = (key.0 == "java").then_some(d.member);
                names
                    .0
                    .entry(key)
                    .and_modify(|entry| {
                        if let Some(hit) = entry {
                            if hit.group == d.group {
                                hit.declaration = None;
                            } else {
                                *entry = None;
                            }
                        }
                    })
                    .or_insert(Some(NamespaceMatch {
                        group: d.group,
                        declaration,
                    }));
            }
        }
        names
    }

    fn visit(
        &self,
        language: &str,
        tree: &tree_sitter::Tree,
        text: &str,
        mut visit: impl FnMut(Range<usize>, Option<NamespaceMatch>),
    ) -> bool {
        let root = tree.root_node();
        for (count, node) in directives(root).enumerate() {
            if count >= 128 {
                return false;
            }
            let mut cursor = node.walk();
            let mut named = node.named_children(&mut cursor).filter(|n| !n.is_extra());
            let mut span = node.byte_range();
            let mut target = None;
            if let Some(name) = named.next()
                && named.next().is_none()
                && !node.has_error()
                && matches!(
                    name.kind(),
                    "scoped_identifier" | "qualified_name" | "identifier"
                )
                && name.byte_range().len() <= 512
                && !node
                    .children(&mut node.walk())
                    .any(|n| n.kind() == "static")
            {
                span = name.byte_range();
                target = self
                    .0
                    .get(&(language, text[span.clone()].into()))
                    .copied()
                    .flatten();
            }
            visit(span, target);
        }
        !root.has_error()
    }
}

fn go_package(doc: &Document) -> Option<(&str, &str)> {
    let directory = doc.path().rsplit_once('/').map_or("", |(dir, _)| dir);
    Some((directory, crate::go_module::package_name(doc)?))
}

pub(super) fn collect(
    snapshot: &Snapshot,
    files: &[File],
    groups: &mut Groups,
    links: &mut Links,
    coverage: &mut Coverage,
    by_declaration: bool,
    inventory: &mut super::boundaries::Inventory<'_>,
) -> Result<()> {
    let paths: BTreeMap<_, _> = files
        .iter()
        .filter(|file| file.whole)
        .map(|file| {
            (
                file.doc.path(),
                (file, file.base.or_else(|| file.single_group())),
            )
        })
        .collect();
    let names = Namespaces::new(files, groups);
    // Go path resolution returns a representative file. The chosen roots may
    // contain a different file from that same package.
    let packages: BTreeMap<_, _> = files
        .iter()
        .filter_map(|file| {
            let group = file.base?;
            if groups.entries[group].basis != "go_package" || file.doc.path().ends_with("_test.go")
            {
                return None;
            }
            Some((go_package(file.doc)?, group))
        })
        .collect();
    let mut remaining = BYTES;
    let mut references = SourceReferences::new(snapshot);
    let mut parser = tree_sitter::Parser::new();
    // Keep the original import budget available to whole files first.
    for file in files
        .iter()
        .filter(|file| file.whole)
        .chain(files.iter().filter(|file| !file.whole))
    {
        let doc = file.doc;
        let module_entry = inventory.filename_entry(file, groups)?;
        let include_imports = file.whole && !by_declaration;
        let Some(text) = doc
            .resident_source()
            .filter(|s| s.len() <= FILE_BYTES && s.len() <= remaining)
        else {
            coverage.imports_limited += usize::from(include_imports);
            coverage.boundaries_limited += 1;
            continue;
        };
        let Some(language) = doc.classification().assigned_language() else {
            continue;
        };
        remaining -= text.len();
        let Some(tree) = source_grammar(doc)
            .and_then(|grammar| parser.set_language(&grammar).ok())
            .and_then(|()| parser.parse(text, None))
        else {
            coverage.imports_limited += usize::from(include_imports);
            coverage.boundaries_limited += 1;
            continue;
        };
        inventory.scan(file, groups, &tree, text, language, module_entry)?;
        if !include_imports {
            continue;
        }
        let mut found = Vec::new();
        let complete = if matches!(language, "java" | "csharp") {
            names.visit(language, &tree, text, |span, to| {
                found.push((
                    "import",
                    "Written import or using directive, captured name match",
                    span,
                    Ok(to.map(|hit| hit.group)),
                    None,
                    to.and_then(|hit| hit.declaration),
                ))
            })
        } else {
            references.visit(doc, &tree, text, |kind, span, path| {
                let destination = if kind == Kind::GoImport {
                    Ok(path.and_then(|p| {
                        packages
                            .get(&go_package(snapshot.file_by_path(p)?)?)
                            .copied()
                    }))
                } else {
                    path.and_then(|p| paths.get(p))
                        .map(|(target, group)| match group {
                            Some(id) => Ok(*id),
                            None => target.context(groups),
                        })
                        .transpose()
                };
                // A representative Go source file cannot stand in for a whole package.
                let target_file = path
                    .filter(|_| kind != Kind::GoImport)
                    .and_then(|p| paths.get(p))
                    .map(|(f, _)| f.index);
                found.push((
                    labels(kind),
                    kind.label(),
                    span,
                    destination,
                    target_file,
                    None,
                ))
            })
        };
        coverage.imports_limited += usize::from(!complete);
        for (kind, explanation, span, to, target_file, target) in found {
            let Some(raw) = text.get(span.clone()).filter(|s| !s.is_empty()) else {
                continue;
            };
            let spelling = if raw.len() <= 512 {
                raw.into()
            } else {
                "Long reference".into()
            };
            let from = if language == "csharp" {
                enclosing_namespace(file, span.start).or_else(|| file.single_group())
            } else {
                file.base
            };
            links.add(
                match from {
                    Some(id) => id,
                    None => file.context(groups)?,
                },
                to?,
                kind,
                explanation,
                Occurrence {
                    target_file,
                    caller: None,
                    alternatives: vec![],
                    additional: 0,
                    classified: false,
                    doc: file.index,
                    span,
                    spelling,
                    terminal: None,
                    target,
                },
            )?;
        }
    }
    Ok(())
}
