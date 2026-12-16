use super::*;
use crate::{
    analysis::LanguageAdapter,
    csharp::CSharpAdapter,
    model::{Document, WorkspaceId, fixture_snapshot},
    policy::{PolicyConfig, Provenance, SourcePolicy},
};
use std::{
    cell::Cell,
    sync::{Arc, atomic::Ordering},
};

fn snapshot(files: &[(&str, &str, &str)]) -> Snapshot {
    let workspace = WorkspaceId::derive(&[b"matrix"]);
    let documents = files
        .iter()
        .map(|&(path, language, source)| {
            Arc::new(
                Document::capture(
                    workspace.clone(),
                    path.into(),
                    source.as_bytes(),
                    vec![],
                    Classification::Assigned {
                        language: language.into(),
                        provenance: Provenance::Extension {
                            extension: "fixture".into(),
                        },
                    },
                )
                .unwrap(),
            )
        })
        .collect();
    fixture_snapshot(workspace, documents).unwrap()
}

#[test]
fn a_scan_checkpoint_reuses_unchanged_files_and_resolves_them_against_the_new_capture() {
    let first = snapshot(&[("app.ts", "typescript", "import './target.ts';")]);
    let projector = MatrixProjector::default();
    assert!(
        projector
            .project(&first, ".", 0, None)
            .unwrap()
            .cells
            .is_empty()
    );
    let checkpoint = serde_json::to_vec(&projector.take_scan_checkpoint().unwrap()).unwrap();

    let second = snapshot(&[
        ("app.ts", "typescript", "import './target.ts';"),
        ("target.ts", "typescript", "export const value = 1;"),
    ]);
    let reopened = MatrixProjector::default();
    reopened.restore_scans(serde_json::from_slice(&checkpoint).unwrap());
    let restored = reopened.project(&second, ".", 0, None).unwrap();
    assert_eq!(reopened.scans.parses.load(Ordering::Relaxed), 1);
    assert_eq!(restored.cells.len(), 1);
    assert_eq!(
        serde_json::to_value(restored).unwrap(),
        serde_json::to_value(project(&second, ".", 0).unwrap()).unwrap()
    );
}

#[test]
fn dependency_matrix_cancels_lexical_admission_before_parsing() {
    let source = snapshot(&[
        ("app.ts", "typescript", "import './target.ts';"),
        ("target.ts", "typescript", "export const value = 1;"),
    ]);
    let projector = MatrixProjector::default();
    let cancelled = || projector.scans.admission_text_reads.load(Ordering::Relaxed) >= 1;
    assert!(
        projector
            .project_cancellable(&source, ".", 0, None, &cancelled)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        projector.scans.admission_text_reads.load(Ordering::Relaxed),
        1
    );
    assert_eq!(projector.scans.parses.load(Ordering::Relaxed), 0);
}

#[test]
fn dependency_matrix_retries_a_file_after_cancelling_its_parse() {
    let text = format!("import './target.ts';\n{}", "let value = 0;\n".repeat(4096));
    let source = snapshot(&[
        ("app.ts", "typescript", &text),
        ("target.ts", "typescript", "export const value = 1;"),
    ]);
    let projector = MatrixProjector::default();
    let fired = Cell::new(false);
    let cancelled = || projector.scans.parses.load(Ordering::Relaxed) == 1 && !fired.replace(true);
    assert!(
        projector
            .project_cancellable(&source, ".", 0, None, &cancelled)
            .unwrap()
            .is_none()
    );
    assert!(fired.get());
    assert_eq!(projector.scans.parses.load(Ordering::Relaxed), 1);

    let retried = projector.project(&source, ".", 0, None).unwrap();
    let fresh = project(&source, ".", 0).unwrap();
    assert_eq!(projector.scans.parses.load(Ordering::Relaxed), 3);
    assert_eq!(
        serde_json::to_value(retried).unwrap(),
        serde_json::to_value(fresh).unwrap()
    );
}

#[test]
fn dependency_matrix_cancels_after_an_active_lookup_returns() {
    struct LookupFixture<'a> {
        cancel_on_lookup: Option<&'a Cell<bool>>,
        lookups: usize,
    }

    impl SemanticResolver for LookupFixture<'_> {
        fn supports(&self, doc: &Document) -> bool {
            doc.path() == "app.ts"
        }

        fn resolve(&mut self, _: &Document, _: usize) -> SemanticTarget {
            self.lookups += 1;
            if let Some(flag) = self.cancel_on_lookup {
                flag.set(true);
            }
            SemanticTarget::Unmatched
        }
    }

    let source = snapshot(&[
        ("app.ts", "typescript", "import './a.ts'; import './b.ts';"),
        ("a.ts", "typescript", ""),
        ("b.ts", "typescript", ""),
    ]);
    let projector = MatrixProjector::default();
    let cancelled = Cell::new(false);
    let mut interrupted = LookupFixture {
        cancel_on_lookup: Some(&cancelled),
        lookups: 0,
    };
    assert!(
        projector
            .project_cancellable(&source, ".", 0, Some(&mut interrupted), &|| cancelled.get())
            .unwrap()
            .is_none()
    );
    assert_eq!(interrupted.lookups, 1);

    let mut ready = LookupFixture {
        cancel_on_lookup: None,
        lookups: 0,
    };
    let view = projector
        .project(&source, ".", 0, Some(&mut ready))
        .unwrap();
    assert_eq!(ready.lookups, 2);
    assert_eq!(view.cells.len(), 2);
}

#[test]
fn dependency_matrix_reuses_unchanged_references_after_a_saved_edit() {
    let input = "mod target;\n";
    let before = snapshot(&[("src/lib.rs", "rust", input)]);
    let after = snapshot(&[("src/lib.rs", "rust", input), ("src/target.rs", "rust", "")]);
    let projector = MatrixProjector::default();

    let original = projector.project(&before, ".", 0, None).unwrap();
    assert!(original.cells.is_empty());
    let updated = projector.project(&after, "src", 0, None).unwrap();
    let fresh = project(&after, "src", 0).unwrap();
    assert_eq!(updated.cells[0].evidence[0].target, "src/target.rs");
    assert_eq!(
        serde_json::to_value(updated).unwrap(),
        serde_json::to_value(fresh).unwrap()
    );
    assert_eq!(
        projector
            .scans
            .parses
            .load(std::sync::atomic::Ordering::Relaxed),
        2
    );
}

#[test]
fn dependency_matrix_reuses_available_scans_on_an_overfull_page() {
    let references = "mod dependency;\n".repeat(128);
    let sources: Vec<_> = (0..MAX_PARSED_FILES)
        .map(|i| {
            (
                format!("src/file{i:04}.rs"),
                format!("// {i}\n{references}"),
            )
        })
        .collect();
    let inputs: Vec<_> = sources
        .iter()
        .map(|(path, text)| (path.as_str(), "rust", text.as_str()))
        .collect();
    let source = snapshot(&inputs);
    let projector = MatrixProjector::default();

    let cold = projector.project(&source, ".", 0, None).unwrap();
    assert_eq!(projector.scans.parses.load(Ordering::Relaxed), inputs.len());
    let warm = projector.project(&source, ".", 0, None).unwrap();
    let reparsed = projector.scans.parses.load(Ordering::Relaxed) - inputs.len();
    assert!(reparsed > 0, "the page must exceed the cache budget");
    assert!(reparsed < inputs.len(), "all source files were reparsed");
    assert_eq!(
        serde_json::to_value(warm).unwrap(),
        serde_json::to_value(cold).unwrap()
    );
}

#[test]
fn dependency_matrix_skips_oversized_source_before_lexical_text_access() {
    let oversized = " ".repeat(MAX_FILE_BYTES + 1);
    let source = snapshot(&[("large.rs", "rust", &oversized)]);
    let projector = MatrixProjector::default();

    let matrix = projector.project(&source, ".", 0, None).unwrap();
    assert_eq!(matrix.coverage["rust"].file_size_limited, 1);
    assert_eq!(
        projector.scans.admission_text_reads.load(Ordering::Relaxed),
        0
    );
}

#[test]
fn dependency_matrix_distinguishes_grammars_for_identical_source_bytes() {
    let input = "import './target.ts';\n";
    let rust = snapshot(&[("src/lib.rs", "rust", input)]);
    let script = snapshot(&[
        ("src/lib.ts", "typescript", input),
        ("src/target.ts", "typescript", ""),
    ]);
    let projector = MatrixProjector::default();
    assert!(
        projector
            .project(&rust, ".", 0, None)
            .unwrap()
            .cells
            .is_empty()
    );
    let view = projector.project(&script, "src", 0, None).unwrap();
    assert_eq!(view.cells[0].evidence[0].target, "src/target.ts");
}

#[test]
fn dependency_matrix_shares_the_parse_between_lexical_and_semantic_scans() {
    let source = snapshot(&[
        ("src/lib.rs", "rust", "mod target;\n"),
        ("src/target.rs", "rust", ""),
    ]);
    let projector = MatrixProjector::default();
    let resolved = projector
        .project(
            &source,
            "src",
            0,
            Some(&mut RepositoryTarget("src/target.rs")),
        )
        .unwrap();
    assert_eq!(resolved.cells[0].count, 1);
    assert_eq!(resolved.cells[0].evidence[0].kind, Kind::ResolvedImport);
    assert_eq!(
        projector
            .scans
            .parses
            .load(std::sync::atomic::Ordering::Relaxed),
        2
    );

    let lexical = projector.project(&source, "src", 0, None).unwrap();
    assert_eq!(lexical.cells[0].count, 1);
    assert_eq!(lexical.cells[0].evidence[0].kind, Kind::RustModule);
    assert_eq!(
        projector
            .scans
            .parses
            .load(std::sync::atomic::Ordering::Relaxed),
        2
    );
}

#[test]
fn dependency_matrix_preserves_direction_and_source_across_languages() {
    let source = snapshot(&[
        (
            "bridge/client.ts",
            "typescript",
            "// view\nimport '../native/plugin.c';\n",
        ),
        (
            "native/plugin.c",
            "c",
            "#include \"../bridge/bridge.h\"\n#include <system.h>\n",
        ),
        ("bridge/bridge.h", "c", ""),
        ("native/system.h", "c", ""),
        ("other/App.java", "java", "package demo;"),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    let labels: Vec<_> = matrix.axes.iter().map(|axis| axis.label).collect();
    assert_eq!(labels, ["bridge", "native", "other"]);
    assert_eq!(matrix.cells.len(), 2);
    let cell = &matrix.cells[0];
    assert_eq!(
        (cell.row, cell.column, cell.count, cell.cycle),
        (0, 1, 1, true)
    );
    let evidence = &cell.evidence[0];
    let doc = source.file_by_path("bridge/client.ts").unwrap();
    assert_eq!(evidence.source, doc.path());
    assert_eq!(evidence.target, "native/plugin.c");
    assert_eq!(evidence.file, doc.id());
    assert_eq!(evidence.version, doc.version());
    assert_eq!(evidence.line, 2);
    assert_eq!(evidence.kind, Kind::EcmaImport);
    assert_eq!(matrix.cells[1].evidence[0].kind, Kind::QuotedInclude);
    assert_eq!(matrix.coverage["java"].unsupported, 1);
    assert_eq!(matrix.coverage["c"].unmatched, 1);
    let native = project(&source, "native", 0).unwrap();
    assert!(native.cells.is_empty());
    assert_eq!(native.coverage["c"].outside, 1);
}

#[test]
fn dependency_matrix_distinguishes_browse_only_files_from_unsupported_source() {
    let workspace = WorkspaceId::derive(&[b"matrix"]);
    let policy = SourcePolicy::new(PolicyConfig::default(), std::iter::empty()).unwrap();
    let documents = ["Cargo.toml", "README.md", "bridge.h", "data.json"]
        .into_iter()
        .map(|path| {
            Arc::new(
                Document::capture(
                    workspace.clone(),
                    path.into(),
                    b"",
                    vec![],
                    policy.classify(path).unwrap().unwrap(),
                )
                .unwrap(),
            )
        })
        .collect();
    let source = fixture_snapshot(workspace, documents).unwrap();
    let view = project(&source, ".", 0).unwrap();
    assert_eq!(view.axes.len(), 4);
    assert_eq!(view.coverage["cargo"].browse_only, 1);
    assert_eq!(view.coverage["json"].browse_only, 1);
    assert_eq!(view.coverage["unassigned"].browse_only, 1);
    assert_eq!(view.coverage["unassigned"].unsupported, 1);
    assert_eq!(
        view.coverage.values().map(|c| c.unsupported).sum::<usize>(),
        1
    );
}

#[test]
fn dependency_matrix_surfaces_ambiguous_modules_and_unmatched_paths() {
    let source = snapshot(&[
        ("py/__init__.py", "python", ""),
        (
            "py/app.py",
            "python",
            "from .util import f\nfrom .missing import f\n",
        ),
        ("py/util.py", "python", ""),
        ("py/util/__init__.py", "python", ""),
        (
            "rb/main.rb",
            "ruby",
            "require_relative 'part'\nthing.require_relative('part')\n",
        ),
        ("rb/part.rb", "ruby", ""),
        (
            "rs/lib.rs",
            "rust",
            "mod a;\n#[path=\"custom.rs\"] mod explicit;\ninclude!(r\"piece.rs\");\nmod clash;\n",
        ),
        ("rs/a.rs", "rust", ""),
        ("rs/custom.rs", "rust", ""),
        ("rs/piece.rs", "rust", ""),
        ("rs/clash.rs", "rust", ""),
        ("rs/lib/clash.rs", "rust", ""),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    assert_eq!(matrix.coverage["python"].unmatched, 1);
    assert_eq!(matrix.coverage["python"].ambiguous, 1);
    assert_eq!(matrix.coverage["rust"].ambiguous, 1);
    assert_eq!(matrix.cells.len(), 2);
    assert_eq!(matrix.cells[0].evidence[0].kind, Kind::RubyRelative);
    let rust = &matrix.cells[1];
    assert_eq!((rust.count, rust.cycle), (3, false));
    assert_eq!(
        rust.evidence
            .iter()
            .map(|e| (e.target.as_ref(), e.kind))
            .collect::<Vec<_>>(),
        [
            ("rs/a.rs", Kind::RustModule),
            ("rs/custom.rs", Kind::RustModule),
            ("rs/piece.rs", Kind::RustInclude)
        ]
    );
}

#[test]
fn dependency_matrix_orders_cycle_components_after_their_dependencies() {
    let source = snapshot(&[
        ("0.js", "javascript", ""),
        ("a.js", "javascript", "import './b.js';"),
        ("b.js", "javascript", "export * from './c.js';"),
        ("c.js", "javascript", "import './a.js'; import './d.js';"),
        ("d.js", "javascript", ""),
        ("z.js", "javascript", ""),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    assert_eq!(matrix.order, [0, 4, 1, 2, 3, 5]);
    let cyclic: Vec<_> = matrix
        .cells
        .iter()
        .filter(|cell| cell.cycle)
        .map(|cell| (cell.row, cell.column))
        .collect();
    assert_eq!(cyclic, [(1, 2), (2, 3), (3, 1)]);
    assert_eq!(matrix.cells[1].kinds[&Kind::EcmaExport], 1);
}

#[test]
fn dependency_matrix_paginates_siblings_and_counts_matches_beyond_the_page() {
    let paths: Vec<_> = (0..35).map(|i| format!("folder{i:02}/item.js")).collect();
    let mut inputs: Vec<_> = paths
        .iter()
        .map(|p| (p.as_str(), "javascript", ""))
        .collect();
    inputs[0].2 = "import '../folder34/item.js';";
    inputs[34].2 = "import '../folder00/item.js';";
    inputs.push(("folder00.info", "metadata", ""));
    inputs.push(("folder00/other.js", "javascript", "import './item.js';"));
    let source = snapshot(&inputs);
    let first = project(&source, ".", 0).unwrap();
    assert_eq!(
        (first.axes.len(), first.total, first.axes[1].label),
        (32, 36, "folder00")
    );
    assert_eq!(first.cells[0].row, 1);
    assert_eq!(first.cells[0].column, 1);
    assert_eq!(first.coverage["javascript"].outside, 1);
    let last = project(&source, ".", usize::MAX).unwrap();
    assert_eq!((last.offset, last.axes.len()), (32, 4));
    assert_eq!(last.coverage["javascript"].outside, 1);
    assert!(project(&source, "../folder00", 0).is_err());
    assert!(project(&source, "absent", 0).is_err());
}

#[test]
fn dependency_matrix_reports_partial_and_skipped_with_bounded_samples() {
    let repeated = "import './target.ts';\n".repeat(141);
    let oversized = " ".repeat(256 * 1024 + 1);
    let source = snapshot(&[
        ("importer.ts", "typescript", &repeated),
        (
            "invalid.ts",
            "typescript",
            "import './target.ts';\nfunction {",
        ),
        ("oversized.ts", "typescript", &oversized),
        ("target.ts", "typescript", ""),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    let coverage = &matrix.coverage["typescript"];
    assert_eq!(
        (coverage.scanned, coverage.partial, coverage.skipped),
        (1, 2, 1)
    );
    assert_eq!(coverage.file_size_limited, 1);
    assert_eq!(coverage.syntax_reference_limited, 1);
    let repeated = &matrix.cells[0];
    assert_eq!((repeated.count, repeated.evidence.len()), (128, 12));
    assert_eq!(
        (repeated.evidence[0].line, repeated.evidence[11].line),
        (1, 12)
    );
    assert_eq!(matrix.cells[1].count, 1);
}

#[test]
fn dependency_matrix_reports_each_scan_budget_that_excludes_source() {
    let text = " ".repeat(MAX_FILE_BYTES);
    let paths: Vec<_> = (0..=MAX_SOURCE_BYTES / MAX_FILE_BYTES)
        .map(|index| format!("src/{index:02}.ts"))
        .collect();
    let inputs: Vec<_> = paths
        .iter()
        .map(|path| (path.as_str(), "typescript", text.as_str()))
        .collect();
    let source = snapshot(&inputs);
    let view = project_with_semantics(&source, ".", 0, Some(&mut FixedLookupBudget(0))).unwrap();
    let coverage = &view.coverage["typescript"];
    assert_eq!(coverage.skipped, 1);
    assert_eq!(coverage.syntax_scan_limited, 1);
    assert_eq!(coverage.semantic_scan_limited, 1);
    assert_eq!(coverage.file_size_limited, 0);
    assert_eq!(coverage.deferred, 0);
}

#[test]
fn dependency_matrix_requires_captured_python_package_context() {
    let source = snapshot(&[
        ("py/__init__.py", "python", ""),
        (
            "py/app.py",
            "python",
            "from .lib import f\nfrom . import alias\n",
        ),
        ("py/lib.py", "python", ""),
        ("bare/app.py", "python", "from .lib import f\n"),
        ("bare/lib.py", "python", ""),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    assert_eq!(matrix.coverage["python"].unmatched, 2);
    assert_eq!(matrix.cells.len(), 1);
    assert_eq!(matrix.cells[0].evidence[0].target, "py/lib.py");
    assert_eq!(matrix.cells[0].evidence[0].kind, Kind::PythonRelative);
}

#[test]
fn dependency_matrix_resolves_relative_imports_with_a_package_at_the_workspace_root() {
    let source = snapshot(&[
        ("__init__.py", "python", ""),
        (
            "entry.py",
            "python",
            "from .util import run\nfrom ..util import run\n",
        ),
        ("nested/__init__.py", "python", ""),
        (
            "nested/entry.py",
            "python",
            "from ..util import run\nfrom ...util import run\n",
        ),
        ("util.py", "python", "def run(): pass\n"),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    let evidence: Vec<_> = matrix
        .cells
        .iter()
        .flat_map(|cell| &cell.evidence)
        .map(|item| (item.source, item.target.as_ref(), item.line))
        .collect();
    assert_eq!(
        evidence,
        [
            ("entry.py", "util.py", 1),
            ("nested/entry.py", "util.py", 1)
        ]
    );
    assert_eq!(matrix.coverage["python"].unmatched, 2);
}

#[test]
fn dependency_matrix_counts_typescript_import_equals_in_both_dialects() {
    let source = snapshot(&[
        (
            "entry.ts",
            "typescript",
            "import util = require('./util.ts');\n",
        ),
        (
            "view.tsx",
            "tsx",
            "import util = require('./util.ts');\nimport dep = require('external');\n",
        ),
        ("util.ts", "typescript", ""),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    let evidence: Vec<_> = matrix
        .cells
        .iter()
        .flat_map(|cell| &cell.evidence)
        .map(|item| (item.source, item.target.as_ref(), item.kind))
        .collect();
    assert_eq!(
        evidence,
        [
            ("entry.ts", "util.ts", Kind::EcmaImport),
            ("view.tsx", "util.ts", Kind::EcmaImport)
        ]
    );
    assert_eq!(matrix.coverage["tsx"].unmatched, 1);
}

#[test]
fn dependency_matrix_honors_a_raw_rust_path_attribute_over_the_default_file() {
    let source = snapshot(&[
        ("lib.rs", "rust", "#[r#path = \"actual.rs\"] mod a;\n"),
        ("a.rs", "rust", ""),
        ("actual.rs", "rust", ""),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    assert_eq!(matrix.cells.len(), 1);
    assert_eq!(matrix.cells[0].evidence[0].target, "actual.rs");
}

#[test]
fn dependency_matrix_opens_captured_directory_names_with_tabs() {
    let source = snapshot(&[("folder\tname/entry.py", "python", "")]);
    let root = project(&source, ".", 0).unwrap();
    assert!(root.axes[0].directory);
    assert_eq!(root.axes[0].label, "folder\tname");
    let children = project(&source, root.axes[0].label, 0).unwrap();
    assert_eq!(children.axes[0].label, "entry.py");
}

#[test]
fn dependency_matrix_exposes_captured_source_for_file_axes() {
    let source = snapshot(&[("folder/entry.py", "python", "")]);
    let root = project(&source, ".", 0).unwrap();
    let directory = serde_json::to_value(&root.axes[0]).unwrap();
    assert!(directory.get("source").is_none());

    let children = project(&source, "folder", 0).unwrap();
    assert!(children.cells.is_empty());
    let file = serde_json::to_value(&children.axes[0]).unwrap();
    let doc = source.file_by_path("folder/entry.py").unwrap();
    assert_eq!(
        file["source"],
        serde_json::json!({ "file": doc.id(), "version": doc.version() })
    );
}

#[test]
fn dependency_matrix_projects_verified_java_and_csharp_types_and_calls() {
    let languages = crate::analysis::Languages::builtin().unwrap();
    let workspace = WorkspaceId::derive(&[b"semantic-matrix"]);
    let docs = [
        ("app/Main.java", "java", "import lib.Service; class Main { /* 😀 */ Service field; void start() { field.work(); new Service(); } }"),
        ("app/Main.cs", "csharp", "using Alias = Lib.Service; class Main { Service field; Missing absent; void Start() { field.Work(); new Service(); var cast = field as Service; } }"),
        ("app/Peer.java", "java", "class Peer { Service field; }"),
        ("lib/Service.java", "java", "package lib; class Service { void work() {} }"),
        ("lib/Service.cs", "csharp", "namespace Lib; class Service { void Work() {} }"),
    ].into_iter().map(|(path, language, text)| {
        let analysis = languages.select(language).unwrap().create().unwrap().analyze(text.as_bytes()).unwrap();
        Arc::new(crate::model::fixture_document(workspace.clone(), path.into(), text.as_bytes(), vec![analysis]).unwrap())
    }).collect();
    let source = fixture_snapshot(workspace, docs).unwrap();

    struct Mock;
    impl SemanticResolver for Mock {
        fn supports(&self, document: &Document) -> bool {
            matches!(
                document.classification().assigned_language(),
                Some("java" | "csharp")
            )
        }
        fn resolve(&mut self, doc: &Document, byte: usize) -> SemanticTarget {
            let tail = &doc.resident_source().unwrap()[byte..];
            let word = tail.split(|ch: char| !ch.is_alphanumeric()).next().unwrap();
            if word == "Missing" {
                return SemanticTarget::External;
            }
            if !matches!(word, "Service" | "work" | "Work") || !doc.path().starts_with("app/") {
                return SemanticTarget::Unmatched;
            }
            let extension = doc.path().rsplit_once('.').unwrap().1;
            SemanticTarget::Captured {
                path: format!("lib/Service.{extension}"),
                context: "configured-provider".into(),
            }
        }
    }
    let no_provider = project(&source, ".", 0).unwrap();
    assert_eq!(no_provider.coverage["java"].unsupported, 3);
    assert_eq!(no_provider.coverage["csharp"].unsupported, 2);
    let matrix = project_with_semantics(&source, ".", 0, Some(&mut Mock)).unwrap();
    assert_eq!(matrix.coverage["csharp"].external, 1);
    assert_eq!(matrix.cells.len(), 1);
    let cell = &matrix.cells[0];
    assert_eq!((cell.row, cell.column, cell.count), (0, 1, 10));
    assert_eq!(cell.kinds[&Kind::JavaType], 3);
    assert_eq!(cell.kinds[&Kind::CSharpType], 3);
    assert_eq!(cell.kinds[&Kind::JavaCall], 2);
    assert_eq!(cell.kinds[&Kind::CSharpCall], 2);
    assert!(
        cell.evidence
            .iter()
            .all(|item| item.semantic_context.as_deref() == Some("configured-provider"))
    );
}

#[test]
fn dependency_matrix_bounds_semantic_queries_per_file() {
    struct Deferred(usize);
    impl SemanticResolver for Deferred {
        fn supports(&self, document: &Document) -> bool {
            document.classification().assigned_language() == Some("java")
        }
        fn resolve(&mut self, _: &Document, _: usize) -> SemanticTarget {
            self.0 += 1;
            SemanticTarget::Deferred(DeferredReason::PageRequests)
        }
    }
    let text = format!("class Main {{ {} }}", "Type value;\n".repeat(257));
    let source = snapshot(&[("Main.java", "java", &text)]);
    let mut resolver = Deferred(0);
    let matrix = page_projector()
        .project(&source, ".", 0, Some(&mut resolver))
        .unwrap();
    assert_eq!(resolver.0, 256);
    assert_eq!(matrix.coverage["java"].deferred, 256);
    assert_eq!(matrix.coverage["java"].page_lookup_limited, 256);
    assert_eq!(matrix.coverage["java"].semantic_position_limited, 1);
    assert_eq!(matrix.coverage["java"].partial, 1);
    assert!(matrix.cells.is_empty());

    let projector = MatrixProjector::new(MatrixLimits {
        semantic_positions_per_file: Some(1),
        ..MatrixLimits::default()
    });
    projector
        .project(&source, ".", 0, Some(&mut resolver))
        .unwrap();
    let checkpoint = projector.take_scan_checkpoint().unwrap();
    for (limit, checked, capped) in [(257, 257, 0), (1, 1, 1), (0, 0, 1)] {
        let projector = MatrixProjector::new(MatrixLimits {
            semantic_positions_per_file: Some(limit),
            ..MatrixLimits::default()
        });
        projector.restore_scans(checkpoint.clone());
        let mut resolver = Deferred(0);
        let matrix = projector
            .project(&source, ".", 0, Some(&mut resolver))
            .unwrap();
        assert_eq!(resolver.0, checked);
        assert_eq!(matrix.coverage["java"].semantic_position_limited, capped);
        assert_eq!(projector.take_scan_checkpoint().is_none(), limit == 1);
    }
}

#[test]
fn dependency_matrix_counts_semantic_anchors_over_the_byte_limit() {
    let allowed = "é".repeat(256);
    let too_long = format!("{allowed}é");
    let caller = format!("class Caller {{\n{allowed} first;\n{too_long} second;\n}}");
    let workspace = WorkspaceId::derive(&[b"matrix"]);
    let mut analyzer = CSharpAdapter.create().unwrap();
    let policy = SourcePolicy::new(PolicyConfig::default(), ["csharp".into()]).unwrap();
    let documents = [
        ("Caller.cs", caller.as_str()),
        ("Target.cs", "class Target {}"),
    ]
    .into_iter()
    .map(|(path, text)| {
        Arc::new(
            Document::capture(
                workspace.clone(),
                path.into(),
                text.as_bytes(),
                vec![analyzer.analyze(text.as_bytes()).unwrap()],
                policy.classify(path).unwrap().unwrap(),
            )
            .unwrap(),
        )
    })
    .collect();
    let source = fixture_snapshot(workspace, documents).unwrap();
    let view =
        project_with_semantics(&source, ".", 0, Some(&mut RepositoryTarget("Target.cs"))).unwrap();
    let coverage = &view.coverage["csharp"];
    assert_eq!((coverage.scanned, coverage.partial), (1, 1));
    assert_eq!(coverage.semantic_span_limited, 1);
    assert_eq!(coverage.semantic_position_limited, 0);
    assert_eq!(coverage.deferred, 0);
    assert_eq!(view.cells[0].count, 1);
    assert_eq!(view.cells[0].evidence[0].written, allowed);
    let oversized = view
        .coverage_index
        .coverage_location(&source, CoverageReason::SemanticSpanLimit, 0)
        .unwrap();
    assert_eq!((oversized.source, oversized.line), ("Caller.cs", Some(3)));
    assert_eq!(oversized.written, None);
}

#[test]
fn semantic_files_do_not_consume_the_lexical_file_allowance() {
    struct Configured;
    impl SemanticResolver for Configured {
        fn supports(&self, document: &Document) -> bool {
            document.classification().assigned_language() == Some("java")
        }
        fn resolve(&mut self, _: &Document, _: usize) -> SemanticTarget {
            panic!("empty files have no semantic positions");
        }
    }
    let names: Vec<_> = (0..MAX_PARSED_FILES)
        .map(|index| format!("a/File{index:04}.java"))
        .collect();
    let mut files: Vec<_> = names
        .iter()
        .map(|path| (path.as_str(), "java", ""))
        .collect();
    files.extend([
        ("z/source.ts", "typescript", "import './target.ts'"),
        ("z/target.ts", "typescript", ""),
    ]);
    let source = snapshot(&files);
    let lexical = project(&source, ".", 0).unwrap();
    assert_eq!(lexical.cells[0].count, 1);
    let configured = project_with_semantics(&source, ".", 0, Some(&mut Configured)).unwrap();
    assert_eq!(configured.cells[0].count, 1);
    assert_eq!(configured.coverage["typescript"].scanned, 2);
}

#[test]
fn semantic_admission_only_considers_provider_sources_on_the_selected_page() {
    let source = snapshot(&[
        ("app/Main.java", "java", ""),
        ("outside/Other.java", "java", ""),
        ("web/Main.ts", "typescript", ""),
    ]);
    let supports = |doc: &Document| {
        doc.classification().assigned_language() == Some("java")
            && !doc.path().starts_with("outside/")
    };
    assert!(has_semantic_sources(&source, ".", 0, supports).unwrap());
    assert!(!has_semantic_sources(&source, "outside", 0, supports).unwrap());
    assert!(!has_semantic_sources(&source, "web", 0, supports).unwrap());
}

#[test]
fn configured_providers_add_cross_file_evidence_and_replace_matching_lexical_anchors() {
    let languages = crate::analysis::Languages::builtin().unwrap();
    let workspace = WorkspaceId::derive(&[b"semantic-directives"]);
    let files = [
        (
            "app/entry.rs",
            "rust",
            "use crate::dep::{service as run}; fn start() { run(); }",
        ),
        (
            "app/entry.py",
            "python",
            "from project.api import run\nfrom .target import helper\nrun()\n",
        ),
        (
            "app/entry.rb",
            "ruby",
            "require_relative 'service'\nrequire 'extra'\nWorker.run()\n",
        ),
        (
            "app/entry.c",
            "c",
            "#include \"local.h\"\nvoid start(void) { run(); }",
        ),
        (
            "app/entry.cpp",
            "cpp",
            "#include <config.h>\nvoid start() { run(); }",
        ),
        (
            "app/entry.js",
            "javascript",
            "import './local.js'; import { run } from '@app/target'; run();",
        ),
        (
            "app/entry.ts",
            "typescript",
            "export { run } from '@app/target'; run();",
        ),
        (
            "app/entry.tsx",
            "tsx",
            "import { run } from '@app/target'; run();",
        ),
        ("app/__init__.py", "python", ""),
        ("app/target.py", "python", ""),
        ("app/local.h", "c", ""),
        ("app/local.js", "javascript", ""),
        ("app/service.rb", "ruby", ""),
        ("lib/target.rs", "rust", "fn run() {}"),
    ];
    let docs = files
        .into_iter()
        .map(|(path, language, text)| {
            let analysis = languages
                .select(language)
                .unwrap()
                .create()
                .unwrap()
                .analyze(text.as_bytes())
                .unwrap();
            Arc::new(
                crate::model::fixture_document(
                    workspace.clone(),
                    path.into(),
                    text.as_bytes(),
                    vec![analysis],
                )
                .unwrap(),
            )
        })
        .collect();
    let source = fixture_snapshot(workspace, docs).unwrap();

    struct Configured;
    impl SemanticResolver for Configured {
        fn supports(&self, _: &Document) -> bool {
            true
        }
        fn resolve(&mut self, doc: &Document, byte: usize) -> SemanticTarget {
            let tail = &doc.resident_source().unwrap()[byte..];
            if tail.starts_with("./local.js") {
                return SemanticTarget::Unmatched;
            }
            SemanticTarget::Captured {
                path: "lib/target.rs".into(),
                context: "provider".into(),
            }
        }
    }

    let matrix = project_with_semantics(&source, "app", 0, Some(&mut Configured)).unwrap();
    assert_eq!(matrix.cells.len(), 1);
    assert_eq!(matrix.cells[0].evidence[0].target, "app/local.js");
    for (language, count) in [
        ("rust", 2),
        ("python", 5),
        ("ruby", 4),
        ("c", 2),
        ("cpp", 2),
        ("javascript", 2),
        ("typescript", 2),
        ("tsx", 2),
    ] {
        assert_eq!(matrix.coverage[language].outside, count, "{language}");
    }
    assert_eq!(matrix.coverage["javascript"].semantic_unmatched, 1);
    assert!(
        matrix
            .coverage_index
            .coverage_groups()
            .any(|group| group == (CoverageReason::SemanticUnmatched, 1))
    );
    let miss = matrix
        .coverage_index
        .coverage_location(&source, CoverageReason::SemanticUnmatched, 0)
        .unwrap();
    assert_eq!((miss.source, miss.line), ("app/entry.js", Some(1)));
    assert_eq!(miss.written.as_deref(), Some("'./local.js'"));
    assert!(miss.syntax_counted);
}

struct RepositoryTarget(&'static str);

impl SemanticResolver for RepositoryTarget {
    fn supports(&self, _: &Document) -> bool {
        true
    }

    fn resolve(&mut self, _: &Document, _: usize) -> SemanticTarget {
        SemanticTarget::Captured {
            path: self.0.into(),
            context: "verified".into(),
        }
    }
}

#[test]
fn c_tag_uses_query_the_provider_and_tag_declarations_do_not() {
    let source = snapshot(&[
        (
            "caller.c",
            "c",
            "struct Forward; union Declared; enum Pending; struct Defined { int a; };
             struct Widget *widget; union Value *value; enum Mode mode;
             void take(struct Param *param);",
        ),
        ("types.h", "c", ""),
    ]);
    let matrix =
        project_with_semantics(&source, ".", 0, Some(&mut RepositoryTarget("types.h"))).unwrap();
    let sites: Vec<_> = matrix
        .cells
        .iter()
        .flat_map(|cell| &cell.evidence)
        .map(|evidence| (evidence.written.as_ref(), evidence.kind))
        .collect();
    assert_eq!(
        sites,
        ["Widget", "Value", "Mode", "Param"].map(|name| (name, Kind::ResolvedType))
    );
}

#[test]
fn rust_provider_queries_nested_external_modules_and_grouped_self_imports() {
    let source = snapshot(&[
        (
            "lib.rs",
            "rust",
            "mod outer { mod inner; }\nuse crate::dep::{self as alias};",
        ),
        ("outer/inner.rs", "rust", ""),
    ]);
    assert!(project(&source, ".", 0).unwrap().cells.is_empty());
    let matrix = project_with_semantics(
        &source,
        ".",
        0,
        Some(&mut RepositoryTarget("outer/inner.rs")),
    )
    .unwrap();
    let sites: Vec<_> = matrix
        .cells
        .iter()
        .flat_map(|cell| &cell.evidence)
        .map(|evidence| (evidence.written.as_ref(), evidence.kind))
        .collect();
    assert_eq!(
        sites,
        [
            ("inner", Kind::ResolvedImport),
            ("self", Kind::ResolvedImport)
        ]
    );
}

#[test]
fn recovered_java_import_keeps_its_valid_name_and_partial_coverage() {
    assert_recovered_anchor(
        "Caller.java",
        "java",
        "import lib.Target\nclass Caller {}",
        "Target",
        Kind::JavaType,
    );
}

#[test]
fn recovered_csharp_generic_keeps_its_valid_name_and_partial_coverage() {
    assert_recovered_anchor(
        "Caller.cs",
        "csharp",
        "class Caller { Box<int,> value; }",
        "Box",
        Kind::CSharpType,
    );
}

fn assert_recovered_anchor(path: &str, language: &str, text: &str, name: &str, kind: Kind) {
    let langs = crate::analysis::Languages::builtin().unwrap();
    let analyzer = langs.select(language).unwrap();
    let workspace = WorkspaceId::derive(&[b"matrix-recovery"]);
    let documents = [(path, text), ("target", "")].map(|(path, text)| {
        let analysis = analyzer.create().unwrap().analyze(text.as_bytes()).unwrap();
        Arc::new(
            crate::model::fixture_document(
                workspace.clone(),
                path.into(),
                text.as_bytes(),
                vec![analysis],
            )
            .unwrap(),
        )
    });
    let source = fixture_snapshot(workspace, documents.into()).unwrap();
    let matrix =
        project_with_semantics(&source, ".", 0, Some(&mut RepositoryTarget("target"))).unwrap();
    let sites: Vec<_> = matrix
        .cells
        .iter()
        .flat_map(|cell| &cell.evidence)
        .map(|evidence| (evidence.written.as_ref(), evidence.kind))
        .collect();
    assert_eq!(sites, [(name, kind)]);
    assert_eq!(matrix.coverage[language].partial, 1);
    assert_eq!(matrix.coverage[language].scanned, 1);
}

#[test]
fn verified_external_targets_appear_only_as_columns() {
    let source = snapshot(&[
        (
            "app/index.ts",
            "typescript",
            "import 'widget'; import 'widget/sub'; import 'alpha';",
        ),
        ("app/support.ts", "typescript", ""),
    ]);
    struct ExternalLibraries;
    impl SemanticResolver for ExternalLibraries {
        fn supports(&self, _: &Document) -> bool {
            true
        }

        fn resolve(&mut self, doc: &Document, byte: usize) -> SemanticTarget {
            let spelling = doc.resident_source().unwrap()[byte..]
                .split('\'')
                .next()
                .unwrap();
            let (label, path) = match spelling {
                "widget" => ("widget", "index.d.ts"),
                "widget/sub" => ("widget", "sub.d.ts"),
                "alpha" => ("alpha", "index.d.ts"),
                _ => return SemanticTarget::Unmatched,
            };
            SemanticTarget::NamedExternal {
                target: ExternalTarget {
                    column: ExternalColumn {
                        id: label.into(),
                        label: label.into(),
                        version: Some("1.0".into()),
                        language: "javascript".into(),
                    },
                    path: path.into(),
                },
                context: "fixture".into(),
            }
        }
    }
    let result = project_with_semantics(&source, "app", 0, Some(&mut ExternalLibraries)).unwrap();
    assert_eq!(result.axes.len(), 2);
    assert_eq!(result.order, [0, 1]);
    assert_eq!(
        result
            .external_columns
            .iter()
            .map(|col| col.label.as_str())
            .collect::<Vec<_>>(),
        ["alpha", "widget"]
    );
    assert_eq!(
        result
            .cells
            .iter()
            .map(|cell| (cell.row, cell.column, cell.count, cell.cycle))
            .collect::<Vec<_>>(),
        [(0, 2, 1, false), (0, 3, 2, false),]
    );
    assert_eq!(result.cells[1].evidence[1].target, "sub.d.ts");
    assert_eq!(result.coverage["typescript"].external, 0);
}

#[test]
fn external_columns_have_a_separate_limit_and_keep_distinct_origin_ids() {
    let text: String = (0..66)
        .map(|index| format!("import 'package{index}';\n"))
        .collect();
    let source = snapshot(&[("index.ts", "typescript", &text)]);
    struct SeparateInstalls;
    impl SemanticResolver for SeparateInstalls {
        fn supports(&self, _: &Document) -> bool {
            true
        }

        fn resolve(&mut self, doc: &Document, byte: usize) -> SemanticTarget {
            let id = doc.resident_source().unwrap()[byte..]
                .split('\'')
                .next()
                .unwrap();
            SemanticTarget::NamedExternal {
                target: ExternalTarget {
                    column: ExternalColumn {
                        id: id.into(),
                        label: "same label".into(),
                        version: Some(
                            if id.ends_with(['1', '3', '5', '7', '9']) {
                                "2.0"
                            } else {
                                "1.0"
                            }
                            .into(),
                        ),
                        language: "javascript".into(),
                    },
                    path: "lib.js".into(),
                },
                context: "fixture".into(),
            }
        }
    }
    for (limit, shown, omitted) in [
        (0, 0, 66),
        (MatrixLimits::default().external_columns, 64, 2),
        (68, 66, 0),
    ] {
        let projector = MatrixProjector::new(MatrixLimits {
            external_columns: limit,
            ..MatrixLimits::default()
        });
        let result = projector
            .project(&source, ".", 0, Some(&mut SeparateInstalls))
            .unwrap();
        assert_eq!(result.external_columns.len(), shown);
        assert_eq!(result.cells.len(), shown);
        assert_eq!(result.coverage["typescript"].external, omitted);
        assert_eq!(
            result.coverage["typescript"].external_column_limited,
            omitted
        );
        assert_eq!(
            result
                .coverage_index
                .coverage_len(CoverageReason::ExternalColumnLimit),
            omitted
        );
        if omitted > 0 {
            let gap = result
                .coverage_index
                .coverage_location(&source, CoverageReason::ExternalColumnLimit, 0)
                .unwrap();
            assert_eq!(
                (gap.line, gap.target.as_deref()),
                (
                    Some(shown + 1),
                    Some(format!("same label 1.0 [package{shown}] / lib.js").as_str())
                )
            );
            let second = result
                .coverage_index
                .coverage_location(&source, CoverageReason::ExternalColumnLimit, 1)
                .unwrap();
            assert_eq!(
                second.target.as_deref(),
                Some(format!("same label 2.0 [package{}] / lib.js", shown + 1).as_str())
            );
            assert!(!gap.syntax_counted);
        }
        assert_eq!(result.order, [0]);
        assert!(result.cells.iter().all(|cell| !cell.cycle));
    }
}

#[test]
fn semantic_lookup_budget_reaches_imports_in_later_rows() {
    let dense: String = (0..18)
        .map(|index| format!("use package::Item{index};\n"))
        .collect();
    let source = snapshot(&[
        ("a/src/lib.rs", "rust", &dense),
        ("b/src/alpha.rs", "rust", "use unrelated::Item;"),
        (
            "b/src/lib.rs",
            "rust",
            "mod local;\nuse serde::{Deserialize, Serialize};\nuse target::Item;",
        ),
        ("target/lib.rs", "rust", "pub struct Item;"),
    ]);
    struct Limited(usize);
    impl SemanticResolver for Limited {
        fn supports(&self, _: &Document) -> bool {
            true
        }

        fn resolve(&mut self, doc: &Document, byte: usize) -> SemanticTarget {
            if self.0 == 0 {
                return SemanticTarget::Deferred(DeferredReason::PageRequests);
            }
            self.0 -= 1;
            if doc.path() == "b/src/lib.rs"
                && doc.resident_source().unwrap()[byte..].starts_with("Item")
            {
                SemanticTarget::Captured {
                    path: "target/lib.rs".into(),
                    context: "configured".into(),
                }
            } else {
                SemanticTarget::Unmatched
            }
        }
    }

    let view = project_with_semantics(&source, ".", 0, Some(&mut Limited(4))).unwrap();
    assert_eq!(view.cells.len(), 1);
    let cell = &view.cells[0];
    assert_eq!(
        (view.axes[cell.row].label, view.axes[cell.column].label),
        ("b", "target")
    );
    assert_eq!(cell.evidence[0].source, "b/src/lib.rs");
    assert_eq!(cell.evidence[0].line, 3);
    assert_eq!(cell.evidence[0].kind, Kind::ResolvedImport);
    assert!(view.coverage["rust"].deferred > 0);
}

#[test]
fn semantic_sampling_keeps_type_evidence_in_import_heavy_files() {
    let mut text: String = (0..270)
        .map(|index| format!("use package::Item{index};\n"))
        .collect();
    text.push_str("fn use_type(_: Detail) {}");
    let source = snapshot(&[("app/lib.rs", "rust", &text), ("target/lib.rs", "rust", "")]);
    let matrix = page_projector()
        .project(
            &source,
            ".",
            0,
            Some(&mut RepositoryTarget("target/lib.rs")),
        )
        .unwrap();
    assert_eq!(matrix.cells[0].count, 256);
    assert_eq!(matrix.cells[0].kinds[&Kind::ResolvedType], 1);
}

struct FixedLookupBudget(usize);

impl SemanticResolver for FixedLookupBudget {
    fn supports(&self, _: &Document) -> bool {
        true
    }

    fn resolve(&mut self, _: &Document, _: usize) -> SemanticTarget {
        if self.0 == 0 {
            return SemanticTarget::Deferred(DeferredReason::PageRequests);
        }
        self.0 -= 1;
        SemanticTarget::Captured {
            path: "target/lib.rs".into(),
            context: "fixture".into(),
        }
    }
}

#[test]
fn wide_matrix_pages_keep_type_lookups_within_the_language_budget() {
    let names: Vec<_> = (0..8).map(|i| format!("row{i}/lib.rs")).collect();
    let imports: String = (0..6).map(|i| format!("use package::Item{i};\n")).collect();
    let text = format!("{imports}fn read(_: Detail) {{}}");
    let mut files: Vec<_> = names
        .iter()
        .map(|name| (name.as_str(), "rust", text.as_str()))
        .collect();
    files.push(("target/lib.rs", "rust", ""));
    let source = snapshot(&files);
    let matrix = project_with_semantics(&source, ".", 0, Some(&mut FixedLookupBudget(48))).unwrap();
    assert_eq!(
        matrix.cells.iter().map(|cell| cell.count).sum::<usize>(),
        48
    );
    assert!(
        matrix
            .cells
            .iter()
            .any(|cell| cell.kinds.contains_key(&Kind::ResolvedType))
    );
}

#[test]
fn rust_grouped_imports_leave_room_for_later_statements_before_the_file_cap() {
    let names = (0..40)
        .map(|i| format!("Item{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    let text = format!("use package::{{{names}}};\nuse target::Wanted;");
    let source = snapshot(&[("caller.rs", "rust", &text), ("target/lib.rs", "rust", "")]);
    let view = project_with_semantics(&source, ".", 0, Some(&mut FixedLookupBudget(2))).unwrap();
    let cell = &view.cells[0];
    assert_eq!(cell.count, 2);
    assert_eq!(cell.evidence[1].written, "Wanted");
    assert_eq!(cell.evidence[1].line, 2);
}

#[test]
fn python_imports_take_one_turn_per_statement_including_aliases() {
    let source = snapshot(&[
        (
            "caller.py",
            "python",
            "from pkg import One as First, Two, Three\nimport Wanted as Reader\n",
        ),
        ("target/lib.rs", "rust", ""),
    ]);
    let view = project_with_semantics(&source, ".", 0, Some(&mut FixedLookupBudget(2))).unwrap();
    let cell = &view.cells[0];
    assert_eq!(cell.count, 2);
    assert_eq!(cell.evidence[0].written, "pkg");
    assert_eq!(cell.evidence[1].written, "Wanted");
    assert_eq!(cell.evidence[1].line, 2);
}

#[test]
fn rust_path_dependency_imports_get_an_early_lookup() {
    let source = snapshot(&[
        (
            "app/Cargo.toml",
            "cargo",
            "[package]\nname='app'\n[dependencies]\nlocal-dep={path='../target'}",
        ),
        (
            "app/src/lib.rs",
            "rust",
            "use std::fmt::Debug;\nuse local_dep::Wanted;",
        ),
        ("target/Cargo.toml", "cargo", "[package]\nname='target'"),
        ("target/lib.rs", "rust", ""),
    ]);
    let view = project_with_semantics(&source, ".", 0, Some(&mut FixedLookupBudget(1))).unwrap();
    let evidence = view.cells[0]
        .evidence
        .iter()
        .find(|item| item.kind == Kind::ResolvedImport)
        .unwrap();
    assert_eq!(evidence.written, "Wanted");
    assert_eq!(evidence.line, 2);
}

#[test]
fn repeated_semantic_projection_reuses_positions_and_resolves_again() {
    struct Resolver(usize);
    impl SemanticResolver for Resolver {
        fn supports(&self, document: &Document) -> bool {
            document.path() == "app.ts"
        }
        fn resolve(&mut self, _: &Document, _: usize) -> SemanticTarget {
            self.0 += 1;
            SemanticTarget::Captured {
                path: "target.ts".into(),
                context: self.0.to_string(),
            }
        }
    }
    let source = snapshot(&[
        ("app.ts", "typescript", "import './target.ts';"),
        ("target.ts", "typescript", ""),
    ]);
    let projector = MatrixProjector::default();
    let mut resolver = Resolver(0);
    let first = projector
        .project(&source, ".", 0, Some(&mut resolver))
        .unwrap();
    let another = snapshot(&[
        (
            "app.ts",
            "typescript",
            "import './target.ts'; const other = 2;",
        ),
        ("target.ts", "typescript", ""),
    ]);
    projector
        .project(&another, ".", 0, Some(&mut Resolver(0)))
        .unwrap();
    let parses = projector.scans.parses.load(Ordering::Relaxed);
    let second = projector
        .project(&source, ".", 0, Some(&mut resolver))
        .unwrap();
    assert_eq!(projector.scans.parses.load(Ordering::Relaxed), parses);
    assert_eq!(
        first.cells[0].evidence[0].semantic_context.as_deref(),
        Some("1")
    );
    assert_eq!(
        second.cells[0].evidence[0].semantic_context.as_deref(),
        Some("2")
    );
}

#[test]
fn cargo_path_edge_links_the_written_path_to_the_captured_manifest() {
    let source = snapshot(&[
        (
            "app/Cargo.toml",
            "cargo",
            "[package]\nname = 'app'\n[dependencies]\nrenamed = { path = '../lib', package = 'lib' }\nmissing = { path = '../absent' }\nbinary = '1'\n[target.'cfg(unix)'.build-dependencies]\nlocal = { path = '../lib' }\n",
        ),
        ("lib/Cargo.toml", "cargo", "[package]\nname = 'lib'"),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    let cell = &matrix.cells[0];
    assert_eq!((cell.row, cell.column, cell.count), (0, 1, 2));
    assert_eq!(cell.evidence[1].line, 8);
    assert_eq!(cell.evidence[0].source, "app/Cargo.toml");
    assert_eq!(cell.evidence[0].target, "lib/Cargo.toml");
    assert_eq!(cell.evidence[0].line, 4);
    assert_eq!(cell.evidence[0].written, "'../lib'");
    assert_eq!(matrix.coverage["cargo"].unmatched, 1);
}

#[test]
fn changing_cargo_dependency_names_invalidates_semantic_priority_for_unchanged_files() {
    fn with_dependency(name: &str) -> Snapshot {
        snapshot(&[
            (
                "app/Cargo.toml",
                "cargo",
                &format!("[dependencies]\n{name} = {{ path = '../target' }}"),
            ),
            (
                "app/src/lib.rs",
                "rust",
                "use std::fmt::Debug;\nuse local_dep::Wanted;",
            ),
            ("target/Cargo.toml", "cargo", "[package]\nname = 'target'"),
            ("target/lib.rs", "rust", ""),
        ])
    }
    let first = with_dependency("local_dep");
    let changed = with_dependency("other");
    let projector = MatrixProjector::default();
    for (capture, expected) in [(&first, "Wanted"), (&changed, "Debug")] {
        let matrix = projector
            .project(capture, ".", 0, Some(&mut FixedLookupBudget(1)))
            .unwrap();
        let written = matrix
            .cells
            .iter()
            .flat_map(|cell| &cell.evidence)
            .find(|evidence| evidence.kind == Kind::ResolvedImport)
            .map(|evidence| evidence.written.as_ref());
        assert_eq!(written, Some(expected));
    }
}

#[test]
fn cargo_manifest_evidence_obeys_the_file_reference_budget() {
    let mut manifest = String::from("[dependencies]\n");
    for index in 0..=MAX_REFERENCES {
        use std::fmt::Write as _;
        writeln!(manifest, "dep_{index} = {{ path = '../lib' }}").unwrap();
    }
    let source = snapshot(&[
        ("app/Cargo.toml", "cargo", &manifest),
        ("lib/Cargo.toml", "cargo", "[package]\nname = 'lib'"),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    assert_eq!(matrix.cells[0].count, MAX_REFERENCES);
    assert_eq!(matrix.coverage["cargo"].syntax_reference_limited, 1);
    assert_eq!(matrix.coverage["cargo"].partial, 1);
}

#[test]
fn cargo_manifests_share_the_page_file_and_byte_allowances() {
    let declaration = "[dependencies]\nlocal = { path = '../../../target' }\n";
    let mut large = String::from(declaration);
    large.push('#');
    large.push_str(&" ".repeat(128 * 1024 - large.len()));
    for (body, allowed) in [(declaration, MAX_PARSED_FILES), (&large, 64)] {
        let paths: Vec<_> = (0..=allowed)
            .map(|index| format!("apps/group/app{index:04}/Cargo.toml"))
            .collect();
        let mut files: Vec<_> = paths
            .iter()
            .map(|path| (path.as_str(), "cargo", body))
            .collect();
        files.extend([
            (
                "apps/000/main.ts",
                "typescript",
                "import '../../anchor.ts';",
            ),
            ("anchor.ts", "typescript", ""),
            ("target/Cargo.toml", "cargo", "[package]\nname = 'target'"),
        ]);
        let source = snapshot(&files);
        let matrix = project(&source, "apps", 0).unwrap();
        let coverage = &matrix.coverage["cargo"];
        assert_eq!(matrix.coverage["typescript"].outside, 1);
        assert_eq!(coverage.outside, allowed - 1);
        assert_eq!(coverage.syntax_scan_limited, 2);
        assert_eq!(coverage.skipped, 2);
    }
}

#[test]
fn cargo_manifest_omissions_are_distinguished_from_browse_only_manifests() {
    let large = format!(
        "[dependencies]\nlocal = {{ path = '../target' }}\n#{}",
        " ".repeat(130 * 1024)
    );
    let source = snapshot(&[
        ("a/Cargo.toml", "cargo", "[invalid"),
        ("b/Cargo.toml", "cargo", &large),
        ("target/Cargo.toml", "cargo", "[package]\nname = 'target'"),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    let coverage = &matrix.coverage["cargo"];
    assert_eq!(coverage.browse_only, 1);
    assert_eq!(coverage.skipped, 2);
    assert_eq!(coverage.file_size_limited, 1);
}

#[test]
fn cargo_legacy_dependency_tables_create_manifest_edges() {
    let source = snapshot(&[
        (
            "app/Cargo.toml",
            "cargo",
            "[package]\nname = 'app'\nedition = '2021'\n[dev_dependencies]\nlocal = { path = '../lib' }\n[target.'cfg(unix)'.build_dependencies]\nlocal = { path = '../lib' }",
        ),
        ("lib/Cargo.toml", "cargo", "[package]\nname = 'lib'"),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    assert_eq!(matrix.cells.first().map(|cell| cell.count), Some(2));
}

#[test]
fn source_projection_prepares_the_semantic_positions_without_a_second_parse() {
    let source = snapshot(&[
        ("app.ts", "typescript", "import './target.ts';"),
        ("target.ts", "typescript", ""),
    ]);
    let projector = MatrixProjector::default();
    let shown = projector
        .project_source_cancellable(&source, ".", 0, &|_| true, &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(shown.cells[0].evidence[0].kind, Kind::EcmaImport);
    let parses = projector.scans.parses.load(Ordering::Relaxed);
    let mut resolver = FixedLookupBudget(1);
    let _ = projector
        .project(&source, ".", 0, Some(&mut resolver))
        .unwrap();
    assert_eq!(projector.scans.parses.load(Ordering::Relaxed), parses);
}

#[test]
fn enrichment_reuses_prepared_positions_when_a_page_exceeds_the_semantic_cache() {
    let source = snapshot(&[
        ("a/Main.java", "java", "class Main { Target value; }"),
        ("b/library.ts", "typescript", "import 'package';"),
    ]);
    for limits in [
        ScanCacheLimits {
            position_files: 1,
            ..ScanCacheLimits::default()
        },
        ScanCacheLimits {
            positions: 1,
            ..ScanCacheLimits::default()
        },
    ] {
        let projector = MatrixProjector::with_cache_limits(MatrixLimits::default(), limits);
        projector
            .project_source_cancellable(&source, ".", 0, &|_| true, &|| false)
            .unwrap()
            .unwrap();
        let parses = projector.scans.parses.load(Ordering::Relaxed);
        assert_eq!(parses, 2);

        let mut resolver = FixedLookupBudget(2);
        let _ = projector
            .project(&source, ".", 0, Some(&mut resolver))
            .unwrap();
        assert_eq!(resolver.0, 0);
        assert_eq!(projector.scans.parses.load(Ordering::Relaxed) - parses, 1);
    }
}

fn page_projector() -> MatrixProjector {
    MatrixProjector::new(MatrixLimits {
        scan: ScanMode::Page,
        ..Default::default()
    })
}

#[test]
fn page_only_scans_report_residual_omissions_at_both_limits() {
    let text = " ".repeat(256 * 1024);
    for (n, body) in [(4096, ""), (128, text.as_str())] {
        let paths: Vec<_> = (0..=n).map(|index| format!("src/{index:04}.ts")).collect();
        let files: Vec<_> = paths
            .iter()
            .map(|path| (path.as_str(), "typescript", body))
            .collect();
        let source = snapshot(&files);
        let view = page_projector()
            .project_expanded_cancellable(&source, ".", 0, Some(&mut FixedLookupBudget(0)), &|| {
                false
            })
            .unwrap()
            .unwrap();
        let coverage = &view.coverage["typescript"];
        assert_eq!(coverage.syntax_scan_limited, 1);
        assert_eq!(coverage.semantic_scan_limited, 1);
        assert_eq!(coverage.skipped, 1);
        assert_eq!(coverage.file_size_limited, 0);

        let full = MatrixProjector::default()
            .project_expanded_cancellable(&source, ".", 0, Some(&mut FixedLookupBudget(0)), &|| {
                false
            })
            .unwrap()
            .unwrap();
        let coverage = &full.coverage["typescript"];
        assert_eq!(coverage.syntax_scan_limited, 0);
        assert_eq!(coverage.semantic_scan_limited, 0);
        assert_eq!(coverage.skipped, 0);
        assert_eq!(coverage.scanned + coverage.partial, n + 1);
    }
}

#[test]
fn expansion_keeps_small_files_after_an_oversized_run_for_both_scans() {
    // The initial pass has 64 bytes left for the import. A fresh pass would spend
    // its last 128 bytes on padding before reaching that same import.
    let full = " ".repeat(MAX_FILE_BYTES);
    let almost = " ".repeat(MAX_FILE_BYTES - 64);
    let padding = " ".repeat(128);
    let paths: Vec<_> = (0..128).map(|n| format!("src/{n:03}.ts")).collect();
    let mut files: Vec<_> = paths
        .iter()
        .map(|path| (path.as_str(), "typescript", full.as_str()))
        .collect();
    files[0].2 = &almost;
    files[32].2 = &almost;
    files.extend([
        ("src/128.ts", "typescript", padding.as_str()),
        ("src/late.ts", "typescript", "import '../target.ts';"),
        ("target.ts", "typescript", ""),
    ]);
    let source = snapshot(&files);
    let projector = MatrixProjector::default();
    for expanded in [false, true] {
        for semantic in [false, true] {
            let mut provider = RepositoryTarget("target.ts");
            let resolver = semantic.then_some(&mut provider as &mut dyn SemanticResolver);
            let matrix = if expanded {
                projector
                    .project_expanded_cancellable(&source, ".", 0, resolver, &|| false)
                    .unwrap()
                    .unwrap()
            } else {
                projector.project(&source, ".", 0, resolver).unwrap()
            };
            let kind = if semantic {
                Kind::ResolvedImport
            } else {
                Kind::EcmaImport
            };
            assert_eq!(matrix.cells.len(), 1);
            assert_eq!(matrix.cells[0].kinds[&kind], 1);
            assert_eq!(matrix.cells[0].evidence[0].source, "src/late.ts");
        }
    }
}

#[test]
fn project_scan_reaches_late_files_and_dense_references_across_rows() {
    let paths: Vec<_> = (0..4097).map(|i| format!("a/{i:04}.ts")).collect();
    let imports = "import '../z/target.ts';\n".repeat(301);
    let includes = "#include \"../z/target.h\"\n".repeat(173);
    let mut files: Vec<_> = paths
        .iter()
        .map(|path| (path.as_str(), "typescript", ""))
        .collect();
    files[0].2 = &imports;
    files[4096].2 = &imports;
    files.extend([
        ("b/client.c", "c", includes.as_str()),
        ("z/target.h", "c", ""),
        ("z/target.ts", "typescript", ""),
    ]);
    let source = snapshot(&files);
    let projector = MatrixProjector::default();
    let initial = projector.project(&source, ".", 0, None).unwrap();
    assert!(initial.coverage["typescript"].syntax_scan_limited > 0);
    let full = projector
        .project_expanded_cancellable(&source, ".", 0, None, &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(full.coverage["typescript"].scanned, 4098);
    assert_eq!(full.coverage["c"].scanned, 2);
    assert_eq!(full.cells.len(), 2);
    assert_eq!(full.cells[0].count, 602);
    assert_eq!(full.cells[1].count, 173);
    assert_eq!(
        full.evidence_index.get(&source, 0, 601).unwrap().source,
        "a/4096.ts"
    );
    assert_eq!(full.evidence_index.get(&source, 1, 172).unwrap().line, 173);
}

#[test]
fn project_scan_checks_late_positions_and_obeys_explicit_limits() {
    let types = format!("class Caller {{ {} }}", "Thing member;\n".repeat(300));
    let source = snapshot(&[
        ("app/Caller.java", "java", &types),
        ("lib/Thing.java", "java", ""),
    ]);
    for (limits, expected) in [
        (MatrixLimits::default(), 300),
        (
            serde_json::from_str(r#"{"semantic-positions-per-file":13}"#).unwrap(),
            13,
        ),
        (
            serde_json::from_str(r#"{"semantic-positions-per-file":0}"#).unwrap(),
            0,
        ),
    ] {
        let mut resolver = RepositoryTarget("lib/Thing.java");
        let matrix = MatrixProjector::new(limits)
            .project_expanded_cancellable(&source, ".", 0, Some(&mut resolver), &|| false)
            .unwrap()
            .unwrap();
        assert_eq!(
            matrix.cells.iter().map(|cell| cell.count).sum::<usize>(),
            expected
        );
        assert_eq!(
            matrix.coverage["java"].semantic_position_limited,
            usize::from(expected < 300)
        );
    }
}

#[test]
fn project_scan_progress_respects_file_and_byte_boundaries_and_cancellation() {
    #[derive(Default)]
    struct Progress {
        starts: Vec<(usize, usize)>,
        stop: std::rc::Rc<Cell<bool>>,
        interrupt: bool,
    }
    impl SemanticResolver for Progress {
        fn begin_batch(&mut self, processed: usize, total: usize) {
            self.starts.push((processed, total));
            if self.interrupt && processed > 0 {
                self.stop.set(true);
            }
        }
        fn supports(&self, _: &Document) -> bool {
            true
        }
        fn resolve(&mut self, _: &Document, _: usize) -> SemanticTarget {
            SemanticTarget::Unmatched
        }
    }
    let large = " ".repeat(256 * 1024);
    let paths: Vec<_> = (0..256).map(|i| format!("a/{i}.py")).collect();
    let mut files: Vec<_> = paths
        .iter()
        .map(|path| (path.as_str(), "python", ""))
        .collect();
    files.extend([
        ("b/a.ts", "typescript", large.as_str()),
        ("b/b.ts", "typescript", large.as_str()),
        ("b/c.ts", "typescript", " "),
        ("c/a.ts", "typescript", ""),
    ]);
    let source = snapshot(&files);
    let projector = MatrixProjector::default();
    for interrupt in [true, false] {
        let mut progress = Progress {
            interrupt,
            ..Default::default()
        };
        let stop = progress.stop.clone();
        let result = projector
            .project_expanded_cancellable(&source, ".", 0, Some(&mut progress), &|| stop.get())
            .unwrap();
        assert_eq!(result.is_none(), interrupt);
        if !interrupt {
            assert_eq!(progress.starts, [(0, 260), (256, 260), (258, 260)]);
            assert_eq!(result.unwrap().coverage["typescript"].skipped, 0);
        }
    }
}

#[test]
fn project_scan_keeps_counts_after_the_inspector_budget_is_full() {
    struct Verbose;
    impl SemanticResolver for Verbose {
        fn supports(&self, doc: &Document) -> bool {
            doc.path() == "client.ts"
        }
        fn resolve(&mut self, _: &Document, _: usize) -> SemanticTarget {
            SemanticTarget::Captured {
                path: "target.ts".into(),
                // Each location weighs exactly 16 KiB before interning.
                context: "x".repeat(16 * 1024 - size_of::<Occurrence>() - "target.ts".len()),
            }
        }
    }
    let text = "import './target.ts';\n".repeat(4352);
    let large = " ".repeat(MAX_FILE_BYTES + 1);
    let source = snapshot(&[
        ("client.ts", "typescript", &text),
        ("target.ts", "typescript", ""),
        (
            "z.js",
            "javascript",
            "import './missing'; import './other';",
        ),
        ("z.rs", "rust", &large),
    ]);
    let matrix = MatrixProjector::default()
        .project_expanded_cancellable(&source, ".", 0, Some(&mut Verbose), &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(matrix.cells[0].count, 4352);
    let retained = matrix.evidence_index.cell_len(0).unwrap();
    assert_eq!(retained, 4096);
    let encoded = serde_json::to_value(&matrix).unwrap();
    assert_eq!(encoded["details_limited"], true);
    assert_eq!(encoded["cells"][0]["indexed"], retained);
    let reasons: BTreeMap<_, _> = matrix.coverage_index.coverage_groups().collect();
    assert_eq!(reasons.get(&CoverageReason::FileSize), Some(&1));
    assert_eq!(reasons.get(&CoverageReason::Unmatched), Some(&2));
    assert_eq!(matrix.coverage_index.retained_groups().count(), 0);
    assert_eq!(
        matrix.coverage_index.coverage_len(CoverageReason::FileSize),
        0
    );
    let mut pool = IndexPool::default();
    let saved = pool.archive(None, Some(&matrix.coverage_index));
    assert_eq!(
        pool.coverage(&saved)
            .unwrap()
            .coverage_groups()
            .collect::<BTreeMap<_, _>>(),
        reasons
    );
}

#[test]
fn project_scan_reports_the_smallest_kib_setting_for_large_code_files() {
    let javascript = format!("import './target.js';{}", " ".repeat(256 * 1024));
    let c = format!("#include \"target.c\"\n{}", " ".repeat(600 * 1024));
    let manifest = " ".repeat(700 * 1024);
    let source = snapshot(&[
        ("Cargo.toml", "cargo", &manifest),
        ("app.js", "javascript", &javascript),
        ("main.c", "c", &c),
        ("target.c", "c", ""),
        ("target.js", "javascript", ""),
    ]);
    let scan = |limits| {
        MatrixProjector::new(limits)
            .project_expanded_cancellable(&source, ".", 0, None, &|| false)
            .unwrap()
            .unwrap()
    };
    let initial = scan(MatrixLimits::default());
    assert_eq!(
        initial.coverage_index.retained_groups().collect::<Vec<_>>(),
        [(CoverageReason::FileSize, 3)]
    );
    let coverage = serde_json::to_value(initial.coverage).unwrap();
    assert_eq!(coverage["c"]["largest_skipped_code_kib"], 601);
    assert_eq!(coverage["javascript"]["largest_skipped_code_kib"], 257);
    assert!(coverage["cargo"].get("largest_skipped_code_kib").is_none());
    let tuned = scan(serde_json::from_str(r#"{"max-file-kib":601}"#).unwrap());
    assert_eq!(tuned.cells.len(), 2);
    assert_eq!(tuned.coverage["javascript"].scanned, 2);
    assert_eq!(tuned.coverage["c"].scanned, 2);
    assert_eq!(tuned.coverage["cargo"].file_size_limited, 1);
    let mut resolver = FixedLookupBudget(2);
    let limits = serde_json::from_str(r#"{"max-file-kib":601}"#).unwrap();
    let enriched = MatrixProjector::new(limits)
        .project_expanded_cancellable(&source, ".", 0, Some(&mut resolver), &|| false)
        .unwrap()
        .unwrap();
    assert_eq!(resolver.0, 0);
    assert_eq!(enriched.coverage["c"].semantic_scan_limited, 0);
}

#[test]
fn dense_project_scan_parses_each_file_once_and_preserves_the_initial_grid_limit() {
    let text = "import './client.ts';\n".repeat(300);
    let source = snapshot(&[("client.ts", "typescript", &text)]);
    for semantic in [false, true] {
        let projector = MatrixProjector::default();
        let mut resolver = FixedLookupBudget(0);
        let full = projector
            .project_expanded_cancellable(
                &source,
                ".",
                0,
                semantic.then_some(&mut resolver as &mut dyn SemanticResolver),
                &|| false,
            )
            .unwrap()
            .unwrap();
        assert_eq!(full.cells[0].count, 300);
        assert_eq!(projector.scans.parses.load(Ordering::Relaxed), 1);
        let initial = projector.project(&source, ".", 0, None).unwrap();
        assert_eq!(initial.cells[0].count, 128);
        assert_eq!(initial.coverage["typescript"].syntax_reference_limited, 1);
        assert_eq!(projector.scans.parses.load(Ordering::Relaxed), 1);
    }
}

#[test]
fn cancellation_interrupts_aggregation_after_a_dense_files_last_lookup() {
    struct Lookups<'a>(&'a Cell<usize>);
    impl SemanticResolver for Lookups<'_> {
        fn supports(&self, _: &Document) -> bool {
            true
        }
        fn resolve(&mut self, _: &Document, _: usize) -> SemanticTarget {
            self.0.set(self.0.get() + 1);
            SemanticTarget::Unmatched
        }
    }
    let text = format!("class Caller {{ {} }}", "Target value;\n".repeat(4096));
    let source = snapshot(&[("Caller.java", "java", &text)]);
    let resolved = Cell::new(0);
    let after_lookups = Cell::new(0);
    let result = MatrixProjector::default()
        .project_expanded_cancellable(&source, ".", 0, Some(&mut Lookups(&resolved)), &|| {
            if resolved.get() == 4096 {
                after_lookups.set(after_lookups.get() + 1);
            }
            after_lookups.get() >= 8
        })
        .unwrap();
    assert_eq!(resolved.get(), 4096);
    assert!(
        result.is_none(),
        "the matrix finished without polling during aggregation"
    );
}

#[test]
fn unreadable_oversized_files_do_not_raise_project_recommendations() {
    let workspace = WorkspaceId::derive(&[b"mixed-encoding"]);
    let doc = |name: &str, bytes: &[u8]| {
        Arc::new(
            Document::capture(
                workspace.clone(),
                name.into(),
                bytes,
                vec![],
                Classification::Assigned {
                    language: "typescript".into(),
                    provenance: Provenance::Extension {
                        extension: "ts".into(),
                    },
                },
            )
            .unwrap(),
        )
    };
    let source = fixture_snapshot(
        workspace.clone(),
        vec![
            doc("binary.ts", &vec![0xff; 350_000]),
            doc("code.ts", &vec![b' '; 256 * 1024 + 1]),
        ],
    )
    .unwrap();
    let result = project(&source, ".", 0).unwrap();
    assert_eq!(
        result.coverage["typescript"].largest_skipped_code_kib,
        Some(257)
    );
}

#[test]
fn scan_preview_respects_boundaries_and_language_support_in_both_directions() {
    let small = " ".repeat(1024);
    let mid = " ".repeat(1025);
    let upper = " ".repeat(2048);
    let large = " ".repeat(2049);
    let source = snapshot(&[
        ("a.rs", "rust", &small),
        ("b.rb", "ruby", &mid),
        ("c.ts", "typescript", &upper),
        ("d.py", "python", &large),
        ("App.java", "java", &mid),
        ("Cargo.toml", "cargo", &mid),
        ("README.md", "doc", &mid),
    ]);
    assert_eq!(size_changes(&source, 1, 2, || true, |_| true).count(), 0);
    for (from, to) in [(1, 2), (2, 1)] {
        for semantic in [false, true] {
            let paths = size_changes(&source, from, to, || false, |_| semantic)
                .map(Document::path)
                .collect::<Vec<_>>();
            let mut expected = vec!["b.rb", "c.ts"];
            if semantic {
                expected.insert(0, "App.java");
            }
            assert_eq!(paths, expected);
        }
    }
    assert_eq!(size_changes(&source, 2, 2, || false, |_| true).count(), 0);
}

#[test]
fn scan_session_limits_reject_impossible_values() {
    for (max_file_kib, valid) in [(0, false), (1, true), (32768, true), (32769, false)] {
        let limits = MatrixLimits {
            max_file_kib,
            ..Default::default()
        };
        assert_eq!(limits.validate().is_ok(), valid);
    }
    if usize::BITS == 64 {
        for limits in [
            MatrixLimits {
                semantic_positions_per_file: Some(usize::MAX),
                ..Default::default()
            },
            MatrixLimits {
                external_columns: usize::MAX,
                ..Default::default()
            },
        ] {
            assert!(limits.validate().is_err());
        }
    }
}

#[test]
fn a_failed_spool_read_is_reported_once_across_the_two_passes() {
    use crate::model::{CapturedSource, SourceReadError, SourceReader};
    #[derive(Debug)]
    struct Broken;
    impl SourceReader for Broken {
        fn read_at(&self, _offset: usize, _target: &mut [u8]) -> Result<(), SourceReadError> {
            Err(SourceReadError::ShortRead)
        }
    }
    let workspace = WorkspaceId::derive(&[b"broken"]);
    let input = CapturedSource::capture(b"import './target.ts';".to_vec(), None)
        .with_backing(Arc::new(Broken));
    let doc = Document::capture_source(
        workspace.clone(),
        "client.ts".into(),
        input,
        vec![],
        Classification::Assigned {
            language: "typescript".into(),
            provenance: Provenance::Extension {
                extension: "ts".into(),
            },
        },
    )
    .unwrap();
    let source = fixture_snapshot(workspace, vec![Arc::new(doc)]).unwrap();
    let matrix = project_with_semantics(&source, ".", 0, Some(&mut FixedLookupBudget(1))).unwrap();
    assert_eq!(matrix.coverage["typescript"].skipped, 1);
    assert_eq!(
        matrix
            .coverage_index
            .coverage_len(CoverageReason::SourceUnavailable),
        1
    );
}

#[test]
fn a_damaged_go_manifest_is_not_reported_as_an_unmatched_import() {
    use crate::model::{CapturedSource, SourceReadError, SourceReader};
    #[derive(Debug)]
    struct Broken;
    impl SourceReader for Broken {
        fn read_at(&self, _: usize, _: &mut [u8]) -> Result<(), SourceReadError> {
            Err(SourceReadError::ShortRead)
        }
    }
    let workspace = WorkspaceId::derive(&[b"go-spool"]);
    let metadata = CapturedSource::capture(b"module example.org/core".to_vec(), None)
        .with_backing(Arc::new(Broken));
    let provenance = Provenance::Extension {
        extension: "go".into(),
    };
    let manifest = Document::capture_source(
        workspace.clone(),
        "go.mod".into(),
        metadata,
        vec![],
        Classification::SourceOnly {
            language: Some(crate::policy::GO_PROJECT_METADATA.into()),
            reason: SourceOnlyReason::ProjectMetadata,
            provenance: provenance.clone(),
        },
    )
    .unwrap();
    let caller = Document::capture(
        workspace.clone(),
        "main.go".into(),
        b"package main\nimport \"example.org/core/lib\"\n",
        vec![],
        Classification::Assigned {
            language: "go".into(),
            provenance,
        },
    )
    .unwrap();
    let snapshot = fixture_snapshot(workspace, vec![Arc::new(manifest), Arc::new(caller)]).unwrap();
    let grid = project(&snapshot, ".", 0).unwrap();
    assert_eq!(
        grid.coverage_index
            .coverage_len(CoverageReason::SourceUnavailable),
        1
    );
    assert_eq!(grid.coverage["go"].unmatched, 0);
    assert_eq!(grid.coverage["go"].partial, 1);
}

#[test]
fn cargo_position_preparation_never_reads_rejected_manifests() {
    use crate::model::{CapturedSource, SourceReadError, SourceReader};
    use std::sync::atomic::AtomicUsize;
    #[derive(Debug)]
    struct Counter(AtomicUsize);
    impl SourceReader for Counter {
        fn read_at(&self, _: usize, target: &mut [u8]) -> Result<(), SourceReadError> {
            self.0.fetch_add(target.len(), Ordering::Relaxed);
            target.fill(b' ');
            Ok(())
        }
    }
    let workspace = WorkspaceId::derive(&[b"manifest-budget"]);
    let reader = Arc::new(Counter(AtomicUsize::new(0)));
    let manifest =
        CapturedSource::capture(vec![b' '; 128 * 1024], None).with_backing(reader.clone());
    let rust = CapturedSource::capture(b"use local::Item;".to_vec(), None);
    let mut docs = Vec::new();
    for index in 0..100 {
        for (path, language, source) in [
            ("Cargo.toml", "cargo", &manifest),
            ("src/lib.rs", "rust", &rust),
        ] {
            docs.push(Arc::new(
                Document::capture_source(
                    workspace.clone(),
                    format!("crates/c{index:03}/{path}"),
                    source.clone(),
                    vec![],
                    Classification::Assigned {
                        language: language.into(),
                        provenance: Provenance::Extension {
                            extension: "fixture".into(),
                        },
                    },
                )
                .unwrap(),
            ));
        }
    }
    let source = fixture_snapshot(workspace, docs).unwrap();
    let grid = project_with_semantics(&source, ".", 0, Some(&mut FixedLookupBudget(1))).unwrap();
    let rejected = grid.coverage["cargo"].syntax_scan_limited;
    assert!(rejected > 0);
    assert_eq!(
        grid.coverage_index
            .coverage_len(CoverageReason::SourceUnavailable),
        0,
        "a budget exclusion is not a backing failure"
    );
    let admitted = 100 - rejected;
    assert_eq!(reader.0.load(Ordering::Relaxed), admitted * 128 * 1024);
}

#[test]
fn cargo_position_failure_identifies_the_parent_manifest_without_losing_lexical_evidence() {
    use crate::model::{CapturedSource, SourceReadError, SourceReader};
    #[derive(Debug)]
    struct Missing;
    impl SourceReader for Missing {
        fn read_at(&self, _: usize, _: &mut [u8]) -> Result<(), SourceReadError> {
            Err(SourceReadError::ShortRead)
        }
    }
    let workspace = WorkspaceId::derive(&[b"missing-manifest"]);
    let mut docs = Vec::new();
    for (path, text) in [
        ("A.rs", "fn unrelated() {}"),
        ("Cargo.toml", "[dependencies]\nlocal={path='dep'}"),
        (
            "src/lib.rs",
            "mod child; use std::fmt::Debug; use local::Wanted;",
        ),
        ("src/child.rs", "use local::Item;"),
    ] {
        let mut source = CapturedSource::capture(text.as_bytes().to_vec(), None);
        if path == "Cargo.toml" {
            source = source.with_backing(Arc::new(Missing));
        }
        docs.push(Arc::new(
            Document::capture_source(
                workspace.clone(),
                path.into(),
                source,
                vec![],
                Classification::Assigned {
                    language: if path == "Cargo.toml" {
                        "cargo"
                    } else {
                        "rust"
                    }
                    .into(),
                    provenance: Provenance::Extension {
                        extension: "fixture".into(),
                    },
                },
            )
            .unwrap(),
        ));
    }
    let capture = fixture_snapshot(workspace, docs).unwrap();
    let mut budget = FixedLookupBudget(1);
    let matrix = project_with_semantics(&capture, "src", 0, Some(&mut budget)).unwrap();
    assert_eq!(
        budget.0, 1,
        "a failed manifest cannot select an unrelated lookup"
    );
    assert_eq!(matrix.cells[0].count, 1);
    assert_eq!(matrix.cells[0].evidence[0].target, "src/child.rs");
    assert_eq!(matrix.coverage["rust"].partial, 2);
    assert_eq!(
        matrix
            .coverage_index
            .coverage_len(CoverageReason::SourceUnavailable),
        1
    );
    let issue = matrix
        .coverage_index
        .coverage_location(&capture, CoverageReason::SourceUnavailable, 0)
        .unwrap();
    assert_eq!(issue.source, "Cargo.toml");
}

#[test]
fn evidence_cursor_switches_source_at_a_document_boundary() {
    let capture = snapshot(&[
        (
            "src/a.ts",
            "typescript",
            "import './x.ts';\nimport './y.ts';",
        ),
        ("src/b.ts", "typescript", "import './y.ts';"),
        ("src/x.ts", "typescript", ""),
        ("src/y.ts", "typescript", ""),
    ]);
    let matrix = project(&capture, ".", 0).unwrap();
    let mut cursor = matrix.evidence_index.cursor(&capture);
    let spellings = [0, 1, 2, 0].map(|index| cursor.get(0, index).unwrap().written);
    assert_eq!(spellings, ["'./x.ts'", "'./y.ts'", "'./y.ts'", "'./x.ts'"]);
}
