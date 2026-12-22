//! Source selection is independent of deployment and uses captured metadata only.
use serde_json::{Value, json};
use std::sync::Arc;
use vizzi_core::{
    analysis::Languages,
    architecture::implementation,
    capture::CapturePlan,
    model::{Document, Snapshot, WorkspaceId},
    policy::PolicyConfig,
};

fn capture(files: &[(&str, &str)]) -> Snapshot {
    let workspace = WorkspaceId::derive(&[b"implementation"]);
    let languages = Languages::builtin().unwrap();
    let plan = CapturePlan::new(PolicyConfig::default(), &languages).unwrap();
    let documents = files
        .iter()
        .map(|&(path, text)| {
            let classification = plan.policy().classify(path).unwrap().unwrap();
            let analyses = classification
                .assigned_language()
                .map(|language| {
                    languages
                        .select(language)
                        .unwrap()
                        .create()
                        .unwrap()
                        .analyze(text.as_bytes())
                        .unwrap()
                })
                .into_iter()
                .collect();
            Arc::new(
                Document::capture(
                    workspace.clone(),
                    path.into(),
                    text.as_bytes(),
                    analyses,
                    classification,
                )
                .unwrap(),
            )
        })
        .collect();
    plan.snapshot(workspace, documents).unwrap()
}

fn page(snapshot: &Snapshot, query: Value) -> Value {
    serde_json::to_value(
        implementation::select(snapshot, &serde_json::from_value(query).unwrap()).unwrap(),
    )
    .unwrap()
}

#[test]
fn targets_follow_execution_landmarks_across_the_builtin_analyzers() {
    let files = [
        ("app.rs", "fn main() {}"),
        ("go/run.go", "package main\nfunc main() {}"),
        ("main.c", "int main(void) { return 0; }"),
        ("main.cpp", "int main() { return 0; }"),
        (
            "Launcher.java",
            "class Launcher { public static void main(String[] args) {} }",
        ),
        ("Tool.cs", "class Tool { static void Main() {} }"),
        ("runner/__main__.py", "def run(): pass"),
        ("tool.rb", "if __FILE__ == $0\n  run\nend"),
        ("start.js", "if (require.main === module) run();"),
        ("start.ts", "if (import.meta.main) run();"),
        ("start.tsx", "if (import.meta.main) run();"),
        ("library/main.rs", "mod test { fn main() {} }"),
        ("compose.yaml", "services: {}"),
    ];
    let snapshot = capture(&files);
    let view = vizzi_core::architecture::discover(
        &snapshot,
        vizzi_core::architecture::providers(),
        Default::default(),
    )
    .unwrap();
    assert!(view.providers.iter().all(|p| p.id != "programs"));
    assert!(view.map.is_none_or(|g| g.nodes.is_empty()));
    let targets = page(&snapshot, json!({"kind":"targets"}));
    let rows = targets["items"].as_array().unwrap();
    for (path, _) in &files[..11] {
        let item = rows
            .iter()
            .find(|row| row["path"] == *path)
            .unwrap_or_else(|| panic!("{path}"));
        assert_eq!(
            item["version"],
            snapshot.file_by_path(path).unwrap().version().as_str()
        );
        assert_eq!(
            item["target"],
            if path.ends_with(".py") {
                "Entry module filename"
            } else {
                "Entry point in captured syntax"
            }
        );
    }
    assert_eq!(targets["matching"], 11);
    assert_eq!(targets["files"], 12);
}

#[test]
fn overlapping_roots_do_not_duplicate_files_or_leak_siblings() {
    let snapshot = capture(&[
        ("app/run.py", "def run(): pass"),
        ("app/lib/ops.rs", "fn detail() {}"),
        ("app-next/job.go", "package job\nfunc Send() {}"),
        ("other/job.go", "package job\nfunc Send() {}"),
        ("compose.yaml", "services: {}"),
    ]);
    let folders = page(&snapshot, json!({"kind":"folders","filter":"APP"}));
    assert_eq!(folders["matching"], 3);
    assert_eq!(folders["items"][2]["path"], "app/lib");
    let job = snapshot.file_by_path("other/job.go").unwrap();
    let roots =
        json!([{"folder":"app"},{"folder":"app/lib"},{"file":job.id(),"version":job.version()}]);
    let files = page(&snapshot, json!({"kind":"files","roots":roots}));
    assert_eq!(files["matching"], 3);
    assert_eq!(files["items"][2]["path"], "other/job.go");
    let declarations = page(
        &snapshot,
        json!({"kind":"declarations","roots":roots,"filter":"SEND"}),
    );
    assert_eq!(declarations["matching"], 1);
    assert_eq!(declarations["items"][0]["line"], 2);
    assert_eq!(declarations["items"][0]["language"], "go");
}

#[test]
fn declarations_in_the_same_file_can_be_chosen_individually_or_combined() {
    let snapshot = capture(&[(
        "tools.py",
        "def first(): pass\ndef second(): pass\ndef third(): pass",
    )]);
    let doc = snapshot.file_by_path("tools.py").unwrap();
    let all = page(&snapshot, json!({"kind":"declarations"}));
    let root = |i: usize| json!({"file":doc.id(),"version":doc.version(),"entity":all["items"][i]["entity"]});
    let one = page(&snapshot, json!({"kind":"declarations","roots":[root(1)]}));
    assert_eq!(one["matching"], 1);
    assert_eq!(one["items"][0]["name"], "second");
    assert_eq!(one["items"][0]["line"], 2);
    let two = page(
        &snapshot,
        json!({"kind":"declarations","roots":[root(0),root(2)]}),
    );
    assert_eq!(two["matching"], 2);
    assert_eq!(two["files"], 1);
    assert_eq!(
        page(
            &snapshot,
            json!({"kind":"declarations","roots":[root(0),{"folder":"."}]})
        )["matching"],
        3
    );
    for invalid in [
        json!({"file":doc.id(),"version":doc.version(),"entity":"missing"}),
        json!({"file":doc.id(),"version":"other"}),
        json!({"file":"unknown","version":doc.version()}),
        json!({"folder":"tool"}),
        json!({"folder":""}),
    ] {
        let query =
            serde_json::from_value(json!({"kind":"files","roots":[{"folder":"."},invalid]}))
                .unwrap();
        assert!(implementation::select(&snapshot, &query).is_err());
    }
}

#[test]
fn paging_is_over_matched_items_and_rejects_oversized_requests() {
    let source: String = (0..65)
        .map(|i| format!("fn action_{i}() {{}}\nfn other_{i}() {{}}\n"))
        .collect();
    let snapshot = capture(&[("src/commands.rs", &source)]);
    let query = |offset: usize| {
        page(
            &snapshot,
            json!({"kind":"declarations","filter":"action_","offset":offset}),
        )
    };
    let first = query(0);
    assert_eq!(first["matching"], 65);
    assert_eq!(first["items"].as_array().unwrap().len(), 32);
    assert_eq!(first["next"], 32);
    assert_eq!(first["previous"], 0);
    assert_eq!(query(64)["previous"], 32);
    assert_eq!(query(32)["items"][0]["name"], "action_32");
    assert_eq!(query(33)["next"], Value::Null);
    let last = query(64);
    assert_eq!(last["items"].as_array().unwrap().len(), 1);
    assert_eq!(last["items"][0]["name"], "action_64");
    assert!(last["next"].is_null());
    assert_eq!(query(usize::MAX)["items"], json!([]));
    for (count, bytes, valid) in [(16, 256, true), (17, 0, false), (1, 257, false)] {
        let query = serde_json::from_value(json!({"kind":"files","roots":vec![json!({"folder":"."});count],"filter":"a".repeat(bytes)})).unwrap();
        assert_eq!(implementation::select(&snapshot, &query).is_ok(), valid);
    }
}

#[test]
fn filters_keep_coverage_and_distinguish_entry_files_from_a_chosen_declaration() {
    let snapshot = capture(&[
        ("src/main.rs", "fn main() {}\nfn helper() {}"),
        ("src/nested/part.rs", "fn ok() {}\nfn bad( {"),
        ("src/nested/header.h", "void helper();"),
        ("src/nested/tool.go", "package main\nfunc main() {}"),
    ]);
    let files = page(&snapshot, json!({"kind":"files","filter":"nested"}));
    assert_eq!(files["matching"], 3);
    assert_eq!(files["files"], 4);
    assert_eq!(files["partial"], 1);
    assert_eq!(files["unavailable"], 1);
    let folders = page(&snapshot, json!({"kind":"folders"}));
    assert_eq!(folders["matching"], 3);
    assert_eq!(folders["items"][0]["path"], ".");
    assert_eq!(
        page(&snapshot, json!({"kind":"targets","filter":"tool"}))["matching"],
        1
    );
    let declarations = page(&snapshot, json!({"kind":"declarations","filter":"main.rs"}));
    assert_eq!(declarations["matching"], 2);
    let helper = &declarations["items"][1];
    let chosen =
        json!({"file":helper["file"],"version":helper["version"],"entity":helper["entity"]});
    assert_eq!(
        page(&snapshot, json!({"kind":"targets","roots":[chosen]}))["matching"],
        0
    );
    assert_eq!(
        page(&snapshot, json!({"kind":"files","roots":[chosen]}))["matching"],
        1
    );
}

#[test]
fn declaration_positions_use_byte_offsets_within_the_name_line() {
    let prefix = format!("/*{}*/ function ", "é".repeat(850));
    let text = format!("// heading\r\n{prefix}run() {{}}\n");
    let snapshot = capture(&[("cli.js", &text), ("lib.rs", "fn read() {}")]);
    let rows = page(&snapshot, json!({"kind":"declarations"}));
    let js = &rows["items"][0];
    assert_eq!(js["name"], "run");
    assert_eq!(js["line"], 2);
    assert_eq!(js["column"], prefix.len());
    assert_eq!(rows["items"][1]["column"], 3);
}

fn without_analyzers(files: &[(&str, &[u8])]) -> Snapshot {
    let workspace = WorkspaceId::derive(&[b"no-analyzers"]);
    let plan = CapturePlan::new(PolicyConfig::default(), &Languages::new(vec![]).unwrap()).unwrap();
    let documents = files
        .iter()
        .map(|&(path, bytes)| {
            let classification = plan.policy().classify(path).unwrap().unwrap();
            Arc::new(
                Document::capture(
                    workspace.clone(),
                    path.into(),
                    bytes,
                    vec![],
                    classification,
                )
                .unwrap(),
            )
        })
        .collect();
    plan.snapshot(workspace, documents).unwrap()
}

#[test]
fn missing_analyzers_keep_entry_modules_files_and_folder_suggestions() {
    let snapshot = without_analyzers(&[
        ("bin/__main__.py", b"run()"),
        ("bin/job.rs", b"fn main() {}"),
        ("compose.yaml", b"services: {job: {build: ./bin}}"),
        ("config/Cargo.toml", b"[package]"),
    ]);
    let targets = page(&snapshot, json!({"kind":"targets"}));
    assert_eq!(targets["files"], 2);
    assert_eq!(targets["unavailable"], 2);
    assert_eq!(targets["matching"], 1);
    let target = &targets["items"][0];
    assert_eq!(target["path"], "bin/__main__.py");
    assert_eq!(target["target"], "Entry module filename");
    assert_eq!(target["encoding"], "utf8");
    assert_eq!(target["line"], 1);
    let selection = json!({"file":target["file"], "version":target["version"]});
    assert_eq!(
        page(&snapshot, json!({"kind":"files","roots":[selection]}))["matching"],
        1
    );
    let folder = page(
        &snapshot,
        json!({"kind":"files","roots":[{"folder":"bin"}]}),
    );
    assert_eq!(folder["matching"], 2);
    assert_eq!(folder["items"][1]["language"], "rust");
    let declarations = page(&snapshot, json!({"kind":"declarations"}));
    assert_eq!(declarations["matching"], 0);
    let map = vizzi_core::architecture::discover(
        &snapshot,
        vizzi_core::architecture::providers(),
        Default::default(),
    )
    .unwrap()
    .map
    .unwrap();
    assert_eq!(map.nodes["job"].root.as_deref(), Some("bin"));
}

#[test]
fn unavailable_text_stays_selectable_without_inventing_a_line() {
    let snapshot = without_analyzers(&[("bin/__main__.py", b"\xff"), ("main.c", b"\xff")]);
    for kind in ["files", "targets"] {
        let selected = page(&snapshot, json!({"kind":kind}));
        let item = &selected["items"][0];
        assert_eq!(item["path"], "bin/__main__.py");
        assert_eq!(item["encoding"], "unsupported");
        assert!(item["line"].is_null());
        let scope = json!({"file":item["file"],"version":item["version"]});
        let files = page(&snapshot, json!({"kind":"files","roots":[scope]}));
        assert_eq!(files["matching"], 1);
        assert_eq!(files["unavailable"], 1);
    }
}

#[test]
fn display_limits_keep_complete_names_searchable_and_distinct() {
    let common = format!("{}{}", "a".repeat(127), "é".repeat(1024));
    let text = format!(
        "def {common}begin(): pass\ndef {common}finish(): pass\ndef {}(): pass",
        "b".repeat(128)
    );
    let snapshot = capture(&[("jobs.py", &text)]);
    let result = page(&snapshot, json!({"kind":"declarations"}));
    let rows = result["items"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    for item in &rows[..2] {
        assert_eq!(item["name"].as_str().unwrap().len(), 127);
        assert_eq!(item["name_truncated"], true);
    }
    assert_eq!(rows[2]["name"].as_str().unwrap().len(), 128);
    assert_eq!(rows[2]["name_truncated"], false);
    assert_ne!(rows[0]["entity"], rows[1]["entity"]);
    let filtered = page(&snapshot, json!({"kind":"declarations","filter":"FINISH"}));
    assert_eq!(filtered["matching"], 1);
    assert_eq!(filtered["items"][0], rows[1]);
    let chosen =
        json!({"file":rows[1]["file"],"version":rows[1]["version"],"entity":rows[1]["entity"]});
    assert_eq!(
        page(&snapshot, json!({"kind":"declarations","roots":[chosen]}))["items"],
        filtered["items"]
    );
}

#[path = "implementation/components.rs"]
mod components;

#[path = "implementation/boundaries.rs"]
mod boundaries;

#[path = "implementation/traces.rs"]
mod traces;

#[test]
fn programs_point_to_entry_sites_and_separate_recovered_bodies_from_landmarks() {
    let snapshot = capture(&[
        ("good.c", "// banner\n\nint main(void){return 0;}"),
        (
            "partial.c",
            "// banner\nint main(int argc,char **argv){ int x = ; return argc; }",
        ),
        ("partial.rs", "fn utility(){}\nfn main(){ let = ; }"),
        ("broken.rs", "fn main(x:) { let = ; }"),
        ("local.cpp", "namespace local { int main(){ int x = ; } }"),
        ("broken.c", "int main(int, @@) { return 0; }"),
    ]);
    let entries = page(&snapshot, json!({"kind":"targets"}));
    let item = |path: &str| {
        entries["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["path"] == path)
            .unwrap()
    };
    assert_eq!(item("good.c")["line"], 3);
    for id in ["partial.c", "partial.rs"] {
        assert_eq!(item(id)["line"], 2);
        assert_eq!(
            item(id)["target"],
            "Entry signature · body needs syntax recovery"
        );
    }
    assert_eq!(entries["matching"], 3);
}

#[test]
fn support_file_names_leave_application_targets_visible_and_can_be_included() {
    let s = capture(&[
        ("cmd/main.rs", "fn main(){}"),
        ("cmd/test.rs", "fn main(){}"),
        ("cmd/demo.py", "if __name__ == '__main__': main()"),
        (
            "cmd/Example.java",
            "class Example { public static void main(String[] args) {} }",
        ),
        ("cmd/build.rs", "fn main(){}"),
        ("cmd/cli_test.go", "package main\nfunc main(){}"),
        (
            "cmd/TestHarness.cs",
            "class TestHarness { static void Main(){} }",
        ),
    ]);
    let visible = page(&s, json!({"kind":"targets"}));
    assert_eq!(visible["matching"], 1);
    assert_eq!(visible["items"][0]["path"], "cmd/main.rs");
    assert_eq!(visible["hidden_support"], 6);
    let all = page(&s, json!({"kind":"targets","include_support":true}));
    assert_eq!(all["matching"], 7);
    assert_eq!(page(&s, json!({"kind":"files"}))["matching"], 7);
}

#[test]
fn saved_links_recheck_each_service_and_every_root_in_the_new_capture() {
    use vizzi_core::architecture::{Query, paging, providers};
    let snapshot = |code: &str| {
        capture(&[
            (
                "compose.yaml",
                "services: {front: {depends_on: [api]}, api: {}, tasks: {}, other: {}}",
            ),
            ("ui/app.js", "function run(){return 1}"),
            ("backend/api.py", code),
        ])
    };
    let original = snapshot("def first(): pass\ndef second(): pass");
    let declaration = original.file_by_path("compose.yaml").unwrap().id();
    let file = original.file_by_path("backend/api.py").unwrap();
    let api = json!({"file":file.id(),"version":file.version()});
    let mut function = api.clone();
    function["entity"] = json!(file.entry(1).unwrap().id);
    let mut links = json!({
        "front":{"declaration":declaration,"roots":[{"folder":"ui"}]},
        "api":{"declaration":declaration,"roots":[{"folder":"backend"},function]},
        "tasks":{"declaration":declaration,"roots":[api]},
        "other":{"declaration":declaration,"roots":[{"folder":"missing"}]},
        "gone":{"declaration":declaration,"roots":[{"folder":"backend"}]}
    });
    let restore = |s: &Snapshot, links: &Value| {
        paging::read(
            s,
            providers(),
            Query::default(),
            &serde_json::from_value(json!({"kind":"source_links","links":links})).unwrap(),
        )
        .unwrap()["items"]
            .clone()
    };
    let items = restore(&original, &links);
    assert_eq!(items.as_object().unwrap().len(), 3);
    assert_eq!(items["api"][1]["name"], "second");
    assert_eq!(items["tasks"][0]["path"], "backend/api.py");
    let changed = snapshot("def replacement(): pass");
    let current = restore(&changed, &links);
    assert_eq!(current, json!({"front":[{"type":"folder","path":"ui"}]}));
    links["api"]["roots"] = json!([{"folder":"backend"}]);
    links["front"]["declaration"] = json!(file.id());
    links["other"]["roots"] = json!([]);
    assert_eq!(
        restore(&changed, &links),
        json!({"api":[{"type":"folder","path":"backend"}]})
    );
    links["api"]["roots"] = json!(vec![json!({"folder":"backend"}); 17]);
    assert_eq!(restore(&changed, &links), json!({}));
}

#[test]
fn saved_links_only_target_workloads_of_a_service_with_selectors() {
    use vizzi_core::architecture::{Query, paging, providers};
    let s = capture(&[
        (
            "k8s/system.yaml",
            "apiVersion: v1\nkind: Service\nmetadata: {name: jobs}\nspec: {selector: {app: jobs}}\n---\napiVersion: v1\nkind: Pod\nmetadata: {name: worker, labels: {app: jobs}}",
        ),
        ("worker/run.go", "package main\nfunc main() {}"),
    ]);
    let link = json!({"declaration":s.file_by_path("k8s/system.yaml").unwrap().id(),"roots":[{"folder":"worker"}]});
    let q = json!({"kind":"source_links","links":{"default/Service/jobs":link,"default/Pod/worker":link}});
    let result = paging::read(
        &s,
        providers(),
        Query::default(),
        &serde_json::from_value(q).unwrap(),
    )
    .unwrap();
    assert_eq!(
        result["items"],
        json!({"default/Pod/worker":[{"type":"folder","path":"worker"}]})
    );
    let compact =
        serde_json::to_value(paging::open(&s, providers(), Query::default(), true).unwrap())
            .unwrap();
    let nodes = &compact["index"]["nodes"];
    assert_eq!(nodes["default/Service/jobs"]["has_workloads"], true);
    assert!(nodes["default/Pod/worker"].get("has_workloads").is_none());
}

#[test]
fn saved_links_admit_the_entire_inventory_and_reject_oversized_batches() {
    use vizzi_core::architecture::{Query, paging, providers};
    let s = capture(&[
        (
            "compose.yml",
            "services: {worker: {depends_on: [db]}, db: {}}",
        ),
        ("app.py", "pass"),
    ]);
    let link =
        json!({"declaration":s.file_by_path("compose.yml").unwrap().id(),"roots":[{"folder":"."}]});
    let mut links = serde_json::Map::new();
    links.insert("worker".to_string(), link.clone());
    for i in 1..4096 {
        links.insert(i.to_string(), link.clone());
    }
    let read = |entries: &serde_json::Map<String, Value>| {
        paging::read(
            &s,
            providers(),
            Query::default(),
            &serde_json::from_value(json!({"kind":"source_links","links":entries})).unwrap(),
        )
    };
    assert_eq!(read(&links).unwrap()["items"]["worker"][0]["path"], ".");
    links.insert("overflow".to_string(), link);
    assert!(read(&links).is_err());
}
