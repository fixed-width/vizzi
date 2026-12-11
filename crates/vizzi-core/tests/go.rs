//! Go browsing through the built-in source policy and analyzer.

use vizzi_core::{
    analysis::Languages,
    model::Coverage,
    policy::{Classification, PolicyConfig, SourcePolicy},
};

#[test]
fn classifies_go_source_and_project_inputs() {
    let languages = Languages::builtin().unwrap();
    let policy = SourcePolicy::new(
        PolicyConfig::default(),
        languages.names().map(str::to_owned),
    )
    .unwrap();
    assert_eq!(
        policy
            .classify("cmd/main_test.go")
            .unwrap()
            .unwrap()
            .assigned_language(),
        Some("go")
    );
    for name in [
        "go.mod",
        "go.sum",
        "go.work",
        "go.work.sum",
        "vendor/modules.txt",
    ] {
        assert!(
            matches!(
                policy.classify(name).unwrap(),
                Some(Classification::SourceOnly { language: Some(language), .. }) if language == "go-project"
            ),
            "{name}"
        );
    }
}

#[test]
fn outlines_go_declarations_and_preserves_receiver_identity_and_calls() {
    let languages = Languages::builtin().unwrap();
    let mut parser = languages.select("go").unwrap().create().unwrap();
    let text = r#"package main
type A[T any] struct { Value T }
type B struct {}
type Reader interface { Read() }
const one, two = 1, 2
var café = one
func (a *A[T]) Read() { helper[int](1) }
func (b B) Read() {}
func helper[T any](value T) {}
func main() {
    var a A[int]
    a.Read()
    (helper[int])(1)
}
"#;
    let analysis = parser.analyze(text.as_bytes()).unwrap();
    assert_eq!(analysis.coverage, Coverage::Syntax);
    assert!(analysis.has_entry_point);
    let outline: Vec<_> = analysis
        .facts
        .iter()
        .map(|fact| fact.name.as_str())
        .collect();
    assert_eq!(
        outline,
        [
            "main", "A", "Value", "B", "Reader", "Read", "one", "two", "café", "Read", "Read",
            "helper", "main", "a"
        ]
    );
    let methods: Vec<_> = analysis
        .facts
        .iter()
        .filter(|fact| fact.name == "Read" && fact.kind == "function")
        .collect();
    assert_eq!(methods.len(), 2);
    assert!(methods.iter().all(|fact| fact.unique));
    assert_ne!(methods[0].key, methods[1].key);
    let calls = analysis.calls.unwrap();
    let names: Vec<_> = calls
        .sites
        .iter()
        .map(|call| call.name.as_deref())
        .collect();
    assert_eq!(names, [Some("helper"), Some("Read"), Some("helper")]);
    assert!(analysis.coloring.is_some());
    for source in [
        "package other\nfunc main() {}\n",
        "package main\nfunc main() int { return 0 }\n",
        "package main\nfunc (t T) main() {}\n",
        "package main\nfunc main(x int) {}\n",
    ] {
        assert!(!parser.analyze(source.as_bytes()).unwrap().has_entry_point);
    }
}

fn captured(files: &[(&str, &str)]) -> vizzi_core::model::Snapshot {
    use std::sync::Arc;
    use vizzi_core::model::{Document, Snapshot, WorkspaceId};
    let workspace = WorkspaceId::derive(&[b"go-fixture"]);
    let languages = Languages::builtin().unwrap();
    let policy = SourcePolicy::new(
        PolicyConfig::default(),
        languages.names().map(str::to_owned),
    )
    .unwrap();
    let mut parser = languages.select("go").unwrap().create().unwrap();
    let docs = files
        .iter()
        .map(|(path, text)| {
            let class = policy.classify(path).unwrap().unwrap();
            let analysis = class
                .assigned_language()
                .map(|_| parser.analyze(text.as_bytes()).unwrap());
            Arc::new(
                Document::capture(
                    workspace.clone(),
                    (*path).into(),
                    text.as_bytes(),
                    analysis.into_iter().collect(),
                    class,
                )
                .unwrap(),
            )
        })
        .collect();
    Snapshot::new(workspace, docs, policy.id().clone()).unwrap()
}

#[test]
fn go_methods_and_function_literals_open_as_independent_functions() {
    use vizzi_core::structure::Structure;
    let source = captured(&[
        ("go.mod", "module example.test/goapp\n"),
        (
            "runner/main.go",
            "package runner\ntype A struct{}\ntype B struct{}\nfunc (a A) Run() {\n  f := func() { leaf() }\n  f()\n}\nfunc (b B) Run() {}\nfunc leaf() {}\n",
        ),
        (
            "runner/runner_test.go",
            "package runner_test\nfunc End() {}\n",
        ),
    ]);
    let index = Structure::new(&source);
    let lookup = |name| index.functions("", name, 0).unwrap().items.remove(0).symbol;
    let a = lookup("A::Run");
    let b = lookup("B::Run");
    let f = lookup("A::Run::f");
    assert_eq!(a.parents, ["A"]);
    assert_eq!(b.parents, ["B"]);
    assert_ne!(a.tracking, b.tracking);
    assert_eq!(f.parents, ["A", "Run"]);
    let calls = |symbol: &vizzi_core::structure::Symbol| {
        index
            .outgoing(&symbol.id, "runner", 0)
            .unwrap()
            .items
            .into_iter()
            .filter_map(|call| call.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(calls(&a), ["f"]);
    assert_eq!(calls(&f), ["leaf"]);
    let package = a.module.unwrap();
    assert_eq!(package.label, "example.test/goapp/runner");
    assert_eq!(b.module.unwrap().id, package.id);
    assert_ne!(lookup("End").module.unwrap().id, package.id);
}

#[test]
fn go_matrix_finds_workspace_modules_and_local_replacements_without_guessing_other_modules() {
    use vizzi_core::dependency_matrix::{Kind, project};
    let source = captured(&[
        (
            "go.work",
            "go 1.24\nuse (\n ./app\n \"./shared module\"\n)\n",
        ),
        (
            "app/go.mod",
            "module example.test/app\nreplace example.test/dependency => ../replacement\n",
        ),
        (
            "app/main.go",
            "package main\nimport (\n _ `example.test/shared`\n _ \"example.test/dependency/sub\"\n _ \"example.test/unrelated\"\n)\n",
        ),
        ("shared module/go.mod", "module \"example.test/shared\"\n"),
        ("shared module/example.go", "package shared\n"),
        ("shared module/helper.go", "package shared\n"),
        ("shared module/example_test.go", "package shared_test\n"),
        ("replacement/go.mod", "module example.test/fork\n"),
        ("replacement/sub/example.go", "package sub\n"),
        ("unrelated/go.mod", "module example.test/unrelated\n"),
        ("unrelated/example.go", "package unrelated\n"),
    ]);
    let matrix = project(&source, ".", 0).unwrap();
    let links: Vec<_> = matrix
        .cells
        .iter()
        .map(|cell| {
            assert_eq!(matrix.axes[cell.row].label, "app");
            assert_eq!(cell.kinds.get(&Kind::GoImport), Some(&1));
            matrix.axes[cell.column].label
        })
        .collect();
    assert_eq!(links, ["replacement", "shared module"]);
    assert_eq!(matrix.coverage["go"].unmatched, 1);
}

#[test]
fn go_history_uses_the_selected_revisions_module_declaration() {
    use std::{collections::BTreeSet, sync::Arc};
    use vizzi_core::{
        model::{Document, Snapshot},
        modules::{ModuleEvidence, ModuleIndex},
    };
    struct Evidence<'a>(&'a Snapshot);
    impl ModuleEvidence for Evidence<'_> {
        fn captured_files(
            &self,
            _: &Arc<Document>,
            _: fn(&str, &Classification) -> Option<usize>,
        ) -> Option<Snapshot> {
            None
        }

        fn regular_paths(
            &self,
            paths: &mut dyn Iterator<Item = String>,
        ) -> Option<BTreeSet<String>> {
            Some(
                paths
                    .filter(|path| self.0.file_by_path(path).is_some())
                    .collect(),
            )
        }

        fn captured_file(&self, path: &str, limit: usize) -> Option<Document> {
            self.0
                .file_by_path(path)
                .filter(|doc| doc.bytes() <= limit)
                .map(|doc| doc.as_ref().clone())
        }
    }
    let historical = captured(&[
        ("go.mod", "module example.test/earlier\n"),
        ("lib/lib.go", "package lib\nfunc Read() {}\n"),
    ]);
    let selected = historical.file_by_path("lib/lib.go").unwrap();
    let index = ModuleIndex::for_history(
        historical.workspace(),
        selected,
        "go",
        &Evidence(&historical),
    );
    let package = index
        .for_fact(selected, &selected.analyses()[0], 1)
        .unwrap();
    assert_eq!(package.label, "example.test/earlier/lib");
    assert_eq!(package.root, "lib");
}

#[test]
fn go_matrix_applies_only_replacements_for_the_required_version() {
    let deps = "package dep\n";
    let source = captured(&[
        (
            "go.mod",
            "module example.test/app\nrequire (\n example.test/dep \"v0.0.0\"\n example.test/other v0.0.1\n)\nreplace (\n example.test/dep => ./fallback\n example.test/dep v0.0.0 => ./selected\n example.test/other v0.0.0 => ./fallback\n)\n",
        ),
        (
            "main.go",
            "package app\nimport (\n _ \"example.test/dep\"\n _ \"example.test/other\"\n)\n",
        ),
        ("selected/go.mod", "module example.test/dep\n"),
        ("selected/dep.go", deps),
        ("fallback/go.mod", "module example.test/other\n"),
        ("fallback/dep.go", deps),
    ]);
    let matrix = vizzi_core::dependency_matrix::project(&source, ".", 0).unwrap();
    assert_eq!(matrix.cells.len(), 1);
    assert_eq!(matrix.axes[matrix.cells[0].column].label, "selected");
    assert_eq!(matrix.coverage["go"].unmatched, 1);
}

#[test]
fn go_work_applies_sibling_replacements_and_workspace_overrides() {
    let files = [
        (
            "app/go.mod",
            "module example.test/app\nrequire (\n example.test/dep v0.0.0\n example.test/alternate v0.0.0\n)\nreplace example.test/alternate v0.0.0 => ../app-override\n",
        ),
        (
            "app/main.go",
            "package app\nimport (\n _ \"example.test/dep\"\n _ \"example.test/alternate\"\n)\n",
        ),
        (
            "peer/go.mod",
            "module example.test/peer\nreplace (\n example.test/dep v0.0.0 => ../peer-dep\n example.test/alternate v0.0.0 => ../peer-dep\n)\n",
        ),
        ("peer-dep/go.mod", "module example.test/dep\n"),
        ("peer-dep/dep.go", "package dep\n"),
        ("app-override/go.mod", "module example.test/alternate\n"),
        ("app-override/alternate.go", "package alternate\n"),
        ("work-override/go.mod", "module example.test/alternate\n"),
        ("work-override/alternate.go", "package alternate\n"),
    ];
    for (work, expected) in [
        ("use (\n ./app\n ./peer\n)\n", vec!["peer-dep"]),
        (
            "use (\n ./app\n ./peer\n)\nreplace example.test/alternate => ./work-override\n",
            vec!["peer-dep", "work-override"],
        ),
    ] {
        let mut files = files.to_vec();
        files.push(("go.work", work));
        let source = captured(&files);
        let matrix = vizzi_core::dependency_matrix::project(&source, ".", 0).unwrap();
        let targets: Vec<_> = matrix
            .cells
            .iter()
            .map(|cell| matrix.axes[cell.column].label)
            .collect();
        assert_eq!(targets, expected);
    }
}

#[test]
fn go_matrix_package_file_limit_skips_child_directories() {
    let paths: Vec<_> = (0..512).map(|i| format!("lib/child/{i}.go")).collect();
    let mut files = vec![
        ("go.mod", "module example.test/app\n"),
        (
            "main.go",
            "package app\nimport _ \"example.test/app/lib\"\n",
        ),
        ("lib/parent.go", "package lib\n"),
    ];
    files.extend(paths.iter().map(|path| (path.as_str(), "package child\n")));
    let source = captured(&files);
    let matrix = vizzi_core::dependency_matrix::project(&source, ".", 0).unwrap();
    assert_eq!(matrix.cells.len(), 1);
    assert_eq!(matrix.axes[matrix.cells[0].column].label, "lib");
    assert_eq!(matrix.coverage["go"].ambiguous, 0);
}

#[test]
fn go_matrix_marks_packages_above_the_direct_file_limit_ambiguous() {
    let paths: Vec<_> = (0..513).map(|i| format!("lib/file{i:03}.go")).collect();
    for size in [512, 513] {
        let mut files = vec![
            ("go.mod", "module example.test/app\n"),
            (
                "main.go",
                "package app\nimport _ \"example.test/app/lib\"\n",
            ),
        ];
        files.extend(
            paths[..size]
                .iter()
                .map(|path| (path.as_str(), "package lib\n")),
        );
        let source = captured(&files);
        let matrix = vizzi_core::dependency_matrix::project(&source, ".", 0).unwrap();
        assert_eq!(matrix.cells.len(), usize::from(size == 512));
        assert_eq!(matrix.coverage["go"].ambiguous, usize::from(size == 513));
    }
}
