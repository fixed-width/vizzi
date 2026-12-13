//! Candidate entry files. An entry point says nothing about deployment or traffic.
use super::{
    Document, Error, Evidence, Graph, Info, Input, Node, Provider, Reason, Scope, Site, Snapshot,
    coverage,
    implementation::{source_language, target},
    relative_file,
};
use crate::policy::is_manifest;
use std::collections::BTreeMap;

pub(super) struct Programs;
const PARTIAL: Reason = Reason::new(
    "program_partial",
    "Incomplete source syntax",
    "Syntax recovery can hide entry points. Use Open application to inspect the file directly.",
);
const PROJECT: Reason = Reason::new(
    "project_metadata",
    "Unreadable project metadata",
    "Check the Cargo or package manifest and its literal binary paths.",
);
const MISSING: Reason = Reason::new(
    "program_source",
    "Entry file unavailable",
    "Check that the declared path points to captured, readable source.",
);
const LIMIT: Reason = Reason::new(
    "program_limit",
    "Manifest search limited",
    "Narrow the capture to examine up to 512 binary manifests or 4 MiB of metadata.",
);

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or((".", path))
}
fn partial(doc: &Document) -> bool {
    doc.analyses()
        .iter()
        .any(|a| a.coverage != crate::model::Coverage::Syntax)
}

fn entry(doc: &Document) -> Option<&'static str> {
    target(doc).or_else(|| {
        doc.analyses()
            .iter()
            .any(|a| a.entry_candidate_line.is_some())
            .then_some("Entry signature · body needs syntax recovery")
    })
}

fn test_path(path: &str) -> bool {
    path.split('/').any(|part| {
        matches!(part, "test" | "tests" | "spec" | "__tests__" | "fixtures")
            || part.starts_with("test_")
            || part.contains("_test.")
            || part.contains(".test.")
            || part.contains(".spec.")
    })
}

struct Binary {
    path: String,
    span: std::ops::Range<usize>,
}

fn binaries(manifest: &str, text: &str) -> Option<Vec<Binary>> {
    if manifest == "Cargo.toml" {
        #[derive(serde::Deserialize)]
        struct Cargo {
            #[serde(default)]
            bin: Vec<Target>,
        }
        #[derive(serde::Deserialize)]
        struct Target {
            path: Option<toml::Spanned<String>>,
        }
        return Some(
            toml::from_str::<Cargo>(text)
                .ok()?
                .bin
                .into_iter()
                .filter_map(|target| target.path)
                .map(|path| Binary {
                    span: path.span(),
                    path: path.into_inner(),
                })
                .collect(),
        );
    }
    // package.json is strict JSON. Preserve byte offsets of the actual
    // values even when a string is escaped or occurs elsewhere in the file.
    let options = jsonc_parser::ParseOptions {
        allow_comments: false,
        allow_loose_object_property_names: false,
        allow_trailing_commas: false,
        allow_missing_commas: false,
        allow_single_quoted_strings: false,
        allow_hexadecimal_numbers: false,
        allow_unary_plus_numbers: false,
        allow_bare_decimal_point_numbers: false,
        allow_non_finite_numbers: false,
        allow_extended_string_escapes: false,
    };
    let package = jsonc_parser::parse_to_ast(text, &Default::default(), &options)
        .ok()?
        .value?;
    let Some(bin) = package.as_object()?.get("bin") else {
        return Some(vec![]);
    };
    let binary = |s: &jsonc_parser::ast::StringLit<'_>| Binary {
        path: s.value.to_string(),
        span: s.range.start..s.range.end,
    };
    if let Some(s) = bin.value.as_string_lit() {
        return Some(vec![binary(s)]);
    }
    bin.value
        .as_object()?
        .properties
        .iter()
        .map(|prop| prop.value.as_string_lit().map(binary))
        .collect()
}

impl Provider for Programs {
    fn grouping(&self) -> Option<&'static str> {
        Some("Folder")
    }
    fn info(&self) -> Info {
        Info {
            id: "programs",
            label: "Candidate programs",
            scope_label: "Source",
            configuration: false,
            relations: &[],
            help: "Entry files from Browse, signatures with partially parsed bodies and explicit binary paths in Cargo.toml or package.json. Test paths are marked. An entry file does not establish a deployment, build or network connection.",
            empty: "No entry files or project manifests found. Open application to choose captured source manually.",
        }
    }
    fn scopes<'a>(&self, snapshot: &'a Snapshot) -> Vec<Scope<'a>> {
        let docs: Vec<_> = snapshot
            .documents()
            .iter()
            .filter(|doc| entry(doc).is_some() || is_manifest(split(doc.path()).1) || partial(doc))
            .map(AsRef::as_ref)
            .collect();
        if docs.is_empty() {
            vec![]
        } else {
            vec![Scope::new("workspace", "Workspace programs", docs)]
        }
    }
    fn discover(&self, input: Input<'_>) -> Result<Graph, Error> {
        let mut graph = input.graph();
        let mut projects = BTreeMap::new();
        let mut remaining = 4 * 1024 * 1024;
        let mut count = 0;
        for &doc in &input.scope.documents {
            let (dir, name) = split(doc.path());
            if partial(doc) {
                input.coverage.record(PARTIAL, doc, None);
            }

            if let Some(basis) = entry(doc) {
                if source_language(doc).is_some() && doc.captured().line_count() > 0 {
                    suggest(&mut graph, doc, basis, None)?;
                } else {
                    input.coverage.record(MISSING, doc, None)
                }
                continue;
            }
            if !is_manifest(name) {
                continue;
            }
            if doc.captured().line_count() > 0 {
                projects.entry(dir).or_insert(doc);
            }
            if !matches!(name, "Cargo.toml" | "package.json") {
                continue;
            }
            count += 1;
            let size = doc.captured().len();
            if count > 512 || size > remaining {
                input.coverage.record(LIMIT, doc, None);
                continue;
            }
            if size > 1024 * 1024 {
                input.coverage.record(coverage::FILE_SIZE, doc, None);
                continue;
            }
            remaining -= size;
            let Some(text) = doc.captured().read_text(1024 * 1024)? else {
                input.coverage.record(coverage::ENCODING, doc, None);
                continue;
            };
            let Some(paths) = binaries(name, &text) else {
                input.coverage.record(PROJECT, doc, None);
                continue;
            };
            for binary in paths {
                let line = doc.lines(&binary.span).start;
                let file = relative_file(doc.path(), &binary.path)
                    .and_then(|path| input.snapshot.file_by_path(&path))
                    .filter(|d| source_language(d).is_some() && d.captured().line_count() > 0);
                if let Some(file) = file {
                    suggest(
                        &mut graph,
                        file,
                        "Declared binary path",
                        Some(Site::at(doc, line)),
                    )?;
                } else {
                    graph.unresolved += 1;
                    input.coverage.record(MISSING, doc, Some(line));
                }
            }
        }
        for node in graph.nodes.values_mut().filter(|n| n.evidence.is_empty()) {
            let mut dir = split(&node.source.path).0;
            loop {
                if let Some(project) = projects.get(dir) {
                    node.evidence.push(Evidence {
                        label: "Nearby project manifest",
                        site: Site::at(project, 1),
                    });
                    break;
                }
                if dir == "." {
                    break;
                }
                dir = split(dir).0;
            }
        }
        graph.omissions = input.coverage.total();
        Ok(graph)
    }
}

fn suggest(
    graph: &mut Graph,
    file: &Document,
    basis: &'static str,
    manifest: Option<Site>,
) -> Result<(), Error> {
    let path = file.path();
    if !graph.nodes.contains_key(path) {
        let (folder, name) = split(path);
        let mut node = Node::new(
            if test_path(path) {
                "Test candidate"
            } else {
                "Program candidate"
            },
            name,
            file,
            1,
        );
        if let Some(line) = file.analyses().iter().find_map(|a| a.entry_candidate_line) {
            node.source.line = line;
        }
        node.context = Some(folder.into());
        node.suggest_file = true;
        graph.add_node(path, node)?;
    }
    let node = graph.nodes.get_mut(path).unwrap();
    if manifest.is_none() || node.root_reason.is_none() {
        node.root_reason = Some(basis)
    }
    // Each manifest is visited once and paths are in source order.
    if let Some(site) = manifest
        && !node
            .evidence
            .last()
            .is_some_and(|e| e.site.file == site.file && e.site.line == site.line)
    {
        node.evidence.push(Evidence { label: basis, site });
    }
    Ok(())
}
