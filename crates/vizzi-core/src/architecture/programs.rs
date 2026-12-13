//! Entry points are implementation hints. Never turn an executable into a service.
use super::{
    Document, Evidence, Site, Snapshot,
    implementation::{source_language, target},
    relative_file,
};
use crate::policy::is_manifest;
use std::collections::BTreeMap;

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or((".", path))
}

pub(super) fn entry(doc: &Document) -> Option<&'static str> {
    target(doc).or_else(|| {
        doc.analyses()
            .iter()
            .any(|a| a.entry_candidate_line.is_some())
            .then_some("Entry signature · body needs syntax recovery")
    })
}

// Hints apply to the relative path. They never remove a file from capture.
pub(super) fn support(path: &str) -> Option<&'static str> {
    for original in path.split('/') {
        let normalized = original.to_ascii_lowercase();
        let part = normalized.as_str();
        let stem = original.rsplit_once('.').map_or(original, |(n, _)| n);
        let lower_stem = normalized.rsplit_once('.').map_or(part, |(name, _)| name);
        if matches!(lower_stem, "test" | "tests" | "spec" | "specs")
            || stem
                .strip_prefix("Test")
                .is_some_and(|rest| rest.starts_with(char::is_uppercase))
            || stem.ends_with("Test")
            || stem.ends_with("Tests")
            || stem.ends_with("Spec")
            || matches!(
                part,
                "__tests__" | "fixtures" | "__fixtures__" | "testdata" | "testing"
            )
            || part.starts_with("test_")
            || part.contains("_test.")
            || part.contains(".test.")
            || part.contains(".spec.")
            || part.contains("_spec.")
        {
            return Some("Test");
        }
        if matches!(
            lower_stem,
            "examples" | "example" | "samples" | "sample" | "tutorials" | "docs" | "demos" | "demo"
        ) {
            return Some("Example or documentation");
        }
        if matches!(
            part,
            "build.rs"
                | "benches"
                | "benchmarks"
                | "scripts"
                | "tools"
                | "perf"
                | "bench"
                | "experiments"
        ) || part.ends_with("-perf")
        {
            return Some("Build or development tool");
        }
    }
    None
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

#[derive(Default)]
pub(super) struct Manifests<'a> {
    pub omissions: usize,
    pub paths: BTreeMap<String, Vec<Evidence>>,
    projects: BTreeMap<&'a str, &'a Document>,
}

impl<'a> Manifests<'a> {
    pub fn read(snapshot: &'a Snapshot) -> Result<Self, &'static str> {
        let mut index = Self::default();
        let mut remaining = 4 * 1024 * 1024;
        let mut count = 0;
        for doc in snapshot.documents() {
            let (dir, name) = split(doc.path());
            if !is_manifest(name) {
                continue;
            }
            if doc.captured().line_count() > 0 {
                index.projects.entry(dir).or_insert(doc);
            }
            if !matches!(name, "Cargo.toml" | "package.json") {
                continue;
            }
            count += 1;
            let size = doc.captured().len();
            if count > 512 || size > remaining || size > 1024 * 1024 {
                index.omissions += 1;
                continue;
            }
            remaining -= size;
            let text = doc
                .captured()
                .read_text(1024 * 1024)
                .map_err(|_| "Cannot read the captured manifest")?;
            let Some(entries) = text.as_deref().and_then(|text| binaries(name, text)) else {
                index.omissions += 1;
                continue;
            };
            for binary in entries {
                let Some(path) = relative_file(doc.path(), &binary.path).filter(|path| {
                    snapshot
                        .file_by_path(path)
                        .is_some_and(|doc| source_language(doc).is_some())
                }) else {
                    index.omissions += 1;
                    continue;
                };
                let line = doc.lines(&binary.span).start;
                let origins = index.paths.entry(path).or_default();
                if origins
                    .last()
                    .is_some_and(|e| e.site.file == *doc.id() && e.site.line == line)
                {
                    continue;
                }
                if origins.len() >= 16 {
                    index.omissions += 1;
                    continue;
                }
                origins.push(Evidence {
                    label: "Declared binary path",
                    site: Site::at(doc, line),
                });
            }
        }
        Ok(index)
    }

    pub fn evidence(&self, path: &str) -> Vec<Evidence> {
        if let Some(items) = self.paths.get(path) {
            return items.clone();
        }
        let mut dir = split(path).0;
        loop {
            if let Some(doc) = self.projects.get(dir) {
                return vec![Evidence {
                    label: "Nearby project manifest",
                    site: Site::at(doc, 1),
                }];
            }
            if dir == "." {
                return vec![];
            }
            dir = split(dir).0;
        }
    }
}
