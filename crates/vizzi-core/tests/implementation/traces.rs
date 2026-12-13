use super::{capture, page};
use serde_json::{Value, json};
use vizzi_core::{architecture::implementation::components::Catalog, model::Snapshot};

fn query(s: &Snapshot, detail: Value) -> Result<Value, &'static str> {
    let request=serde_json::from_value(json!({"roots":[{"folder":"."}],
        "peers":[{"host":"left","setting":"LEFT"},{"host":"right","setting":"RIGHT"}],"detail":detail})).unwrap();
    Catalog::default()
        .read(s, &request)
        .map(|r| serde_json::to_value(r).unwrap())
}
fn start(s: &Snapshot, kind: &str, category: &str, index: usize) -> Value {
    let data = query(s, json!({"kind":kind,"category":category})).unwrap();
    let row = &data["items"][index]["boundary"];
    json!({"kind":kind,"group":row["group"],"index":row["index"]})
}
fn trace(s: &Snapshot, anchor: Value, direction: &str) -> Value {
    query(
        s,
        json!({"kind":"operation","start":anchor,"direction":direction}),
    )
    .unwrap()
}
fn steps(trace: &Value) -> &Vec<Value> {
    trace["steps"].as_array().unwrap()
}

#[test]
fn two_handlers_in_one_module_keep_independent_paths_through_a_shared_helper() {
    let s = capture(&[
        (
            "routes.py",
            "@router.get('/a')\ndef first():\n    common()\n    send_left()\n@router.get('/b')\ndef second():\n    common()\n    send_right()\ndef common(): pass",
        ),
        (
            "left.py",
            "def send_left():\n    requests.post('http://left/item')",
        ),
        (
            "right.py",
            "def send_right():\n    requests.post('http://right/item')",
        ),
    ]);
    for (index, expected, other) in [(0, "left.py", "right.py"), (1, "right.py", "left.py")] {
        let path = trace(&s, start(&s, "entries", "handler", index), "outgoing");
        let list = steps(&path);
        assert!(
            list.iter().any(|r| r["target"]["name"] == "common"),
            "{path}"
        );
        let exit = list.iter().find(|r| r["kind"] == "network").unwrap();
        assert_eq!(exit["gap"], false);
        assert_eq!(exit["source"]["path"], expected);
        assert_eq!(exit["peers"], json!([index]));
        assert!(!path.to_string().contains(other), "{path}");
        let back = trace(&s, start(&s, "exits", "network", index), "incoming");
        assert!(
            steps(&back)
                .iter()
                .any(|r| r["kind"] == "handler" && r["source"]["line"] == 1 + 4 * index),
            "{back}"
        );
        assert!(!back.to_string().contains(other));
        assert!(!steps(&back).iter().any(|r| r["target"]["name"] == "common"));
    }
}

#[test]
fn cycles_repeated_calls_unknown_targets_and_search_limits_are_visible() {
    let s = capture(&[(
        "task.rs",
        "pub fn launch(){ run(); run(); }\nfn run(){ launch(); mystery(); }",
    )]);
    let anchor = start(&s, "entries", "public_function", 0);
    let result = trace(&s, anchor.clone(), "outgoing");
    assert_eq!(
        steps(&result)
            .iter()
            .filter(|r| r["source"]["spelling"] == "run")
            .count(),
        2
    );
    let repeated = steps(&result).iter().find(|r| r["joined"] == true).unwrap();
    assert_eq!(repeated["source"]["spelling"], "run");
    assert_eq!(repeated["cycle"], false);
    let cycle = steps(&result).iter().find(|r| r["cycle"] == true).unwrap();
    assert_eq!(cycle["source"]["spelling"], "launch");
    assert_eq!(cycle["joined"], false);
    assert!(
        steps(&result)
            .iter()
            .any(|r| r["kind"] == "unresolved_call" && r["source"]["spelling"] == "mystery")
    );
    assert_eq!(result["limited"], false);
    let limited = query(
        &s,
        json!({"kind":"operation","start":anchor,"direction":"outgoing","limit":2}),
    )
    .unwrap();
    assert_eq!(steps(&limited).len(), 2);
    assert_eq!(limited["limited"], true);
    let bound = query(
        &s,
        json!({"kind":"operation","start":anchor,"direction":"outgoing","candidates":false}),
    )
    .unwrap();
    assert!(!bound.to_string().contains("mystery"));
}

#[test]
fn unresolved_calls_expose_choices_without_silently_choosing_a_branch() {
    let s = capture(&[
        ("app.js", "export function serve(){ work(); }"),
        ("a.js", "function work(){ bus.publish(1); }"),
        ("b.ts", "function work(){ db.query(1); }"),
    ]);
    let result = trace(&s, start(&s, "entries", "public_function", 0), "outgoing");
    let gap = steps(&result)
        .iter()
        .find(|row| row["kind"] == "unresolved_call")
        .unwrap();
    let options = gap["alternatives"].as_array().unwrap();
    assert_eq!(options.len(), 2);
    let exit = trace(&s, start(&s, "exits", "call", 0), "outgoing");
    assert_eq!(steps(&exit)[0]["alternatives"], gap["alternatives"]);
    assert!(
        !steps(&result)
            .iter()
            .any(|r| r["kind"] == "publication" || r["kind"] == "data_access")
    );
    let selected = &options[0];
    let chosen = trace(
        &s,
        json!({"kind":"declaration","file":selected["file"],"version":selected["version"],"entity":selected["entity"]}),
        "outgoing",
    );
    assert!(steps(&chosen).iter().any(|r| r["kind"] == "publication"));
    assert!(!steps(&chosen).iter().any(|r| r["kind"] == "data_access"));
}

#[test]
fn selected_callback_body_does_not_include_adjacent_registrations() {
    let s = capture(&[(
        "app.js",
        "router.get('/a',()=>{ fetch('http://left/one'); });\nrouter.get('/b',()=>{ fetch('http://right/two'); });",
    )]);
    let result = trace(&s, start(&s, "entries", "handler", 0), "outgoing");
    let peers: Vec<_> = steps(&result)
        .iter()
        .filter(|r| r["kind"] == "network")
        .map(|r| r["peers"].clone())
        .collect();
    assert_eq!(peers, [json!([0])], "{result}");
}

#[test]
fn selected_roots_and_versions_bound_every_declaration_lookup() {
    let s = capture(&[("app.py", "def run(): helper()\ndef helper(): pass")]);
    let row = &page(&s, json!({"kind":"declarations","filter":"run"}))["items"][0];
    let anchor = json!({"kind":"declaration","file":row["file"],"version":row["version"],"entity":row["entity"]});
    let selection = json!({"file":row["file"],"version":row["version"],"entity":row["entity"]});
    let request=serde_json::from_value(json!({"roots":[selection],"detail":{"kind":"operation","start":anchor,"direction":"outgoing"}})).unwrap();
    let path = serde_json::to_value(Catalog::default().read(&s, &request).unwrap()).unwrap();
    assert!(
        steps(&path)
            .iter()
            .any(|r| r["kind"] == "unresolved_call" && r["target"].is_null())
    );
    let mut invalid = anchor;
    invalid["version"] = json!("wrong");
    assert!(
        query(
            &s,
            json!({"kind":"operation","start":invalid,"direction":"outgoing"})
        )
        .is_err()
    );
}

#[test]
fn reverse_inline_exit_keeps_the_specific_handler_not_its_installer() {
    let s = capture(&[(
        "api.js",
        "export function setup() { router.get('/one',()=>fetch('http://left/item')); router.get('/two',()=>fetch('http://right/item')); }",
    )]);
    let result = trace(&s, start(&s, "exits", "network", 1), "incoming");
    let points: Vec<_> = steps(&result)
        .iter()
        .filter(|r| r["kind"] == "handler")
        .collect();
    assert_eq!(points.len(), 1, "{result}");
    assert_eq!(points[0]["source"]["spelling"], "GET /two");
    let setup = trace(&s, start(&s, "entries", "public_function", 0), "outgoing");
    assert!(!steps(&setup).iter().any(|r| r["kind"] == "network"));
}

#[test]
fn operations_are_source_anchored_across_all_supported_call_languages() {
    for (path, code) in [
        (
            "entry.rs",
            "pub fn launch(){ work(); } fn work(){publish(1);}",
        ),
        (
            "entry.go",
            "package worker\nfunc Launch(){work()}\nfunc work(){publish(1)}\n",
        ),
        (
            "entry.c",
            "void launch(void){work();} void work(void){publish(1);}",
        ),
        (
            "entry.cpp",
            "void launch(){work();} void work(){publish(1);}",
        ),
        ("entry.py", "def launch(): work()\ndef work(): publish(1)"),
        (
            "entry.rb",
            "def launch; work(); end\ndef work; publish(1); end",
        ),
        (
            "Entry.java",
            "class Entry { public void launch(){work();} void work(){publish(1);} }",
        ),
        (
            "Entry.cs",
            "class Entry { public void launch(){work();} void work(){publish(1);} }",
        ),
        (
            "entry.js",
            "function launch(){work();} function work(){publish(1);}",
        ),
        (
            "entry.ts",
            "function launch(){work();} function work(){publish(1);}",
        ),
        (
            "entry.tsx",
            "function launch(){work();} function work(){publish(1);}",
        ),
    ] {
        let s = capture(&[(path, code)]);
        let row = &page(&s, json!({"kind":"declarations","filter":"launch"}))["items"][0];
        let p = trace(
            &s,
            json!({"kind":"declaration","file":row["file"],"entity":row["entity"],"version":row["version"]}),
            "outgoing",
        );
        assert!(
            steps(&p)
                .iter()
                .any(|r| r["kind"] == "publication" && r["source"]["path"] == path),
            "{path} {p}"
        );
    }
}
#[test]
fn lookup_checks_exact_selected_source_locations_including_same_named_declarations() {
    let s = capture(&[("jobs.js", "function one(){} function two(){}")]);
    let row = &page(&s, json!({"kind":"declarations","filter":"two"}))["items"][0];
    let mut request = json!({"kind":"locations","file":row["file"],"version":row["version"],"entity":row["entity"]});
    let result = query(&s, request.clone()).unwrap();
    assert_eq!(result["items"].as_array().unwrap().len(), 1);
    assert_eq!(result["items"][0]["group"], 0);
    assert_eq!(result["items"][0]["source"]["name"], "two");
    let file = query(
        &s,
        json!({"kind":"locations","file":row["file"],"version":row["version"]}),
    )
    .unwrap();
    assert!(file["items"][0]["source"]["entity"].is_null());
    assert_eq!(file["items"][0]["source"]["path"], "jobs.js");
    request["version"] = json!("changed");
    assert!(query(&s, request).is_err());
}

#[test]
fn http_and_rpc_candidates_join_only_at_the_exact_middle_call_site() {
    use vizzi_core::service_map::operations::find;
    let s = capture(&[
        (
            "proto/notify.proto",
            "syntax = \"proto3\"; package demo; service Notify { rpc Send(Request) returns (Reply); }",
        ),
        (
            "frontend/ui.go",
            "package client\nfunc load(){http.Get(\"http://middle/start\")}",
        ),
        (
            "middle/api.rs",
            r#"#[get("/start")]
fn run(){ helper(); }
fn helper(){ let key = std::env::var("ALERTS"); let client = NotifyClient::new(key); client.send(req); } fn other(){ client.send(req); }"#,
        ),
        (
            "last/handler.py",
            "class NotifyServicer:\n    def Send(self,req): return save()\n\ndef save(): pass",
        ),
    ]);
    let request =
        serde_json::to_value(find(&s, "frontend", "middle", "middle", "API").unwrap()).unwrap();
    let outgoing =
        serde_json::to_value(find(&s, "middle", "last", "last", "ALERTS").unwrap()).unwrap();
    let first = &request["matches"][0];
    let rpc = &outgoing["matches"];
    assert_eq!(rpc.as_array().unwrap().len(), 2, "{outgoing}");
    assert_ne!(rpc[0]["client"]["column"], rpc[1]["client"]["column"]);
    let anchor = |site: &Value, kind: &str| json!({"kind":kind,"file":site["file"],"version":site["version"],"line":site["line"],"column":site["column"]});
    let path = trace(&s, anchor(&first["server"], "server"), "outgoing");
    let reached = |site: &Value| {
        steps(&path).iter().any(|r| {
            r["source"]["file"] == site["file"]
                && r["source"]["line"] == site["line"]
                && r["source"]["column"] == site["column"]
        })
    };
    assert!(reached(&rpc[0]["client"]), "{path}");
    assert!(!reached(&rpc[1]["client"]));
    let target = trace(&s, anchor(&rpc[0]["server"], "server"), "outgoing");
    assert_eq!(steps(&target)[0]["source"]["name"], "Send");
    let mut inside = anchor(&rpc[0]["server"], "server");
    inside["column"] = json!(inside["column"].as_u64().unwrap() + 1);
    assert!(
        query(
            &s,
            json!({"kind":"operation", "start":inside, "direction":"outgoing"})
        )
        .is_err()
    );
    assert!(
        steps(&target).iter().any(|r| r["target"]["name"] == "save"),
        "{target}"
    );
    let backwards = trace(&s, anchor(&rpc[0]["client"], "client"), "incoming");
    assert_eq!(steps(&backwards)[0]["gap"], false, "{backwards}");
    let out = trace(&s, anchor(&rpc[0]["client"], "client"), "outgoing");
    assert_eq!(steps(&out)[0]["gap"], true);
    assert!(
        steps(&backwards).iter().any(|r| r["kind"] == "handler"),
        "{backwards}"
    );
}

#[test]
fn ambiguous_registration_requires_an_explicit_choice_and_does_not_join_the_other_handler() {
    let s = capture(&[
        ("routes.js", "router.get('/items', run);"),
        ("a.js", "function run(){ publish(1); }"),
        ("b.js", "function run(){ db.query(1); }"),
    ]);
    let mut anchor = start(&s, "entries", "handler", 0);
    let path = trace(&s, anchor.clone(), "outgoing");
    assert_eq!(steps(&path).len(), 1);
    assert_eq!(steps(&path)[0]["gap"], true);
    assert_eq!(steps(&path)[0]["alternatives"].as_array().unwrap().len(), 2);
    anchor["choice"] = json!(1);
    let branch = trace(&s, anchor, "outgoing");
    assert!(
        steps(&branch)
            .iter()
            .any(|step| step["kind"] == "data_access")
    );
    assert!(
        !steps(&branch)
            .iter()
            .any(|step| step["kind"] == "publication")
    );
}

#[test]
fn a_hidden_registration_candidate_and_a_hidden_call_are_gaps() {
    let s = capture(&[
        ("routes.js", "router.get('/do', handle);"),
        ("worker.js", "export function handle(){ work(); }"),
        ("other.js", "function work(){db.query(1);}"),
    ]);
    for category in ["handler", "public_function"] {
        let anchor = start(&s, "entries", category, 0);
        let visible = trace(&s, anchor.clone(), "outgoing");
        assert!(
            steps(&visible).iter().any(|r| r["kind"] == "data_access"),
            "{visible}"
        );
        let hidden = query(
            &s,
            json!({"kind":"operation","start":anchor,"direction":"outgoing","candidates":false}),
        )
        .unwrap();
        let stop = steps(&hidden).last().unwrap();
        if category == "handler" {
            assert_eq!(steps(&hidden).len(), 1);
            assert_eq!(stop["kind"], "handler");
        }
        assert_eq!(stop["gap"], true, "{hidden}");
        assert!(stop["to"].is_null() && stop["target"].is_null());
        assert!(!hidden.to_string().contains("other.js"));
    }
}

#[test]
fn incoming_helper_reaches_the_enclosing_inline_registration() {
    let s = capture(&[(
        "main.js",
        "function install(){ bus.subscribe('jobs',()=>work()); } function work(){ publish(1); }",
    )]);
    let path = trace(&s, start(&s, "exits", "publication", 0), "incoming");
    let list = steps(&path);
    let end = list.last().unwrap();
    assert_eq!(end["kind"], "subscriber", "{path}");
    assert_eq!(end["parent"], 1);
    assert_eq!(list[1]["source"]["spelling"], "work");
    assert!(!path.to_string().contains("install"));
}

#[test]
fn locations_resolve_a_written_column_and_keep_file_context_outside_declarations() {
    let s = capture(&[(
        "main.js",
        "// File heading\nfunction one(){ f(); } function two(){ g(); }",
    )]);
    let row = &page(&s, json!({"kind":"declarations","filter":"two"}))["items"][0];
    let mut detail = json!({"kind":"locations","file":row["file"],"version":row["version"],"line":2,"column":39});
    let result = query(&s, detail.clone()).unwrap();
    assert_eq!(result["items"][0]["source"]["name"], "two");
    detail["column"] = json!("function one(){ f(); } function two(){ g(); }".len());
    assert!(query(&s, detail.clone()).is_err());
    detail["line"] = json!(1);
    assert!(query(&s, detail.clone()).is_err());
    detail["column"] = Value::Null;
    let heading = query(&s, detail).unwrap();
    assert_eq!(heading["items"][0]["source"]["path"], "main.js");
    assert!(heading["items"][0]["source"]["entity"].is_null());
}

#[test]
fn tracing_an_entry_back_does_not_repeat_its_own_registration() {
    let s = capture(&[(
        "api.py",
        "@app.get('/orders')\ndef list_orders(): pass\ndef cli(): list_orders()",
    )]);
    let result = trace(&s, start(&s, "entries", "handler", 0), "incoming");
    assert_eq!(
        steps(&result)
            .iter()
            .filter(|step| step["kind"] == "handler")
            .count(),
        1
    );
    assert!(
        steps(&result)
            .iter()
            .any(|step| step["target"]["name"] == "cli")
    );
}

#[test]
fn a_command_or_hook_does_not_expand_other_functions_in_its_file() {
    let command = capture(&[(
        "tool/__main__.py",
        "def unused(): publish(1)\ndef run(): db.query(1)\nrun()",
    )]);
    let path = trace(
        &command,
        start(&command, "entries", "command", 0),
        "outgoing",
    );
    assert!(
        steps(&path)
            .iter()
            .any(|step| step["kind"] == "data_access"),
        "{path}"
    );
    assert!(
        !steps(&path)
            .iter()
            .any(|step| step["kind"] == "publication")
    );
    let plugins = capture(&[
        ("contract.py", "@hookspec\ndef handle(): pass"),
        (
            "plugins.py",
            "@hookimpl\ndef handle(): publish(1)\ndef unused(): db.query(1)",
        ),
    ]);
    for kind in ["hook_contract", "hook_implementation"] {
        let path = trace(&plugins, start(&plugins, "entries", kind, 0), "outgoing");
        assert!(
            steps(&path)
                .iter()
                .any(|step| step["kind"] == "publication"),
            "{path}"
        );
        assert!(
            !steps(&path)
                .iter()
                .any(|step| step["kind"] == "data_access")
        );
    }
}

#[test]
fn bound_method_calls_survive_an_exit_heuristic_in_both_directions() {
    let s = capture(&[(
        "service.rs",
        r#"struct Server;
impl Server {
    pub fn handle(&self) { self.execute(); }
    fn execute(&self) { http::get("http://left/"); }
}"#,
    )]);
    let path = trace(&s, start(&s, "entries", "public_function", 0), "outgoing");
    assert!(steps(&path).iter().any(|r| r["kind"] == "data_access"));
    assert!(
        steps(&path)
            .iter()
            .any(|r| r["kind"] == "bound" && r["target"]["name"] == "execute"),
        "{path}"
    );
    assert!(
        steps(&path)
            .iter()
            .any(|r| r["kind"] == "network" && r["peers"] == json!([0]))
    );
    let reverse = trace(&s, start(&s, "exits", "network", 0), "incoming");
    assert!(
        steps(&reverse)
            .iter()
            .any(|r| r["kind"] == "bound" && r["target"]["name"] == "handle"),
        "{reverse}"
    );
    let exit = trace(&s, start(&s, "exits", "data_access", 0), "outgoing");
    assert_eq!(steps(&exit)[0]["kind"], "data_access");
    assert!(steps(&exit).iter().any(|r| r["kind"] == "network"));
}

#[test]
fn csharp_command_owns_all_top_level_statements_and_no_other_methods() {
    let s = capture(&[(
        "Program.cs",
        "using System;\nConsole.WriteLine(\"Starting\");\nPublish(1);\nclass Worker { public void Other(){ Query(1); } }",
    )]);
    let path = trace(&s, start(&s, "entries", "command", 0), "outgoing");
    assert_eq!(
        steps(&path)[0]["target"]["name"],
        "Top-level statements",
        "{path}"
    );
    assert!(
        steps(&path)
            .iter()
            .any(|r| r["kind"] == "publication" && r["source"]["line"] == 3)
    );
    assert!(!steps(&path).iter().any(|r| r["kind"] == "data_access"));
}

fn rpc_handler(path: &str, code: &str, other: &str) -> Value {
    use vizzi_core::service_map::operations::find;
    let s = capture(&[
        (
            "billing.proto",
            "syntax = \"proto3\"; package demo; service Billing { rpc TakePayment(Request) returns (Reply); }",
        ),
        (
            "shop/shop.go",
            "package shop\nfunc pay(){ addr:=os.Getenv(\"BANK\"); client:=pb.NewBillingClient(addr); client.TakePayment(ctx,req) }",
        ),
        (path, code),
        ("bank/other.js", other),
    ]);
    let result = find(&s, "shop", "bank", "bank", "BANK").unwrap();
    assert_eq!(result.matches.len(), 1);
    let site = &result.matches[0].server;
    trace(
        &s,
        json!({"kind":"server","file":site.file,"version":site.version,"line":site.line,"column":site.column}),
        "outgoing",
    )
}

#[test]
fn rpc_object_properties_resolve_named_and_inline_handlers_without_siblings() {
    for (path, code) in [
        (
            "bank/handler.js",
            "server.addService(api.Billing.service, {takePayment: debit, refund: repay}); function debit(){publish(1)} function repay(){db.query(2)}",
        ),
        (
            "bank/handler.ts",
            "function install(){server.addService(api.Billing.service, {takePayment: (req) => publish(1), refund: () => db.query(2)});}",
        ),
        (
            "bank/handler.tsx",
            "server.addService(api.Billing.service, {takePayment: function(req){publish(1)}, refund: function(){db.query(2)}});",
        ),
    ] {
        let path = rpc_handler(path, code, "");
        assert_eq!(steps(&path)[0]["kind"], "handler");
        assert!(
            steps(&path).iter().any(|r| r["kind"] == "publication"),
            "{path}"
        );
        assert!(!steps(&path).iter().any(|r| r["kind"] == "data_access"));
    }
}

#[test]
fn rpc_named_handler_ambiguity_offers_all_targets() {
    let path = rpc_handler(
        "bank/handler.js",
        "server.addService(api.Billing.service, {takePayment: debit}); function debit(){publish(1)}",
        "function debit(){db.query(2)}",
    );
    assert_eq!(steps(&path).len(), 1);
    assert_eq!(steps(&path)[0]["gap"], true);
    assert_eq!(steps(&path)[0]["alternatives"].as_array().unwrap().len(), 2);
}

#[test]
fn only_direct_bounded_rpc_property_names_create_handlers() {
    let name = "a".repeat(256);
    let code = format!(
        "other({{notRpc: handler}}); server.addService(api.Billing.service, {{[computed]: handler, {name}: handler, {name}x: handler}});"
    );
    let s = capture(&[("api.js", &code)]);
    let handlers = query(&s, json!({"kind":"entries","category":"handler"})).unwrap();
    assert_eq!(handlers["matching"], 1, "{handlers}");
    assert_eq!(
        handlers["items"][0]["source"]["spelling"],
        format!("gRPC · {name}")
    );
}

#[test]
fn discovered_subscriptions_trace_to_their_callback_at_the_invocation_site() {
    for (file, code, method) in [
        (
            "worker.js",
            "q.consume('orders',run); function run(){db.query(1)}",
            "consume",
        ),
        (
            "worker.py",
            "q.listen('orders',run)\ndef run(): db.query(1)",
            "listen",
        ),
        (
            "worker.ts",
            "q.subscribeConsumer('orders',run); function run(){db.query(1)}",
            "subscribeConsumer",
        ),
        (
            "worker.py",
            "q.subscribe(callback=run, topic='orders', group_id='log')\ndef run(): db.query(1)",
            "subscribe",
        ),
    ] {
        let s = capture(&[(file, code)]);
        let entries = query(&s, json!({"kind":"entries","category":"subscriber"})).unwrap();
        assert_eq!(entries["matching"], 1, "{method} {entries}");
        let item = &entries["items"][0]["source"];
        let result = trace(
            &s,
            json!({"kind":"server","file":item["file"],"version":item["version"],"line":1,"column":code.find(method).unwrap()}),
            "outgoing",
        );
        assert!(
            steps(&result).iter().any(|r| r["kind"] == "data_access"),
            "{method} {result}"
        );
    }
}
