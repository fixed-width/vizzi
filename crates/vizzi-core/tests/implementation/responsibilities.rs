use super::*;

fn file(s: &Snapshot, path: &str) -> Value {
    let doc = s.file_by_path(path).unwrap();
    json!({"file":doc.id(),"version":doc.version()})
}
fn declaration(s: &Snapshot, name: &str) -> Value {
    let page = page(s, json!({"kind":"declarations","filter":name}));
    let item = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == name)
        .unwrap();
    json!({"file":item["file"],"version":item["version"],"entity":item["entity"]})
}
fn query(groups: Value) -> Value {
    json!({"roots":[{"folder":"."}],"responsibilities":groups})
}
fn fixture() -> Snapshot {
    capture(&[
        (
            "views/handlers.py",
            "@router.get('/items')\ndef list_items():\n    list_rows()\n@router.post('/pay')\ndef pay():\n    charge()",
        ),
        (
            "logic/items.py",
            "def list_rows():\n    store()\n    store()",
        ),
        ("logic/payment.py", "def charge():\n    store()"),
        (
            "data/db.py",
            "class Record: pass\ndef store():\n    requests.get('http://db/path')",
        ),
    ])
}
fn plan(s: &Snapshot) -> Value {
    json!([
        {"name":"Inventory","members":[declaration(s,"list_items"),file(s,"logic/items.py")]},
        {"name":"Billing","members":[declaration(s,"pay"),file(s,"logic/payment.py")]},
        {"name":"Repository","shared":true,"members":[file(s,"data/db.py")]}
    ])
}

#[test]
fn cross_file_groups_preserve_source_occurrences_types_boundaries_and_traces() {
    let s = fixture();
    let original = all(&s);
    let catalog = Catalog::default();
    let mut q = query(plan(&s));
    let view = read(&catalog, &s, q.clone()).unwrap();
    assert_eq!(view["coverage"], original["coverage"]);
    let items = group(&view, "Inventory");
    let billing = group(&view, "Billing");
    let repo = group(&view, "Repository");
    // Written decorator calls are file-level sites. Handler markers have an explicit owner.
    let retained = group(&view, "handlers");
    assert_eq!(view["groups"][retained]["declarations"], 0);
    assert_eq!(view["groups"][retained]["entries"], 0);
    assert_eq!(view["groups"].as_array().unwrap().len(), 4);
    assert_eq!(view["groups"][items]["basis"], "responsibility");
    assert_eq!(view["groups"][items]["files"], 2);
    assert_eq!(view["groups"][billing]["declarations"], 2);
    assert_eq!(view["groups"][repo]["basis"], "shared");
    assert_eq!(view["groups"][repo]["types"], 1);
    let shared = edge(&view, items, repo, "candidate");
    assert_eq!(view["edges"][shared]["count"], 2);
    edge(&view, billing, repo, "candidate");
    edge(&view, billing, billing, "candidate");
    q["detail"] = json!({"kind":"occurrences","index":shared});
    let sites = read(&catalog, &s, q.clone()).unwrap();
    assert_eq!(sites["items"][0]["source"]["path"], "logic/items.py");
    assert_eq!(sites["items"][1]["source"]["line"], 3);
    assert_eq!(sites["items"][0]["target"]["name"], "store");
    q["detail"] = json!({"kind":"entries","index":items,"category":"handler"});
    let entries = read(&catalog, &s, q.clone()).unwrap();
    assert_eq!(entries["matching"], 1);
    let anchor = &entries["items"][0]["boundary"];
    q["detail"] = json!({"kind":"operation","direction":"outgoing","start":{"kind":"entries","group":items,"index":anchor["index"]}});
    let trace = read(&catalog, &s, q.clone()).unwrap();
    assert!(
        trace["steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["kind"] == "network" && s["from"] == repo),
        "{trace}"
    );
    assert!(
        !trace["steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["from"] == billing)
    );
    q["detail"] = json!({"kind":"locations","file":declaration(&s,"pay")["file"],"version":declaration(&s,"pay")["version"],"entity":declaration(&s,"pay")["entity"]});
    assert_eq!(read(&catalog, &s, q).unwrap()["items"][0]["group"], billing);
    assert_eq!(
        read(&catalog, &s, json!({"roots":[{"folder":"."}]})).unwrap(),
        original
    );
}

#[test]
fn a_declaration_overrides_a_file_rule_and_removal_restores_the_file_rule() {
    let s = capture(&[(
        "lib.rs",
        "struct App; impl App { pub fn run(&self) { self.save(); } fn save(&self) {} }",
    )]);
    let catalog = Catalog::default();
    let mut groups = json!([{"name":"Run","members":[file(&s,"lib.rs")]},{"name":"Save","members":[declaration(&s,"save")]}]);
    let view = read(&catalog, &s, query(groups.clone())).unwrap();
    edge(&view, group(&view, "Run"), group(&view, "Save"), "bound");
    groups.as_array_mut().unwrap().pop();
    let view = read(&catalog, &s, query(groups)).unwrap();
    edge(&view, group(&view, "Run"), group(&view, "Run"), "bound");
    assert_eq!(view["groups"].as_array().unwrap().len(), 1);
}

#[test]
fn exact_import_sites_and_ownerless_calls_stay_with_the_file_rule() {
    let s = capture(&[
        ("package.json", r#"{"name":"studio"}"#),
        (
            "app.js",
            "import {save} from './db.js'; save(); export function run(){save()}",
        ),
        ("db.js", "export function save() {}"),
    ]);
    let view = read(
        &Catalog::default(),
        &s,
        query(json!([
            {"name":"Boot","members":[file(&s,"app.js")]},
            {"name":"Task","members":[declaration(&s,"run")]},
            {"name":"Database","members":[file(&s,"db.js")]}
        ])),
    )
    .unwrap();
    let boot = group(&view, "Boot");
    let db = group(&view, "Database");
    edge(&view, boot, db, "import");
    edge(&view, boot, db, "candidate");
    edge(&view, group(&view, "Task"), db, "candidate");
    assert_eq!(view["groups"].as_array().unwrap().len(), 3);
}

#[test]
fn rechecking_returns_current_sites_without_silently_applying_moved_or_deleted_members() {
    let old = capture(&[
        ("a.py", "def keep(): pass\ndef gone(): pass"),
        ("b.py", "def stay(): pass"),
    ]);
    let s = capture(&[
        ("a.py", "\n\ndef keep(): pass"),
        ("b.py", "def stay(): pass"),
        ("new.py", "def gone(): pass"),
    ]);
    let members = json!([
        declaration(&old, "keep"),
        declaration(&old, "gone"),
        file(&old, "b.py")
    ]);
    let catalog = Catalog::default();
    let stale = query(json!([{"name":"Job","members":members}]));
    assert!(read(&catalog, &s, stale).is_err());
    let review = read(
        &catalog,
        &s,
        json!({"roots":[{"folder":"."}],"detail":{"kind":"review","members":members}}),
    )
    .unwrap();
    assert_eq!(review["items"][0]["line"], 3);
    assert_ne!(review["items"][0]["version"], members[0]["version"]);
    assert!(review["items"][1].is_null());
    assert_eq!(review["items"][2]["version"], members[2]["version"]);
}

#[test]
fn refuse_duplicate_ambiguous_and_out_of_selection_decisions() {
    let s = fixture();
    let item = declaration(&s, "charge");
    let read = |q| read(&Catalog::default(), &s, q);
    for invalid in [
        json!([{"name":"  ","members":[item]}]),
        json!([{"name":"One","members":[]}]),
        json!([{"name":"One","members":[item,item]}]),
        json!([{"name":"One","members":[item]},{"name":"One","members":[file(&s,"data/db.py")]}]),
        json!([{"name":"One","members":[item]},{"name":"Two","members":[item]}]),
        json!([{"name":"One","members":[{"folder":"."}]}]),
    ] {
        assert!(read(query(invalid)).is_err());
    }
    let mut q = query(plan(&s));
    q["roots"] = json!([{"folder":"logic"}]);
    assert!(read(q).is_err());
    let mut q = query(json!([{"name":"One","members":[file(&s,"logic/payment.py")]}]));
    q["roots"] = json!([item]);
    assert!(read(q).is_err());
    let mut q = query(plan(&s));
    q["by_declaration"] = json!(true);
    assert!(read(q).is_err());
}

#[test]
fn labels_and_membership_have_independent_limits_and_review_respects_the_selection() {
    let files = (0..257)
        .map(|i| format!("src/{i:03}.h"))
        .collect::<Vec<_>>();
    let s = capture(
        &files
            .iter()
            .map(|p| (p.as_str(), "// source"))
            .collect::<Vec<_>>(),
    );
    let all = files.iter().map(|p| file(&s, p)).collect::<Vec<_>>();
    let project = |groups| read(&Catalog::default(), &s, query(groups));
    let review = |n| {
        read(
            &Catalog::default(),
            &s,
            json!({"roots":[{"folder":"."}],"detail":{"kind":"review","members":all[..n]}}),
        )
    };
    assert_eq!(review(256).unwrap()["items"].as_array().unwrap().len(), 256);
    assert!(review(257).is_err());
    let groups = (0..65)
        .map(|i| json!({"name":i.to_string(),"members":[all[i]]}))
        .collect::<Vec<_>>();
    assert!(project(json!(&groups[..64])).is_ok());
    assert!(project(json!(groups)).is_err());
    assert!(project(json!([{"name":"é".repeat(64),"members":all[..256]}])).is_ok());
    for name in ["é".repeat(65), "broken\nlabel".into()] {
        assert!(project(json!([{"name":name,"members":[all[0]]}])).is_err());
    }
    assert!(project(json!([{"name":"Everything","members":all}])).is_err());
}

#[test]
fn split_go_package_keeps_a_package_import_without_attributing_it_to_a_single_file() {
    let s = capture(&[
        ("go.mod", "module example.org/app"),
        (
            "web/run.go",
            "package web\nimport \"example.org/app/data\"\nfunc Run(){ data.Read() }",
        ),
        ("data/read.go", "package data\nfunc Read() {}"),
        ("data/write.go", "package data\nfunc Write() {}"),
        ("idle.h", "// retained"),
    ]);
    let groups = json!([{"name":"Reads","members":[file(&s,"data/read.go")]},{"name":"Writes","members":[file(&s,"data/write.go")]}]);
    let view = read(&Catalog::default(), &s, query(groups)).unwrap();
    let web = group(&view, "example.org/app/web");
    let data = group(&view, "example.org/app/data");
    edge(&view, web, data, "import");
    edge(&view, web, group(&view, "Reads"), "candidate");
    assert_eq!(view["groups"][data]["files"], 2);
    assert_eq!(view["groups"][data]["declarations"], 0);
    group(&view, "idle.h");
}

#[test]
fn declaration_selection_does_not_pull_in_other_callers_from_its_file() {
    let s = fixture();
    let only = declaration(&s, "pay");
    let mut q = query(json!([{"name":"Only","members":[only]}]));
    q["roots"] = json!([only]);
    let result = read(&Catalog::default(), &s, q).unwrap();
    assert_eq!(result["groups"].as_array().unwrap().len(), 1);
    assert_eq!(result["groups"][0]["declarations"], 1);
    assert!(result["edges"][0]["to"].is_null());
    let review=read(&Catalog::default(),&s,json!({"roots":[only],"detail":{"kind":"review","members":[file(&s,"views/handlers.py"),declaration(&s,"list_items"),only]}})).unwrap();
    assert!(review["items"][0].is_null() && review["items"][1].is_null());
    assert_eq!(review["items"][2]["name"], "pay");
}

#[test]
fn stale_members_and_forged_declaration_file_pairs_cannot_be_applied() {
    let old = capture(&[("api.py", "def run(): pass")]);
    let s = capture(&[
        ("api.py", "\ndef run(): pass"),
        ("other.py", "def helper(): pass"),
    ]);
    let here = declaration(&s, "run");
    let stale = declaration(&old, "run");
    assert_eq!(here["entity"], stale["entity"]);
    let mut wrong = here.clone();
    wrong["file"] = file(&s, "other.py")["file"].clone();
    for item in [stale, wrong, file(&old, "api.py")] {
        let q = query(json!([{"name":"Run","members":[item]}]));
        assert!(read(&Catalog::default(), &s, q).is_err());
    }
}

#[test]
fn splitting_a_declaration_checks_the_final_group_limit() {
    let paths = (0..1023)
        .map(|i| format!("other/{i}.h"))
        .collect::<Vec<_>>();
    let mut files = paths
        .iter()
        .map(|p| (p.as_str(), "// source"))
        .collect::<Vec<_>>();
    files.push(("app.rs", "fn keep(){} fn move_me(){}"));
    for count in [1025, 1024] {
        let s = capture(&files);
        let q = query(json!([{"name":"Moved","members":[declaration(&s,"move_me")]}]));
        let result = read(&Catalog::default(), &s, q);
        if count == 1025 {
            assert!(result.unwrap_err().contains("limit"));
            files.remove(0);
        } else {
            assert_eq!(result.unwrap()["groups"].as_array().unwrap().len(), 1024);
        }
    }
}

fn detail(s: &Snapshot, plan: &Value, detail: Value) -> Value {
    let mut request = query(plan.clone());
    request["detail"] = detail;
    read(&Catalog::default(), s, request).unwrap()
}

#[test]
fn regrouping_derives_exits_from_current_endpoints_and_preserves_classified_sites() {
    let s = capture(&[(
        "jobs.py",
        "def work():\n    persist()\n    persist()\ndef persist():\n    requests.get('http://db/items')",
    )]);
    let plan = json!([{"name":"Work","members":[declaration(&s,"work")]},{"name":"Store","members":[declaration(&s,"persist")]}]);
    let exits = detail(
        &s,
        &plan,
        json!({"kind":"exits","category":"call","index":0}),
    );
    assert_eq!(exits["matching"], 2);
    assert_eq!(exits["items"][0]["source"]["line"], 2);
    assert_eq!(
        exits["items"][1]["boundary"]["targets"][0]["source"]["name"],
        "persist"
    );
    let store = detail(&s, &plan, json!({"kind":"exits","index":1}));
    assert_eq!(store["matching"], 1);
    assert_eq!(store["items"][0]["boundary"]["kind"], "network");
    let s = capture(&[
        ("app.js", "export function work(){ persist(); }"),
        ("db.js", "export function persist(){}"),
    ]);
    let combined = json!([{"name":"Combined","members":[file(&s,"app.js"),file(&s,"db.js")]}]);
    assert_eq!(
        detail(&s, &combined, json!({"kind":"exits","category":"call"}))["matching"],
        0
    );
}

#[test]
fn reverse_registration_entries_follow_splits_and_merges() {
    let separate = capture(&[
        (
            "setup.rs",
            "fn mount(){router.route(\"/items\", get(list));}",
        ),
        ("items.rs", "fn list(){}"),
    ]);
    let combined =
        json!([{"name":"All","members":[file(&separate,"setup.rs"),file(&separate,"items.rs")]}]);
    let reverse = json!({"kind":"entries","category":"registered_target"});
    assert_eq!(
        detail(&separate, &json!([]), reverse.clone())["matching"],
        1
    );
    assert_eq!(detail(&separate, &combined, reverse.clone())["matching"], 0);
    let s = capture(&[(
        "setup.rs",
        "fn mount(){router.route(\"/items\", get(list));}\nfn list(){}",
    )]);
    let split = json!([{"name":"List","members":[declaration(&s,"list")]}]);
    let entry = detail(&s, &split, reverse);
    assert_eq!(entry["matching"], 1);
    assert_eq!(entry["items"][0]["boundary"]["group"], 0);
    assert_eq!(entry["items"][0]["source"]["name"], "list");
    assert_eq!(
        entry["items"][0]["boundary"]["targets"][0]["source"]["line"],
        1
    );
}

#[test]
fn file_level_locations_use_the_default_only_outside_member_spans() {
    let s = capture(&[(
        "app.py",
        "boot()\ndef work():\n    helper()\ndef helper(): pass",
    )]);
    let mut plan = json!([{"name":"Logic","members":[file(&s,"app.py")]},{"name":"Task","members":[declaration(&s,"work")]}]);
    let lookup = |plan: &Value, line| {
        let mut loc = file(&s, "app.py");
        loc["kind"] = json!("locations");
        loc["line"] = json!(line);
        let result = detail(&s, plan, loc);
        assert_eq!(result["items"].as_array().unwrap().len(), 1, "{result}");
        result["items"][0].clone()
    };
    assert_eq!(lookup(&plan, 1)["label"], "Logic");
    assert_eq!(lookup(&plan, 3)["label"], "Task");
    assert_eq!(lookup(&plan, 4)["label"], "Logic");
    plan[1]["members"]
        .as_array_mut()
        .unwrap()
        .push(declaration(&s, "helper"));
    assert_eq!(lookup(&plan, 4)["label"], "Task");
    assert!(lookup(&plan, 1)["source"]["entity"].is_null());
    plan.as_array_mut().unwrap().remove(0);
    assert_eq!(lookup(&plan, 1)["label"], "app");
    assert_eq!(lookup(&plan, 2)["label"], "Task");
}

#[test]
fn java_imports_follow_the_unique_type_over_file_and_package_assignments() {
    let s = capture(&[
        ("front/A.java", "package front; import back.B; class A {}"),
        ("back/B.java", "package back; public @interface B {}"),
        ("back/C.java", "package back; public class C {}"),
    ]);
    let mut plan = json!([
        {"name":"Flags","members":[file(&s,"back/B.java")]},
        {"name":"Other","members":[file(&s,"back/C.java")]}
    ]);
    let first = read(&Catalog::default(), &s, query(plan.clone())).unwrap();
    edge(
        &first,
        group(&first, "front"),
        group(&first, "Flags"),
        "import",
    );
    plan.as_array_mut()
        .unwrap()
        .push(json!({"name":"Annotation","members":[declaration(&s,"B")]}));
    let second = read(&Catalog::default(), &s, query(plan.clone())).unwrap();
    let index = edge(
        &second,
        group(&second, "front"),
        group(&second, "Annotation"),
        "import",
    );
    let row = detail(&s, &plan, json!({"kind":"occurrences","index":index}));
    assert_eq!(row["items"][0]["source"]["spelling"], "back.B");
    assert_eq!(row["items"][0]["target"]["name"], "B");
}

#[test]
fn duplicate_java_types_cannot_select_one_file_in_a_split_package() {
    let s = capture(&[
        ("front/A.java", "package front; import back.B; class A {}"),
        ("back/B.java", "package back; class B {}"),
        ("back/Copy.java", "package back; class B {}"),
    ]);
    let plan = json!([{"name":"First","members":[file(&s,"back/B.java")]},{"name":"Second","members":[file(&s,"back/Copy.java")]}]);
    let view = read(&Catalog::default(), &s, query(plan)).unwrap();
    edge(&view, group(&view, "front"), group(&view, "back"), "import");
}

#[test]
fn unassigned_handlers_and_exits_remain_with_their_own_structural_module() {
    let s = capture(&[
        ("data.py", "def persist(): pass"),
        (
            "web.py",
            "@app.get('/items')\ndef serve():\n    persist()\n    requests.get('http://api/items')",
        ),
    ]);
    let plan = json!([{"name":"Storage","members":[file(&s,"data.py")]}]);
    let view = read(&Catalog::default(), &s, query(plan.clone())).unwrap();
    let web = group(&view, "web");
    let store = group(&view, "Storage");
    edge(&view, web, store, "candidate");
    for (kind, category) in [
        ("entries", "handler"),
        ("exits", "network"),
        ("exits", "call"),
    ] {
        let sites = detail(&s, &plan, json!({"kind":kind,"category":category}));
        assert_eq!(sites["matching"], 1);
        assert_eq!(sites["items"][0]["boundary"]["group"], web);
        assert_eq!(sites["items"][0]["source"]["path"], "web.py");
    }
    assert_eq!(view["groups"][store]["files"], 1);
}
