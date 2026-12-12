use super::{Catalog, Snapshot, Value, capture, json, of_kind, page, read, rows};

fn declaration(snapshot: &Snapshot, name: &str) -> Value {
    let choices = page(snapshot, json!({"kind":"declarations","filter":name}));
    let item = choices["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == name)
        .unwrap();
    json!({"file":item["file"],"version":item["version"],"entity":item["entity"]})
}

fn peers(snapshot: &Snapshot) -> Vec<u64> {
    let page = read(
        &Catalog::default(),
        snapshot,
        json!({
            "peers":[{"host":"api","setting":"API"}],
            "detail":{"kind":"exits","category":"network"}
        }),
    );
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["boundary"]["peers"] == json!([0]))
        .map(|row| row["source"]["line"].as_u64().unwrap())
        .collect()
}

#[test]
fn long_router_chains_stay_inside_the_selected_declaration() {
    let routes = (0..180)
        .map(|n| format!("\n.route(\"/item/{n}\", get(load))"))
        .collect::<String>();
    let source = format!("fn router() {{ app{routes}; }}\nfn load() {{}}");
    let snapshot = capture(&[("app.rs", &source)]);
    let catalog = Catalog::default();
    for roots in [
        json!([declaration(&snapshot, "router")]),
        json!([{"folder":"."}]),
    ] {
        let mut query = json!({"by_declaration":true,"roots":roots});
        let map = read(&catalog, &snapshot, query.clone());
        let groups = map["groups"].as_array().unwrap();
        let router = groups.iter().position(|g| g["label"] == "router").unwrap();
        assert_eq!(map["coverage"]["boundaries_limited"], 0);
        query["detail"] = json!({"kind":"entries","index":router,"category":"handler"});
        let page = read(&catalog, &snapshot, query.clone());
        assert_eq!(page["matching"], 180);
        assert_eq!(page["items"][0]["source"]["line"], 2);
        assert_eq!(page["items"][0]["source"]["spelling"], "GET /item/0");
        query["offset"] = json!(179);
        assert_eq!(
            read(&catalog, &snapshot, query)["items"][0]["source"]["spelling"],
            "GET /item/179"
        );
        assert!(
            !groups
                .iter()
                .any(|g| g["basis"] == "file" && g["entries"] != 0)
        );
    }
}

#[test]
fn stacked_http_methods_keep_their_own_locations_and_callbacks() {
    let snapshot = capture(&[(
        "web.rs",
        r#"fn mount() {
 app.route("/item", get(view)
    .post(edit)
    .route_layer(auth)
    .delete(remove)
    .layer(trace));
}
fn view() {} fn edit() {} fn remove() {}"#,
    )]);
    let entries = rows(&snapshot, "entries");
    let handlers = of_kind(&entries, "handler");
    assert_eq!(handlers.len(), 3);
    for (row, (method, name, line)) in handlers.iter().zip([
        ("GET", "view", 2),
        ("POST", "edit", 3),
        ("DELETE", "remove", 5),
    ]) {
        assert_eq!(row["source"]["spelling"], format!("{method} /item"));
        assert_eq!(row["source"]["line"], line);
        assert_eq!(row["boundary"]["targets"][0]["source"]["name"], name);
    }
}

#[test]
fn transparent_callbacks_keep_network_calls_on_the_analyzers_owner() {
    for (path, code) in [
        (
            "app.js",
            "function run(){ bus.subscribe('jobs', () => fetch(process.env.API)); }",
        ),
        (
            "app.ts",
            "function run(){ bus.subscribe('jobs', () => fetch(process.env.API)); }",
        ),
        (
            "app.tsx",
            "function run(){ bus.subscribe('jobs', () => fetch(process.env.API)); }",
        ),
        (
            "app.go",
            "package app\nfunc run(){ bus.Subscribe(\"jobs\", func() { http.Get(os.Getenv(\"API\")) }) }\n",
        ),
    ] {
        let snapshot = capture(&[(path, code)]);
        let catalog = Catalog::default();
        for roots in [
            json!([{"folder":"."}]),
            json!([declaration(&snapshot, "run")]),
        ] {
            let mut query = json!({"by_declaration":true,"roots":roots,"peers":[{"host":"api","setting":"API"}]});
            let map = read(&catalog, &snapshot, query.clone());
            let owner = map["groups"]
                .as_array()
                .unwrap()
                .iter()
                .position(|g| g["label"] == "run")
                .unwrap();
            query["detail"] = json!({"kind":"exits","index":owner,"category":"network"});
            let exits = read(&catalog, &snapshot, query);
            assert_eq!(exits["matching"], 1, "{path}: {map}");
            assert_eq!(exits["items"][0]["boundary"]["peers"], json!([0]));
        }
    }
}

#[test]
fn receiver_calls_remain_distinct_from_registrations() {
    let snapshot = capture(&[
        ("client.js", "makeBus().subscribe('jobs', handle);"),
        ("factory.js", "export function makeBus() {}"),
    ]);
    let entries = rows(&snapshot, "entries");
    assert_eq!(of_kind(&entries, "subscriber").len(), 1);
    let exits = rows(&snapshot, "exits");
    assert_eq!(exits.len(), 1);
    assert_eq!(exits[0]["source"]["spelling"], "makeBus");
    assert_eq!(
        exits[0]["boundary"]["targets"][0]["source"]["path"],
        "factory.js"
    );
}

#[test]
fn nested_url_values_do_not_escape_in_outgoing_labels() {
    let snapshot = capture(&[(
        "request.js",
        "fetch('https://api/orders?token=private').then(done);",
    )]);
    let exits = rows(&snapshot, "exits");
    assert_eq!(of_kind(&exits, "network").len(), 1);
    assert_eq!(of_kind(&exits, "call")[0]["source"]["spelling"], "then");
    assert!(!json!(exits).to_string().contains("private"));
}

#[test]
fn inner_assignments_invalidate_outer_urls_but_declarations_shadow_them() {
    for (path, text) in [
        (
            "load.js",
            "let url=process.env.API;\n{ let url='https://other'; }\nfetch(url);\n{ url='https://other'; }\nfetch(url);",
        ),
        (
            "load.go",
            "package jobs\nfunc load() { url:=os.Getenv(\"API\")\n{url:=\"https://other\"}\nhttp.Get(url)\n{url=\"https://other\"}\nhttp.Get(url) }\n",
        ),
        (
            "load.rs",
            "fn load(){ let mut url=std::env::var(\"API\").unwrap();\n{let url=\"https://other\";}\nclient.get(url);\n{url=\"https://other\";}\nclient.get(url); }",
        ),
    ] {
        let expected = if path.ends_with("go") { 4 } else { 3 };
        assert_eq!(peers(&capture(&[(path, text)])), [expected], "{path}");
    }
}

#[test]
fn c_and_cpp_parameters_shadow_only_their_names_in_the_body() {
    for (path, source) in [
        (
            "load.cpp",
            "auto api=getenv(\"API\");\nvoid load(std::string api){ http_get(api); }\nvoid other(std::string url=api){ http_get(api); }",
        ),
        (
            "load.c",
            "char *api=getenv(\"API\");\nvoid load(char *api){http_get(api);}\nvoid other(int count){http_get(api);}",
        ),
        (
            "load.js",
            "const api=process.env.API;\nfunction load(api){fetch(api);}\nfunction other(value=api){fetch(api);}",
        ),
        (
            "load.py",
            "api=os.getenv('API')\ndef load(api): requests.get(api)\ndef other(value=api): requests.get(api)",
        ),
    ] {
        assert_eq!(peers(&capture(&[(path, source)])), [3], "{path}");
    }
}

#[test]
fn dynamic_fetch_options_leave_address_evidence_intact() {
    let snapshot = capture(&[(
        "app.js",
        "fetch('https://api/orders', opts);\nfetch(process.env.API, {...opts});\nfetch('https://elsewhere/orders', {headers:process.env.API});",
    )]);
    assert_eq!(peers(&snapshot), [1, 2]);
}

#[test]
fn ruby_environment_accesses_are_address_evidence_but_never_requests_on_their_own() {
    let snapshot = capture(&[(
        "jobs.rb",
        "http.get(ENV.fetch('API'))\nhttp.get(ENV['API'])\nENV.fetch('API')\n",
    )]);
    assert_eq!(peers(&snapshot), [1, 2]);
    assert_eq!(of_kind(&rows(&snapshot, "exits"), "network").len(), 2);
}

#[test]
fn block_only_subscriptions_have_inline_callbacks() {
    let snapshot = capture(&[(
        "events.rb",
        "bus.subscribe do |event|\n  consume(event)\nend\nbus.subscribe { run() }\n",
    )]);
    let entries = rows(&snapshot, "entries");
    let subscribers = of_kind(&entries, "subscriber");
    assert_eq!(subscribers.len(), 2);
    for site in subscribers {
        assert_eq!(site["boundary"]["targets"][0]["kind"], "inline");
    }
}

#[test]
fn ruby_visibility_is_lexical_and_resets_between_classes() {
    let source = "class A\n def start;end\n private\n def helper;end\n class B\n def inner;end\n end\n def second;end\n public\n def again;end\n protected\n def internal;end\nend\nclass C\n def last;end\nend\n";
    let entries = rows(&capture(&[("a.rb", source)]), "entries");
    let names = of_kind(&entries, "public_function")
        .iter()
        .map(|e| e["source"]["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(names, ["start", "inner", "again", "last"]);
}

#[test]
fn non_registration_decorator_calls_still_leave_the_component() {
    let snapshot = capture(&[
        (
            "a.py",
            "@middleware()\n@router.get('/ok')\ndef handler(): pass",
        ),
        ("b.py", "def middleware(): pass"),
    ]);
    let exits = rows(&snapshot, "exits");
    assert_eq!(exits.len(), 1);
    assert_eq!(exits[0]["source"]["spelling"], "middleware");
    assert_eq!(exits[0]["boundary"]["targets"][0]["source"]["path"], "b.py");
}

#[test]
fn local_functions_are_not_public_but_package_functions_and_methods_are() {
    for (path, text) in [
        (
            "worker.go",
            "package worker\nfunc Start(){ Local:=func() {}; Local() }\ntype Job struct{}\nfunc (j Job) Run() {}\n",
        ),
        (
            "worker.rs",
            "pub fn Start(){ pub fn Local() {} }\nstruct Job;\nimpl Job { pub fn Run(&self) {} }",
        ),
    ] {
        let entries = rows(&capture(&[(path, text)]), "entries");
        let names = of_kind(&entries, "public_function")
            .iter()
            .map(|e| e["source"]["name"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(names, ["Start", "Run"], "{path}");
    }
}

#[test]
fn comments_do_not_break_rust_attributes_or_join_an_earlier_item() {
    let snapshot = capture(&[(
        "app.rs",
        "#[get(\"/health\")]\n/// Check health\n/* more */\nfn health() {}\n// separate\nfn other() {}",
    )]);
    let entries = rows(&snapshot, "entries");
    let handlers = of_kind(&entries, "handler");
    assert_eq!(handlers.len(), 1);
    assert_eq!(handlers[0]["source"]["line"], 1);
    assert_eq!(
        handlers[0]["boundary"]["targets"][0]["source"]["name"],
        "health"
    );
}

#[test]
fn writes_inside_functions_do_not_restore_stale_outer_bindings_or_change_siblings() {
    let snapshot = capture(&[(
        "app.js",
        r#"let root=process.env.API;
function update(flag) { if (flag) { root = choose(); } fetch(root); }
function read() { fetch(root); }
function shadow({root}) { fetch(root); }
function renamed({root: local}) { fetch(root); }
function bindsLocal({source: root}) { fetch(root); }
"#,
    )]);
    assert_eq!(peers(&snapshot), [3, 5]);
}

#[test]
fn dynamic_chained_calls_use_a_safe_fallback_without_leaking_argument_values() {
    let snapshot = capture(&[(
        "app.js",
        "make('private')(); fetch('https://api/orders?token=private').then(done);",
    )]);
    let catalog = Catalog::default();
    let map = read(&catalog, &snapshot, json!({}));
    for index in 0..map["edges"].as_array().unwrap().len() {
        let detail = read(
            &catalog,
            &snapshot,
            json!({"detail":{"kind":"occurrences","index":index}}),
        );
        assert!(!detail.to_string().contains("private"), "{detail}");
    }
    let exits = rows(&snapshot, "exits");
    assert!(exits.iter().any(|e| e["source"]["spelling"] == "Call"));
    assert!(!json!(exits).to_string().contains("private"));
}
