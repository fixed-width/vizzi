use super::{capture, page, without_analyzers};
use serde_json::{Value, json};
use vizzi_core::{architecture::implementation::components::Catalog, model::Snapshot};

fn read(catalog: &Catalog, snapshot: &Snapshot, query: Value) -> Result<Value, &'static str> {
    let request = serde_json::from_value(query).unwrap();
    Ok(serde_json::to_value(catalog.read(snapshot, &request)?).unwrap())
}

fn all(snapshot: &Snapshot) -> Value {
    read(
        &Catalog::default(),
        snapshot,
        json!({"roots":[{"folder":"."}]}),
    )
    .unwrap()
}

#[test]
fn entry_page_reports_incomplete_source_without_fetching_the_diagram() {
    let available = capture(&[
        ("app/main.go", "package main\nfunc main() { send() }"),
        ("app/util.py", "def job(): pass"),
    ]);
    let missing = without_analyzers(&[("app/main.py", b"print(5)")]);
    for (snapshot, unavailable) in [(&available, 0), (&missing, 1)] {
        let page = read(
            &Catalog::default(),
            snapshot,
            json!({"roots":[{"folder":"app"}],"detail":{"kind":"entries"}}),
        )
        .unwrap();
        assert_eq!(page["coverage"]["unavailable"], unavailable);
        assert!(page.get("groups").is_none() && page.get("edges").is_none());
        if unavailable == 0 {
            let command = page["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["boundary"]["kind"] == "command")
                .unwrap();
            assert_eq!(command["target"]["name"], "main");
            assert_eq!(command["target"]["path"], "app/main.go");
            let exits = read(
                &Catalog::default(),
                snapshot,
                json!({"roots":[{"folder":"app"}],"detail":{"kind":"exits"}}),
            )
            .unwrap();
            assert!(exits["items"][0]["target"].is_null());
        }
    }
}

fn group(map: &Value, label: &str) -> usize {
    map["groups"]
        .as_array()
        .unwrap()
        .iter()
        .position(|g| g["label"] == label)
        .unwrap_or_else(|| panic!("Missing {label} in {map}"))
}

fn edge(map: &Value, from: usize, to: usize, kind: &str) -> usize {
    map["edges"]
        .as_array()
        .unwrap()
        .iter()
        .position(|e| e["from"] == from && e["to"] == to && e["kind"] == kind)
        .unwrap_or_else(|| panic!("Missing {from} to {to} {kind} in {map}"))
}

#[test]
fn packages_keep_types_and_repeated_calls_separate_from_imports() {
    let snapshot = capture(&[
        ("go.mod", "module example.org/app\n"),
        (
            "web/start.go",
            "package web\nimport \"example.org/app/store\"\nfunc Run() { store.Save(); store.Save() }",
        ),
        (
            "store/api.go",
            "package store\ntype Writer interface { Write() }\n",
        ),
        ("store/save.go", "package store\nfunc Save() {}"),
        ("unrelated.h", "int noop();"),
    ]);
    let catalog = Catalog::default();
    let query = json!({"roots":[{"folder":"."},{"folder":"store"}]});
    let map = read(&catalog, &snapshot, query.clone()).unwrap();
    assert_eq!(map["groups"].as_array().unwrap().len(), 3);
    let store = group(&map, "example.org/app/store");
    let web = group(&map, "example.org/app/web");
    let node = &map["groups"][store];
    assert_eq!(node["basis"], "go_package");
    assert_eq!(node["files"], 2);
    assert_eq!(node["types"], 1);
    assert_eq!(node["declarations"], 5); // Two package clauses, interface, signature and function.
    assert!(node.get("members").is_none());
    let file = group(&map, "unrelated.h");
    assert_eq!(map["groups"][file]["basis"], "file");
    assert_eq!(map["groups"][file]["declarations"], 0);
    let calls = edge(&map, web, store, "candidate");
    let imports = edge(&map, web, store, "import");
    assert_eq!(map["edges"][calls]["count"], 2);
    assert_eq!(map["edges"][imports]["count"], 1);
    let details = |kind: &str, index: usize| {
        let mut q = query.clone();
        q["detail"] = json!({"kind":kind,"index":index});
        read(&catalog, &snapshot, q).unwrap()["items"].clone()
    };
    assert_eq!(details("types", store)[0]["source"]["name"], "Writer");
    let members = details("declarations", store);
    assert_eq!(members[4]["source"]["name"], "Save");
    assert_eq!(details("files", store)[0]["source"]["path"], "store/api.go");
    let calls = details("occurrences", calls);
    assert_eq!(calls[1]["source"]["line"], 3);
    assert_ne!(calls[0]["source"]["column"], calls[1]["source"]["column"]);
    assert_eq!(calls[0]["target"], members[4]["source"]);
    assert_eq!(details("occurrences", imports)[0]["source"]["line"], 2);
}

#[test]
fn a_single_file_opens_into_functions_with_cycles_isolates_and_shared_helpers() {
    let snapshot = capture(&[(
        "task.py",
        "def first():\n    second()\n    shared()\ndef second():\n    first()\n    shared()\ndef shared(): pass\ndef alone(): pass",
    )]);
    let map = all(&snapshot);
    assert_eq!(map["groups"][0]["basis"], "python_module");
    assert_eq!(map["edges"][0]["count"], 4);
    let catalog = Catalog::default();
    let expanded = read(
        &catalog,
        &snapshot,
        json!({"roots":[{"folder":"."}],"by_declaration":true}),
    )
    .unwrap();
    let first = group(&expanded, "first");
    let second = group(&expanded, "second");
    let shared = group(&expanded, "shared");
    let isolated = group(&expanded, "alone");
    assert_eq!(expanded["groups"][isolated]["basis"], "declaration");
    assert_eq!(expanded["edges"].as_array().unwrap().len(), 4);
    for (a, b) in [
        (first, second),
        (second, first),
        (first, shared),
        (second, shared),
    ] {
        assert_eq!(
            expanded["edges"][edge(&expanded, a, b, "candidate")]["count"],
            1
        );
    }
}

#[test]
fn selection_restricts_both_ends_and_ambiguous_calls_do_not_pick_winners() {
    let snapshot = capture(&[(
        "lib.py",
        "def run():\n    save()\ndef save(): pass\ndef save(): pass\ndef other():\n    run()",
    )]);
    let catalog = Catalog::default();
    let map = all(&snapshot);
    assert!(
        map["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["to"].is_null() && e["kind"] == "unresolved_call")
    );
    let item = &page(&snapshot, json!({"kind":"declarations"}))["items"][0];
    let root = json!({"file":item["file"],"version":item["version"],"entity":item["entity"]});
    let query = json!({"roots":[root]});
    let map = read(&catalog, &snapshot, query.clone()).unwrap();
    assert_eq!(map["groups"][0]["declarations"], 1);
    assert_eq!(map["edges"].as_array().unwrap().len(), 1);
    assert_eq!(map["edges"][0]["kind"], "unresolved_call");
    let mut bad = query;
    bad["roots"][0]["version"] = json!("wrong");
    assert!(read(&catalog, &snapshot, bad).is_err());
    assert!(read(&catalog, &snapshot, json!({"roots":[]})).is_err());
}

#[test]
fn counts_open_complete_bounded_pages_and_source_only_files_keep_their_limits() {
    let code = (0..49)
        .map(|n| format!("def work{n}(): pass\n"))
        .collect::<String>();
    let snapshot = capture(&[("work.py", &code)]);
    let catalog = Catalog::default();
    let detail = |offset| {
        read(&catalog,&snapshot,json!({"roots":[{"folder":"."}],"detail":{"kind":"declarations","index":0},"offset":offset})).unwrap()
    };
    assert_eq!(all(&snapshot)["groups"][0]["declarations"], 49);
    assert_eq!(detail(0)["items"].as_array().unwrap().len(), 32);
    assert_eq!(detail(0)["next"], 32);
    assert_eq!(detail(32)["items"][16]["source"]["name"], "work48");
    assert!(detail(32)["next"].is_null());
    let other = without_analyzers(&[("bin/task.rb", b"\xff")]);
    let map = read(&catalog, &other, json!({"roots":[{"folder":"."}]})).unwrap();
    assert_eq!(map["groups"][0]["basis"], "file");
    assert_eq!(map["coverage"]["unavailable"], 1);
    assert_eq!(map["groups"][0]["label"], "bin/task.rb");
}

#[test]
fn written_relationships_and_candidate_calls_work_for_every_analyzer() {
    for (file, source, peer, code, kind) in [
        (
            "a.py",
            "from .b import emit\ndef run(): emit()",
            "b.py",
            "def emit(): pass",
            "import",
        ),
        (
            "a.rb",
            "require_relative 'b'\ndef run; emit(); end",
            "b.rb",
            "def emit; end",
            "require",
        ),
        (
            "a.rs",
            "mod b; fn run(){ b::emit(); }",
            "b.rs",
            "pub fn emit() {}",
            "module",
        ),
        (
            "a.cpp",
            "#include \"b.cpp\"\nvoid run(){ emit(); }",
            "b.cpp",
            "void emit() {}",
            "include",
        ),
        (
            "a.c",
            "#include \"b.c\"\nvoid run(){ emit(); }",
            "b.c",
            "void emit() {}",
            "include",
        ),
        (
            "a.ts",
            "import {emit} from './b.ts'; function run(){ emit(); }",
            "b.ts",
            "export function emit() {}",
            "import",
        ),
        (
            "a.tsx",
            "import {emit} from './b.tsx'; function run(){ emit(); }",
            "b.tsx",
            "export function emit() {}",
            "import",
        ),
        (
            "a.js",
            "import {emit} from './b.js'; function run(){ emit(); }",
            "b.js",
            "export function emit() {}",
            "import",
        ),
        (
            "front/A.java",
            "package front;\nimport back.B;\nclass A { void run() { B.emit(); }}",
            "back/B.java",
            "package back;\nclass B { static void emit() {} }",
            "import",
        ),
        (
            "A.cs",
            "using Back;\nnamespace Front {class A {void Run() { B.Emit(); }}}",
            "B.cs",
            "namespace Back {class B {public static void Emit(){}}}",
            "import",
        ),
    ] {
        let snapshot = capture(&[(file, source), (peer, code), ("__init__.py", "")]);
        let map = all(&snapshot);
        let assign = |path| {
            let doc = snapshot.file_by_path(path).unwrap();
            json!({"file":doc.id(),"version":doc.version()})
        };
        let grouped = read(
            &Catalog::default(),
            &snapshot,
            json!({
                "roots":[{"folder":"."}],"responsibilities":[
                    {"name":"Send","members":[assign(file)]},
                    {"name":"Storage","shared":true,"members":[assign(peer)]}
                ]
            }),
        )
        .unwrap();
        let send = group(&grouped, "Send");
        let storage = group(&grouped, "Storage");
        edge(&grouped, send, storage, kind);
        edge(&grouped, send, storage, "candidate");
        assert_eq!(grouped["coverage"], map["coverage"]);
        let edges = map["edges"].as_array().unwrap();
        let reference = edges
            .iter()
            .find(|e| e["kind"] == kind && !e["to"].is_null())
            .unwrap_or_else(|| panic!("Missing {kind} for {file}: {map}"));
        assert!(
            edges.iter().any(|e| e["kind"] == "candidate"
                && e["from"] == reference["from"]
                && e["to"] == reference["to"]),
            "{file}: {map}"
        );
    }
}

#[test]
fn shared_package_members_and_rust_receiver_bindings_retain_their_evidence() {
    let snapshot = capture(&[
        ("package.json", r#"{"name":"studio"}"#),
        ("start.js", "import {open} from './jobs.ts'; open();"),
        ("jobs.ts", "export function open() {}"),
        (
            "src/lib.rs",
            "struct Job; impl Job { fn run(&self) { self.fire(); } fn fire(&self) {} }",
        ),
        ("Cargo.toml", "[package]\nname='jobs'\nversion='0.1.0'\n"),
    ]);
    let map = all(&snapshot);
    let web = group(&map, "studio");
    assert_eq!(map["groups"][web]["files"], 2);
    assert_eq!(map["groups"][web]["basis"], "package_json");
    edge(&map, web, web, "candidate");
    edge(&map, web, web, "import");
    let rust = group(&map, "jobs");
    edge(&map, rust, rust, "bound");
}

#[test]
fn component_scope_does_not_change_dependency_matrix_or_include_another_folder() {
    let snapshot = capture(&[
        (
            "one/cli.ts",
            "import {doWork} from '../two/lib.ts'; function run() { doWork(); }",
        ),
        ("two/lib.ts", "export function doWork() {}"),
    ]);
    let matrix = || {
        serde_json::to_value(vizzi_core::dependency_matrix::project(&snapshot, ".", 0).unwrap())
            .unwrap()
    };
    let before = matrix();
    let catalog = Catalog::default();
    let selected = read(&catalog, &snapshot, json!({"roots":[{"folder":"one"}]})).unwrap();
    assert_eq!(selected["groups"].as_array().unwrap().len(), 1);
    assert!(
        selected["edges"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["to"].is_null())
    );
    let together = read(&catalog, &snapshot, json!({"roots":[{"folder":"."}]})).unwrap();
    assert_eq!(together["groups"].as_array().unwrap().len(), 2);
    edge(&together, 0, 1, "import");
    edge(&together, 0, 1, "candidate");
    assert_eq!(before, matrix());
}

#[test]
fn changing_grouping_or_capture_invalidates_the_cached_graph() {
    let snapshot = capture(&[
        (
            "app.js",
            "export {save} from './save.js'; function first(){save();} function other() {}",
        ),
        ("save.js", "export function save() {}"),
    ]);
    let catalog = Catalog::default();
    let query =
        |by_declaration: bool| json!({"roots":[{"folder":"."}],"by_declaration":by_declaration});
    let modules = read(&catalog, &snapshot, query(false)).unwrap();
    edge(&modules, 0, 1, "re_export");
    let declarations = read(&catalog, &snapshot, query(true)).unwrap();
    assert_eq!(declarations["groups"].as_array().unwrap().len(), 3);
    assert_eq!(declarations["edges"].as_array().unwrap().len(), 1);
    assert_eq!(read(&catalog, &snapshot, query(false)).unwrap(), modules);
    let other = capture(&[("app.js", "function first() {}")]);
    let changed = read(&catalog, &other, query(false)).unwrap();
    assert_eq!(changed["snapshot"], other.id().as_str());
    assert_eq!(changed["edges"], json!([]));
}

#[test]
fn large_scopes_are_explicit_and_declaration_selections_exclude_file_calls() {
    let source = (0..1025)
        .map(|i| format!("def act{i}(): pass\n"))
        .collect::<String>();
    let snapshot = capture(&[("actions.py", &source)]);
    let catalog = Catalog::default();
    assert_eq!(all(&snapshot)["groups"][0]["declarations"], 1025);
    assert!(
        read(
            &catalog,
            &snapshot,
            json!({"roots":[{"folder":"."}],"by_declaration":true})
        )
        .is_err()
    );
    let file = capture(&[("web.ts", "function fire() {} fire();")]);
    let rows = page(&file, json!({"kind":"declarations"}));
    let one = &rows["items"][0];
    let key = json!({"file":one["file"],"version":one["version"],"entity":one["entity"]});
    assert_eq!(
        read(&catalog, &file, json!({"roots":[key]})).unwrap()["edges"],
        json!([])
    );
    assert_eq!(all(&file)["edges"][0]["count"], 1);
}

#[test]
fn a_large_group_preserves_every_occurrence_across_pages() {
    let code = format!("fn main(){{ {} }} fn part(){{}}", "part();".repeat(65));
    let snapshot = capture(&[("single.rs", &code)]);
    let catalog = Catalog::default();
    let detail = |offset| {
        read(&catalog,&snapshot,json!({"roots":[{"folder":"."}],"detail":{"kind":"occurrences","index":0},"offset":offset})).unwrap()
    };
    assert_eq!(all(&snapshot)["edges"][0]["count"], 65);
    assert_eq!(detail(32)["next"], 64);
    let last = detail(64);
    assert_eq!(last["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        last["items"][0]["source"]["column"],
        code.rfind("part();").unwrap()
    );
    assert_eq!(last["items"][0]["target"]["name"], "part");
}

#[test]
fn a_go_import_points_to_the_package_even_when_its_first_file_is_not_selected() {
    let snapshot = capture(&[
        ("go.mod", "module sample.app\n"),
        (
            "main.go",
            "package main\nimport \"sample.app/units\"\nfunc main(){units.Run()}",
        ),
        ("units/a.go", "package units\nconst limit = 3\n"),
        ("units/b.go", "package units\nfunc Run() {}"),
    ]);
    let file = |path: &str| {
        let doc = snapshot.file_by_path(path).unwrap();
        json!({"file":doc.id(),"version":doc.version()})
    };
    let query = json!({"roots":[file("main.go"),file("units/b.go")]});
    let map = read(&Catalog::default(), &snapshot, query).unwrap();
    let units = group(&map, "sample.app/units");
    edge(&map, 0, units, "import");
    edge(&map, 0, units, "candidate");
    assert_eq!(map["groups"][units]["files"], 1);
}

#[test]
fn duplicate_declaration_names_on_one_line_have_distinct_locations() {
    let snapshot = capture(&[("cmd.js", "function run(){} function run(){}")]);
    let map = read(
        &Catalog::default(),
        &snapshot,
        json!({"roots":[{"folder":"."}],"by_declaration":true}),
    )
    .unwrap();
    assert_ne!(map["groups"][0]["root"], map["groups"][1]["root"]);
}

fn detail(snapshot: &Snapshot, kind: &str, index: usize) -> Value {
    read(
        &Catalog::default(),
        snapshot,
        json!({"roots":[{"folder":"."}],"detail":{"kind":kind,"index":index}}),
    )
    .unwrap()["items"]
        .clone()
}

#[test]
fn type_counts_and_pages_include_aliases_delegates_and_annotations() {
    for (file, text, kind) in [
        ("handle.c", "typedef int Handle;\nint count;", "typedef"),
        ("handle.cpp", "using Handle = int;\nvoid read() {}", "alias"),
        (
            "Handle.cs",
            "namespace Api { public delegate void Handle(); }",
            "delegate",
        ),
        (
            "api/Handle.java",
            "package api; public @interface Handle {}",
            "annotation",
        ),
    ] {
        let snapshot = capture(&[(file, text)]);
        let map = all(&snapshot);
        assert_eq!(map["groups"][0]["types"], 1, "{file}: {map}");
        let rows = detail(&snapshot, "types", 0);
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["source"]["name"], "Handle");
        assert_eq!(rows[0]["source"]["kind"], kind);
        assert_eq!(rows[0]["source"]["path"], file);
    }
}

#[test]
fn nested_csharp_usings_keep_their_enclosing_namespace_and_written_locations() {
    let snapshot = capture(&[
        (
            "Front.cs",
            "namespace Front {\n using Back;\n class A {}\n}\nnamespace Tools {\n#if FEATURE\n using Back;\n#else\n using Back;\n#endif\n class B {}\n}",
        ),
        ("Back.cs", "namespace Back { class C {} }"),
    ]);
    let map = all(&snapshot);
    let back = group(&map, "Back");
    for (label, lines) in [("Front", vec![2]), ("Tools", vec![7, 9])] {
        let i = edge(&map, group(&map, label), back, "import");
        assert_eq!(map["edges"][i]["count"], lines.len());
        let sites = detail(&snapshot, "occurrences", i);
        assert_eq!(
            sites
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["source"]["line"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            lines
        );
    }
    assert_eq!(map["coverage"]["imports_limited"], 0);
}

#[test]
fn nested_csharp_imports_share_one_budget_with_file_level_usings() {
    for (n, limited) in [(127, 0), (128, 1)] {
        let text = format!(
            "using Back;\nnamespace Front {{\n{}class A {{}} }}",
            "using Back;\n".repeat(n)
        );
        let snapshot = capture(&[
            ("Front.cs", &text),
            ("Back.cs", "namespace Back { class B {} }"),
        ]);
        let map = all(&snapshot);
        let i = edge(&map, group(&map, "Front"), group(&map, "Back"), "import");
        assert_eq!(map["edges"][i]["count"], 128);
        assert_eq!(map["coverage"]["imports_limited"], limited);
    }
}

#[test]
fn exact_ruby_requires_reach_files_spanning_groups_without_selecting_a_module() {
    for code in [
        "module One\nend\ndef helper; end",
        "module One\nend\nmodule Two\nend",
    ] {
        let snapshot = capture(&[
            ("a.rb", "require_relative 'b'\nrequire_relative 'b'\n"),
            ("b.rb", code),
        ]);
        let map = all(&snapshot);
        let to = group(&map, "b.rb");
        let link = edge(&map, group(&map, "a.rb"), to, "require");
        assert_eq!(map["edges"][link]["count"], 2);
        assert_eq!(map["groups"][to]["basis"], "file");
        assert_eq!(map["groups"][to]["files"], 1);
        assert_eq!(detail(&snapshot, "files", to)[0]["source"]["path"], "b.rb");
        assert_eq!(
            detail(&snapshot, "occurrences", link)[1]["source"]["line"],
            2
        );
    }
}

#[test]
fn ruby_calls_without_an_owner_belong_to_the_file() {
    let snapshot = capture(&[(
        "job.rb",
        "module Jobs\n def self.run; end\nend\nJobs.run()\n",
    )]);
    let map = all(&snapshot);
    let jobs = group(&map, "Jobs");
    let file = group(&map, "job.rb");
    let i = edge(&map, file, jobs, "candidate");
    let sites = detail(&snapshot, "occurrences", i);
    assert_eq!(sites[0]["source"]["line"], 4);
    assert_eq!(sites[0]["target"]["line"], 2);
    assert_eq!(map["groups"][file]["declarations"], 0);
    assert_eq!(map["edges"].as_array().unwrap().len(), 1);
    let module_only = all(&capture(&[(
        "job.rb",
        "module Jobs\n def self.run; end\nend\n",
    )]));
    assert_eq!(module_only["groups"].as_array().unwrap().len(), 1);
}

#[test]
fn java_imports_include_only_top_level_annotation_interfaces() {
    let snapshot = capture(&[
        (
            "front/App.java",
            "package front;\nimport back.Flags;\nimport back.Nested;\nclass App {}",
        ),
        (
            "back/Flags.java",
            "package back; public @interface Flags {} class Other { @interface Nested {} }",
        ),
    ]);
    let map = all(&snapshot);
    let link = edge(&map, group(&map, "front"), group(&map, "back"), "import");
    assert_eq!(map["edges"][link]["count"], 1);
    assert_eq!(
        detail(&snapshot, "occurrences", link)[0]["source"]["spelling"],
        "back.Flags"
    );
    assert!(
        map["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "import" && e["to"].is_null())
    );
}

#[test]
fn cpp_terminal_names_handle_trivia_and_long_qualifiers_before_matching() {
    for qualifier in [
        "A:: ".to_owned(),
        "A:: /*comment*/ ".to_owned(),
        format!("{}::", "A".repeat(300)),
    ] {
        let source = format!("void {qualifier}run() {{}}\nvoid start() {{ a.run(); }}");
        let snapshot = capture(&[("one.cpp", &source)]);
        let map = all(&snapshot);
        let i = edge(&map, 0, 0, "candidate");
        assert_eq!(detail(&snapshot, "occurrences", i)[0]["target"]["line"], 1);
        let competing = all(&capture(&[
            ("one.cpp", &source),
            ("two.cpp", "void B::run() {}"),
        ]));
        assert!(
            competing["edges"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e["to"].is_null()),
            "{competing}"
        );
        assert_eq!(competing["edges"][0]["kind"], "unresolved_call");
    }
}

#[test]
fn cpp_terminal_at_the_identifier_limit_can_still_match() {
    let name = "x".repeat(128);
    let qualifier = "A".repeat(vizzi_core::calls::SPELLING_BYTES);
    let text = format!("void {qualifier}::{name}() {{}}\nvoid caller() {{ {name}(); }}");
    let snapshot = capture(&[("test.cpp", &text)]);
    let map = all(&snapshot);
    let i = edge(&map, 0, 0, "candidate");
    let row = &detail(&snapshot, "occurrences", i)[0];
    assert_eq!(row["source"]["spelling"], name);
    assert_eq!(row["target"]["line"], 1);
}

#[test]
fn ruby_path_matching_does_not_promote_a_declaration_to_a_whole_file() {
    let snapshot = capture(&[
        ("main.rb", "require_relative 'jobs'"),
        ("jobs.rb", "module Jobs\n def self.run; end\nend"),
    ]);
    let map = all(&snapshot);
    edge(&map, group(&map, "main.rb"), group(&map, "Jobs"), "require");
    let files = page(&snapshot, json!({"kind":"files","filter":"main.rb"}));
    let source = &files["items"][0];
    let declarations = page(&snapshot, json!({"kind":"declarations","filter":"run"}));
    let target = &declarations["items"][0];
    let subset = read(
        &Catalog::default(),
        &snapshot,
        json!({"roots":[
            {"file":source["file"],"version":source["version"]},
            {"file":target["file"],"version":target["version"],"entity":target["entity"]}
        ]}),
    )
    .unwrap();
    assert!(
        subset["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "require" && e["to"].is_null())
    );
}

#[path = "responsibilities.rs"]
mod responsibilities;

#[test]
fn dense_components_keep_late_calls_and_page_their_evidence() {
    let rust = format!("fn run() {{ {} }}", "work();".repeat(4096));
    let python = "task()\n".repeat(4096);
    let snapshot = capture(&[
        ("a.rs", &rust),
        ("b.rs", &rust),
        ("c.py", &python),
        ("d.py", &python),
        ("last.py", "def task(): pass\ntask()\n"),
    ]);
    let map = all(&snapshot);
    let total = map["edges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|edge| edge["count"].as_u64().unwrap())
        .sum::<u64>();
    assert_eq!(total, 16_385);
    assert_eq!(map["coverage"]["boundaries_limited"], 0);
    let index = map["edges"]
        .as_array()
        .unwrap()
        .iter()
        .position(|edge| edge["count"] == 4096)
        .unwrap();
    let page = read(
        &Catalog::default(),
        &snapshot,
        json!({
            "roots":[{"folder":"."}], "detail":{"kind":"occurrences","index":index}, "offset":4064
        }),
    )
    .unwrap();
    assert_eq!(page["items"].as_array().unwrap().len(), 32);
    assert_eq!(page["matching"], 4096);
}
