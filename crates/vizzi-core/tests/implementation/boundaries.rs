//! Entry and exit evidence belongs to an explicit implementation in one capture.
use super::{capture, page};
use serde_json::{Value, json};
use vizzi_core::{architecture::implementation::components::Catalog, model::Snapshot};

fn read(catalog: &Catalog, snapshot: &Snapshot, options: Value) -> Value {
    let mut query = json!({"roots":[{"folder":"."}]});
    for (k, v) in options.as_object().unwrap() {
        query[k] = v.clone();
    }
    let reply = catalog
        .read(snapshot, &serde_json::from_value(query).unwrap())
        .unwrap();
    serde_json::to_value(reply).unwrap()
}

fn rows(snapshot: &Snapshot, kind: &str) -> Vec<Value> {
    let result = read(
        &Catalog::default(),
        snapshot,
        json!({"detail":{"kind":kind}}),
    );
    result["items"].as_array().unwrap().clone()
}

fn of_kind<'a>(rows: &'a [Value], kind: &str) -> Vec<&'a Value> {
    rows.iter()
        .filter(|row| row["boundary"]["kind"] == kind)
        .collect()
}

#[test]
fn worker_registrations_keep_unresolved_callbacks_and_distinct_exits() {
    let snapshot = capture(&[(
        "worker.py",
        r#"def handle(event):
    db.execute("insert into log")
    producer.publish("done", event)
    notify()
def notify(): pass
queue.subscribe("jobs", handle)
loop.set_callback(resolve())
if __name__ == "__main__":
    loop.run()
"#,
    )]);
    let entries = rows(&snapshot, "entries");
    let subscriber = of_kind(&entries, "subscriber")[0];
    assert_eq!(subscriber["source"]["line"], 6);
    let targets = &subscriber["boundary"]["targets"];
    assert_eq!(targets[0]["source"]["name"], "handle");
    assert_eq!(targets[0]["source"]["line"], 1);
    assert_eq!(targets[0]["kind"], "candidate");
    assert!(
        of_kind(&entries, "registered_target").is_empty(),
        "a same-group callback needs no reverse entry"
    );
    assert_eq!(
        of_kind(&entries, "callback")[0]["boundary"]["targets"],
        json!([])
    );
    assert_eq!(of_kind(&entries, "command")[0]["source"]["line"], 8);
    assert_eq!(of_kind(&entries, "public_function").len(), 2);
    let exits = rows(&snapshot, "exits");
    assert_eq!(of_kind(&exits, "publication")[0]["source"]["line"], 3);
    assert_eq!(of_kind(&exits, "data_access")[0]["source"]["line"], 2);
    assert!(
        of_kind(&exits, "call")
            .iter()
            .any(|r| r["source"]["line"] == 9)
    );
    assert!(!exits.iter().any(|r| r["source"]["line"] == 6));
}

#[test]
fn repeated_interactions_identify_their_own_caller_without_guessing_top_level_owners() {
    for (path, text) in [
        (
            "worker.py",
            "db.query('test')\ndef init(): db.query('test')\ndef save(): db.query('test')",
        ),
        (
            "worker.js",
            "db.query('test'); function init(){db.query('test')} function save(){db.query('test')}",
        ),
    ] {
        let result = rows(&capture(&[(path, text)]), "exits");
        let queries = of_kind(&result, "data_access");
        assert_eq!(queries.len(), 3, "{path}");
        assert!(queries[0]["boundary"].get("owner").is_none());
        assert_eq!(queries[1]["boundary"]["owner"], "init");
        assert_eq!(queries[2]["boundary"]["owner"], "save");
    }
}

#[test]
fn service_interactions_filter_before_paging_and_keep_exact_site_indices() {
    let source = format!(
        "def handle():\n{}    requests.get('http://api/items')\n    db.query('sql')\n    bus.publish('items', 1)\n",
        "    log.debug('test')\n".repeat(40)
    );
    let snapshot = capture(&[("worker.py", &source)]);
    let catalog = Catalog::default();
    let detail = |kind, category, offset| {
        read(
            &catalog,
            &snapshot,
            json!({"detail":{"kind":kind,"category":category},"offset":offset}),
        )
    };
    let result = detail("exits", "interactions", 0);
    let all = detail("exits", "call", 0);
    assert_eq!(result["matching"], 3);
    assert_eq!(result["next"], Value::Null);
    assert_eq!(result["categories"], all["categories"]);
    assert_eq!(all["matching"], 40);
    for (index, kind) in ["network", "data_access", "publication"].iter().enumerate() {
        assert_eq!(result["items"][index], detail("exits", kind, 0)["items"][0]);
        assert_eq!(result["items"][index]["boundary"]["index"], 40 + index);
        assert_eq!(result["items"][index]["boundary"]["owner"], "handle");
        assert!(
            result["items"][index]["target"].is_null(),
            "the containing function is not the destination of an outgoing call"
        );
    }
    assert_eq!(detail("entries", "interactions", 0)["matching"], 0);
    assert_eq!(
        detail("exits", "interactions", 2)["items"][0],
        result["items"][2]
    );
}

#[test]
fn replaceable_hooks_keep_contract_and_all_implementations_including_named_aliases() {
    let snapshot = capture(&[
        ("contract.py", "@hookspec\ndef collect(item): pass"),
        ("first.py", "@hookimpl\ndef collect(item): return item"),
        (
            "second.py",
            "@plugin.hookimpl(specname=\"collect\")\ndef custom(item): return item",
        ),
        ("wrong.py", "def collect(item): pass"),
        ("unrelated.js", "export function collect(x) {return x;}"),
    ]);
    let entries = rows(&snapshot, "entries");
    let contract = of_kind(&entries, "hook_contract")[0];
    assert_eq!(contract["source"]["path"], "contract.py");
    assert_eq!(contract["source"]["line"], 1);
    let options = contract["boundary"]["targets"].as_array().unwrap();
    assert_eq!(options.len(), 2, "{entries:?}");
    assert_eq!(options[0]["source"]["name"], "collect");
    assert_eq!(options[1]["source"]["name"], "custom");
    assert!(options.iter().all(|r| r["kind"] == "implementation"));
    let implementations = of_kind(&entries, "hook_implementation");
    assert_eq!(implementations.len(), 2);
    assert!(
        of_kind(&entries, "registered_target").is_empty(),
        "hook relationships already have explicit roles at both ends"
    );
    for implementation in implementations {
        assert_eq!(implementation["boundary"]["targets"][0]["kind"], "contract");
        assert_eq!(
            implementation["boundary"]["targets"][0]["source"]["path"],
            "contract.py"
        );
    }
}

#[test]
fn selected_declaration_never_pulls_in_a_sibling_or_a_file_registration() {
    let snapshot = capture(&[(
        "a.js",
        "export function run(){ fetch('http://shop/items'); }\nfunction other(){ bus.publish('no'); }\nbus.on('go', other);",
    )]);
    let item = &page(&snapshot, json!({"kind":"declarations","filter":"run"}))["items"][0];
    let roots = json!([{"file":item["file"],"version":item["version"],"entity":item["entity"]}]);
    let catalog = Catalog::default();
    let query = |kind| {
        read(
            &catalog,
            &snapshot,
            json!({"roots":roots,"by_declaration":true,"detail":{"kind":kind,"index":0}}),
        )
    };
    assert_eq!(query("entries")["matching"], 1);
    let result = query("exits");
    assert_eq!(result["matching"], 1);
    assert_eq!(result["items"][0]["boundary"]["kind"], "network");
}

#[test]
fn network_links_use_only_the_effective_host_or_url_setting_and_never_echo_values() {
    let snapshot = capture(&[(
        "client.js",
        r#"const root = process.env.STORE;
fetch(root + '/v1');
fetch("http://cart:8080/items?access=private");
fetch("http://cart.other/items");
fetch("http://cart@other/items");
fetch(process.env.OTHER + "/x", {headers:{token:process.env.STORE}});
"#,
    )]);
    let catalog = Catalog::default();
    let query = |host: &str, key: &str| {
        read(
            &catalog,
            &snapshot,
            json!({
                "peers":[{"host":host,"setting":key}],
                "detail":{"kind":"exits"}
            }),
        )
    };
    let result = query("cart", "STORE");
    let rows = of_kind(result["items"].as_array().unwrap(), "network");
    let hits: Vec<_> = rows
        .iter()
        .filter(|r| r["boundary"]["peers"] == json!([0]))
        .map(|r| r["source"]["line"].as_u64().unwrap())
        .collect();
    assert_eq!(hits, [2, 3], "{result}");
    assert!(!result.to_string().contains("private"));
    let other = query("elsewhere", "MISSING");
    assert!(
        other["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["boundary"]["peers"] == json!([]))
    );
}

#[test]
fn registration_sites_are_not_implementations_and_duplicate_names_are_not_resolved() {
    let snapshot = capture(&[
        (
            "app.js",
            "router.get('/status', check);\nqueue.subscribe('jobs', missing);\napp.on('ready', () => start());",
        ),
        ("one.ts", "export function check() {}"),
        ("two.tsx", "export function check() {}"),
        ("other.py", "def check(): pass"),
    ]);
    let entries = rows(&snapshot, "entries");
    let route = of_kind(&entries, "handler")[0];
    assert_eq!(route["source"]["path"], "app.js");
    assert_eq!(route["boundary"]["targets"].as_array().unwrap().len(), 2);
    assert_eq!(
        of_kind(&entries, "subscriber")[0]["boundary"]["targets"],
        json!([])
    );
    assert_eq!(
        of_kind(&entries, "callback")[0]["boundary"]["targets"][0]["kind"],
        "inline"
    );
}

#[test]
fn configuration_comments_strings_and_definitions_alone_have_no_publication() {
    let snapshot = capture(&[
        (
            "compose.yaml",
            "services: {worker: {environment: [BROKER=queue:9092]}, queue: {}}",
        ),
        (
            "worker.py",
            "def publish(): pass\n# producer.publish('topic')\nmessage = \"subscribe('x', fn)\"\nBROKER='queue:9092'",
        ),
    ]);
    assert!(rows(&snapshot, "exits").is_empty());
    assert!(of_kind(&rows(&snapshot, "entries"), "subscriber").is_empty());
}

#[test]
fn commands_public_functions_subscriptions_and_exits_cover_every_analyzer() {
    for (path, source) in [
        (
            "task.rs",
            "pub fn handle() { bus.publish(\"x\"); db.query(\"x\"); }\nfn main() { bus.subscribe(\"jobs\", handle); }",
        ),
        (
            "task.go",
            "package main\nfunc Handle() { bus.Publish(\"x\"); db.Query(\"x\") }\nfunc main() { bus.Subscribe(\"jobs\", Handle) }\n",
        ),
        (
            "task.py",
            "def handle():\n    bus.publish('x')\n    db.query('x')\nif __name__ == '__main__':\n    bus.subscribe('jobs', handle)",
        ),
        (
            "task.rb",
            "def self.handle\n bus.publish('x')\n db.query('x')\nend\nif __FILE__ == $0\n bus.subscribe('jobs', :handle)\nend",
        ),
        (
            "task.c",
            "void handle(void){publish(\"x\");query(\"x\");}\nint main(void){subscribe(\"jobs\", &handle);}",
        ),
        (
            "task.cpp",
            "void handle(){bus.publish(\"x\");db.query(\"x\");}\nint main(){bus.subscribe(\"jobs\",handle);}",
        ),
        (
            "task.js",
            "export function handle(){bus.publish('x');db.query('x');}\nif (require.main === module) bus.subscribe('jobs',handle);",
        ),
        (
            "task.ts",
            "export function handle(){bus.publish('x');db.query('x');}\nif (import.meta.main) bus.subscribe('jobs',handle);",
        ),
        (
            "task.tsx",
            "export function handle(){bus.publish('x');db.query('x');}\nif (import.meta.main) bus.subscribe('jobs',handle);",
        ),
        (
            "Task.java",
            "class Task { public static void handle(){ bus.publish(\"x\"); db.query(\"x\"); }\n public static void main(String[] args){bus.subscribe(\"jobs\",Task::handle);} }",
        ),
        (
            "Task.cs",
            "class Task { public static void Handle(){ bus.Publish(\"x\"); db.Query(\"x\"); }\n public static void Main(){bus.Subscribe(\"jobs\",Handle);} }",
        ),
    ] {
        let snapshot = capture(&[(path, source)]);
        let entries = rows(&snapshot, "entries");
        for expected in ["command", "public_function", "subscriber"] {
            assert_eq!(
                of_kind(&entries, expected).len(),
                1,
                "{path} {expected}: {entries:?}"
            );
        }
        let subscription = of_kind(&entries, "subscriber")[0];
        assert_eq!(
            subscription["boundary"]["targets"][0]["source"]["line"],
            if path.ends_with(".go") { 2 } else { 1 },
            "{path}: {subscription}"
        );
        let exits = rows(&snapshot, "exits");
        let interactions = read(
            &Catalog::default(),
            &snapshot,
            json!({"detail":{"kind":"exits","category":"interactions"}}),
        );
        assert_eq!(interactions["matching"], 2, "{path}");
        for expected in ["publication", "data_access"] {
            assert_eq!(
                of_kind(&exits, expected).len(),
                1,
                "{path} {expected}: {exits:?}"
            );
        }
        // Ruby can resolve a bare receiver as a call in its own right.
        let receivers = of_kind(&exits, "call")
            .iter()
            .map(|r| r["source"]["spelling"].as_str().unwrap())
            .collect::<Vec<_>>();
        if path.ends_with(".rb") {
            assert_eq!(receivers, ["bus", "db", "bus"]);
        } else {
            assert!(receivers.is_empty(), "{path}: {exits:?}");
        }
    }
}

#[test]
fn annotated_routes_and_subscribers_link_to_the_declaration_they_mark() {
    for (path, source, kind) in [
        (
            "app.py",
            "@router.post('/submit')\ndef save(): pass",
            "handler",
        ),
        (
            "task.rs",
            "#[get(\"/items\")]\nasync fn items() {}",
            "handler",
        ),
        (
            "Task.cs",
            "class Task { [HttpGet(\"/items\")]\n public void Items() {} }",
            "handler",
        ),
        (
            "Task.java",
            "class Task { @KafkaListener(topics=\"jobs\")\n public void receive() {} }",
            "subscriber",
        ),
    ] {
        let snapshot = capture(&[(path, source)]);
        let entries = rows(&snapshot, "entries");
        let registration = of_kind(&entries, kind);
        assert_eq!(registration.len(), 1, "{path}: {entries:?}");
        let row = registration[0];
        assert_eq!(row["source"]["line"], 1);
        assert_eq!(row["boundary"]["targets"][0]["kind"], "implementation");
        assert_eq!(row["boundary"]["targets"][0]["source"]["line"], 2);
        if path == "app.py" {
            let operation = &row["boundary"]["operation"];
            assert_eq!(operation["file"], row["source"]["file"]);
            assert_eq!(operation["version"], row["source"]["version"]);
            assert_eq!(operation["line"], 1);
            assert_eq!(operation["column"], source.find("post").unwrap());
        }
    }
}

#[test]
fn private_or_local_functions_are_not_public_entries() {
    for (path, text) in [
        (
            "x.py",
            "def _private():\n    def local(): pass\n    local()",
        ),
        ("x.rb", "class Item\n private\n def read; end\nend"),
        ("x.rs", "pub(crate) fn internal() {}"),
        ("x.js", "function hidden() {}"),
        ("x.ts", "class X { private hidden() {} }"),
        ("x.go", "package lib\nfunc hidden() {}\n"),
        ("X.java", "class X { private void hidden() {} }"),
        ("X.cs", "class X { private void Hidden() {} }"),
        ("x.cpp", "static void hidden() {}"),
        ("x.c", "static void hidden(void) {}"),
    ] {
        let entries = rows(&capture(&[(path, text)]), "entries");
        assert!(
            of_kind(&entries, "public_function").is_empty(),
            "{path}: {entries:?}"
        );
    }
}

#[test]
fn commands_and_registration_sites_keep_their_exact_source_positions() {
    let snapshot = capture(&[(
        "server.rs",
        r#"pub fn app() {
    router
        .route("/a", get(left))
        .route("/b", post(right));
}
fn left() {}
fn right() {}
"#,
    )]);
    let entries = rows(&snapshot, "entries");
    let handlers = of_kind(&entries, "handler");
    assert_eq!(handlers.len(), 2);
    assert_eq!(handlers[0]["source"]["spelling"], "GET /a");
    assert_eq!(handlers[1]["source"]["spelling"], "POST /b");
    for (target, line) in [("left", 3), ("right", 4)] {
        let site = handlers
            .iter()
            .find(|row| row["boundary"]["targets"][0]["source"]["name"] == target)
            .unwrap();
        assert_eq!(site["source"]["line"], line);
        assert_eq!(site["source"]["column"], 9);
    }
    let program = capture(&[(
        "main.go",
        "package main\nfunc main() { run() }\nfunc run() {}",
    )]);
    let commands = rows(&program, "entries");
    let command = of_kind(&commands, "command")[0];
    assert_eq!(command["target"]["name"], "main");
    assert_eq!(command["target"]["line"], 2);
    let guards = capture(&[("tool/__main__.py", "run()")]);
    assert_eq!(
        of_kind(&rows(&guards, "entries"), "command")[0]["source"]["line"],
        1
    );
}

#[test]
fn marker_applications_do_not_add_an_outgoing_call() {
    let snapshot = capture(&[(
        "api.py",
        "@router.get('/health')\ndef health(): pass\n@hookimpl(specname='lookup')\ndef lookup(): pass",
    )]);
    assert!(rows(&snapshot, "exits").is_empty());
}

#[test]
fn callback_arguments_ignore_options_and_never_pick_a_truncated_tail() {
    let snapshot = capture(&[(
        "web.js",
        "function run() {}\nwindow.addEventListener('click', run, {once:true});\nrouter.get('/path', a,b,c,d,run,finalHandler);\n",
    )]);
    let entries = rows(&snapshot, "entries");
    assert_eq!(
        of_kind(&entries, "callback")[0]["boundary"]["targets"][0]["source"]["name"],
        "run"
    );
    assert!(
        of_kind(&entries, "handler")[0]["boundary"]["targets"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_parameter_or_reassignment_shadows_a_configured_url() {
    let snapshot = capture(&[(
        "client.js",
        r#"let api = process.env.WEB;
function load(api) { fetch(api + "/tasks"); }
fetch(api + "/known");
api = findAddress();
fetch(api + "/maybe");"#,
    )]);
    let result = read(
        &Catalog::default(),
        &snapshot,
        json!({"peers":[{"setting":"WEB","host":"tasks"}],"detail":{"kind":"exits","category":"network"}}),
    );
    let hits: Vec<_> = result["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| !row["boundary"]["peers"].as_array().unwrap().is_empty())
        .map(|row| row["source"]["line"].as_u64().unwrap())
        .collect();
    assert_eq!(hits, [3]);
}

#[test]
fn pagination_filtering_and_alternative_limits_are_explicit() {
    let source = format!(
        "loop.on('job', callback)\n{}",
        (0..35)
            .map(|n| format!("class Item{n}:\n    def callback(self): pass\n"))
            .collect::<String>()
    );
    let snapshot = capture(&[("events.py", &source)]);
    let catalog = Catalog::default();
    let filter = |category: &str, offset: usize| {
        read(
            &catalog,
            &snapshot,
            json!({"detail":{"kind":"entries","index":0,"category":category},"offset":offset}),
        )
    };
    let callback = filter("callback", 0);
    assert_eq!(callback["categories"]["public_function"], 35);
    assert_eq!(
        callback["items"][0]["boundary"]["targets"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    assert_eq!(callback["items"][0]["boundary"]["additional"], 27);
    assert_eq!(filter("public_function", 0)["next"], 32);
    assert_eq!(
        filter("public_function", 32)["items"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let invalid = serde_json::from_value(
        json!({"roots":[{"folder":"."}],"detail":{"kind":"exits","index":1}}),
    )
    .unwrap();
    assert!(catalog.read(&snapshot, &invalid).is_err());
}

#[test]
fn address_settings_inside_request_and_channel_arguments_cross_languages() {
    for (path, source) in [
        (
            "s.py",
            "def load(): return grpc.insecure_channel(os.getenv('API'))",
        ),
        (
            "s.rs",
            "fn load(){ client.get(std::env::var(\"API\").unwrap()); }",
        ),
        ("s.rb", "def load; http.get(ENV['API']); end"),
        (
            "s.go",
            "package main\nfunc load(){ grpc.DialContext(ctx, os.Getenv(\"API\")) }\n",
        ),
        ("s.c", "void load(){ http_get(getenv(\"API\")); }"),
        (
            "s.cpp",
            "void load(){ grpc::CreateChannel(getenv(\"API\"), creds); }",
        ),
        (
            "S.java",
            "class S { void load(){ client.get(System.getenv(\"API\")); } }",
        ),
        (
            "S.cs",
            "class S { void Load(){ client.GetAsync(Environment.GetEnvironmentVariable(\"API\")); } }",
        ),
        ("s.js", "function load(){ fetch(process.env.API); }"),
        ("s.ts", "function load(){ fetch(process.env.API); }"),
        ("s.tsx", "function load(){ fetch(process.env.API); }"),
    ] {
        let snapshot = capture(&[(path, source)]);
        let result = read(
            &Catalog::default(),
            &snapshot,
            json!({"peers":[{"setting":"API","host":"peer"}],"detail":{"kind":"exits","category":"network"}}),
        );
        assert_eq!(result["matching"], 1, "{path}: {result}");
        assert_eq!(
            result["items"][0]["boundary"]["peers"],
            json!([0]),
            "{path}: {result}"
        );
    }
}

#[test]
fn filename_entry_points_survive_missing_analyzers_and_skip_unselected_files() {
    let snapshot =
        super::without_analyzers(&[("tool/__main__.py", b"run()"), ("library/x.py", b"pass")]);
    let commands = rows(&snapshot, "entries");
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0]["source"]["path"], "tool/__main__.py");
    let scoped = read(
        &Catalog::default(),
        &snapshot,
        json!({"roots":[{"folder":"library"}],"detail":{"kind":"entries"}}),
    );
    assert_eq!(scoped["matching"], 0);
}

#[test]
fn non_network_calls_with_url_like_input_and_private_ruby_helpers_stay_local() {
    let snapshot = capture(&[
        ("worker.rb", "def hidden; ENV.fetch('KEY'); end\n"),
        ("service.js", "function run(){ dictionary.get('key:99'); }"),
    ]);
    assert!(of_kind(&rows(&snapshot, "entries"), "public_function").is_empty());
    assert!(of_kind(&rows(&snapshot, "exits"), "network").is_empty());
}

#[test]
fn cross_component_registrations_are_visible_from_each_possible_implementation() {
    let snapshot = capture(&[
        (
            "api.rs",
            "pub fn mount() { router.route(\"/items\", get(storage::list)); }",
        ),
        ("storage.rs", "pub(super) fn list() {}"),
        ("other.rs", "fn list() {}"),
    ]);
    let catalog = Catalog::default();
    let map = read(&catalog, &snapshot, json!({}));
    for path in ["storage.rs", "other.rs"] {
        let index = map["groups"]
            .as_array()
            .unwrap()
            .iter()
            .position(|g| g["label"] == path)
            .unwrap();
        let page = read(
            &catalog,
            &snapshot,
            json!({"detail":{"kind":"entries","index":index,"category":"registered_target"}}),
        );
        assert_eq!(page["matching"], 1, "{path}");
        let row = &page["items"][0];
        assert_eq!(row["source"]["name"], "list");
        assert_eq!(row["source"]["path"], path);
        assert_eq!(row["boundary"]["targets"][0]["kind"], "registration");
        assert_eq!(
            row["boundary"]["targets"][0]["source"]["spelling"],
            "GET /items"
        );
        assert_eq!(row["boundary"]["targets"][0]["source"]["path"], "api.rs");
    }
}

#[test]
fn invalid_authorities_and_ambiguous_expressions_never_select_a_peer() {
    let snapshot = capture(&[(
        "a.js",
        r#"fetch("https://api:99999/items");
fetch("https://api:" + port + "/items");
fetch("http://api" + ".external/path");
fetch("https://api" + "/items");
"#,
    )]);
    let page = read(
        &Catalog::default(),
        &snapshot,
        json!({"detail":{"kind":"exits"},"peers":[{"host":"api","setting":"API"}]}),
    );
    let lines: Vec<_> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["boundary"]["peers"] == json!([0]))
        .map(|r| r["source"]["line"].as_u64().unwrap())
        .collect();
    assert_eq!(lines, [4]);
}

#[test]
fn route_layers_keep_the_inner_handler_and_unknown_wrappers_stay_unresolved() {
    let snapshot = capture(&[(
        "app.rs",
        r#"fn mount(){
    router.route("/jobs", post(save).layer(Limit::new(128)));
    router.route("/other", custom(save));
}
fn save() {}"#,
    )]);
    let entries = rows(&snapshot, "entries");
    let handlers = of_kind(&entries, "handler");
    assert_eq!(handlers[0]["source"]["spelling"], "POST /jobs");
    assert_eq!(
        handlers[0]["boundary"]["targets"][0]["source"]["name"],
        "save"
    );
    assert_eq!(handlers[1]["boundary"]["targets"], json!([]));
}

#[path = "boundaries/regressions.rs"]
mod regressions;
