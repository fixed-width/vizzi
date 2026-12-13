use super::{Catalog, Snapshot, Value, find, json, query, run, snapshot};

fn kubernetes(c: &Catalog, s: &Snapshot, roots: Value, detail: Value) -> Value {
    c.read(
        s,
        &serde_json::from_value(
            json!({"provider":"kubernetes","scope":"k8s","roots":roots,"detail":detail}),
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn gateway_workloads_cannot_supply_each_others_addresses() {
    let manifest = r#"apiVersion: v1
kind: Service
metadata: {name: edge}
spec: {selector: {app: edge}}
---
apiVersion: v1
kind: Pod
metadata: {name: front}
spec: {containers: [{env: [{name: API, value: 'http://edge'}]}]}
---
apiVersion: v1
kind: Pod
metadata: {name: blue, labels: {app: edge}}
---
apiVersion: v1
kind: Pod
metadata: {name: green, labels: {app: edge}}
spec: {containers: [{env: [{name: DEST, value: 'http://store'}]}]}
---
apiVersion: v1
kind: Service
metadata: {name: store}"#;
    let s = snapshot(&[
        ("k8s/app.yaml", manifest),
        ("ui/job.js", "fetch('http://edge/in/items')"),
        (
            "edge/rules.js",
            "createProxyMiddleware({target:'http://store',pathRewrite:{'^/in':'/out'}})",
        ),
        ("api/routes.py", "@app.get('/out/items')\ndef run(): pass"),
    ]);
    let c = Catalog::default();
    let roots = json!({"default/Pod/front":"ui","default/Pod/blue":"edge","default/Pod/green":"edge","default/Service/store":"api"});
    for (target, expected) in [("blue", 0), ("green", 1), ("blue", 0)] {
        let result = kubernetes(
            &c,
            &s,
            roots.clone(),
            json!({"kind":"callers","target":format!("default/Pod/{target}")}),
        );
        assert_eq!(
            result["matches"].as_array().unwrap().len(),
            expected,
            "{result}"
        );
    }
    let roots = json!({"default/Pod/front":"ui","default/Pod/blue":"edge","default/Pod/green":"other","default/Service/store":"api"});
    let forward = kubernetes(
        &c,
        &s,
        roots.clone(),
        json!({"kind":"code","from":"default/Pod/front","to":"default/Service/edge","setting":"API","from_root":"ui","to_root":"edge"}),
    );
    assert_eq!(forward["matches"], json!([]), "{forward}");
    let reverse = kubernetes(
        &c,
        &s,
        roots,
        json!({"kind":"callers","target":"default/Service/store"}),
    );
    assert_eq!(reverse["matches"], json!([]), "{reverse}");
}

#[test]
fn routing_cache_keeps_distinct_same_line_addresses() {
    for incorrect in ["http://api:8001/right", "http://api:8000/wrong"] {
        let config = format!(
            "apiVersion: v1\nkind: Service\nmetadata: {{name: api}}\n---\napiVersion: v1\nkind: Pod\nmetadata: {{name: client}}\nspec: {{containers: [{{env: [{{name: API, value: '{incorrect}'}}]}}, {{env: [{{name: API, value: 'http://api:8000/right'}}]}}]}}"
        );
        let s = snapshot(&[
            ("k8s/one.yaml", &config),
            ("ui/main.js", "fetch(process.env.API + '/items')"),
            (
                "api/app.js",
                "app.listen(8000); app.get('/right/items', run)",
            ),
        ]);
        let catalog = Catalog::default();
        let search = || {
            kubernetes(
                &catalog,
                &s,
                json!({"default/Pod/client":"ui","default/Service/api":"api"}),
                json!({"kind":"callers","target":"default/Service/api"}),
            )
        };
        let found = search();
        assert_eq!(found["matches"].as_array().unwrap().len(), 1, "{found}");
        assert_eq!(found["reused"], 0);
        assert_eq!(search()["reused"], 2);
    }
}

#[test]
fn message_keywords_are_not_positional_topics() {
    let s = snapshot(&[
        (
            "compose.yaml",
            "services: {client: {build: ./src, environment: {BUS: 'bus:9000'}}, bus: {}}",
        ),
        (
            "src/job.py",
            r#"q=connect(os.getenv('BUS'))
q.publish(message='private', topic='orders')
q.subscribe(group_id='journal', topic='orders', callback=handle)
q.publish(message='private', key='secret')
q.subscribe(group_id='journal', callback=handle)
q.publish(message=OrderPlaced(), topic='orders')"#,
        ),
        ("orders.proto", "message OrderPlaced {string id=1;}"),
    ]);
    let data = query(&s, json!({"kind":"messages"}));
    assert!(!data.to_string().contains("private"), "{data}");
    let channels = data["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 1, "{data}");
    assert_eq!(channels[0]["topic"], "orders");
    assert_eq!(channels[0]["publishers"].as_array().unwrap().len(), 2);
    assert_eq!(
        channels[0]["publishers"][1]["contract"]["path"],
        "orders.proto"
    );
    assert_eq!(channels[0]["subscribers"].as_array().unwrap().len(), 1);
    assert_eq!(channels[0]["subscribers"][0]["group"], "journal");
}

#[test]
fn proxy_target_port_reaches_backend_listener_and_preserves_the_selected_folder() {
    for (port, count) in [(8000, 1), (9000, 0)] {
        let proxy = format!(
            "createProxyMiddleware({{target:'http://store:{port}',pathRewrite:{{'^/shop':'/v1'}}}})"
        );
        let s = snapshot(&[
            (
                "compose.yaml",
                "services: {ui: {build: ./ui, environment: {URL: 'http://edge'}}, edge: {build: ./edge, environment: {UP: 'http://store'}}, store: {build: ./wrong}}",
            ),
            ("edge/map.js", &proxy),
            ("ui/main.js", "fetch('http://edge/shop/items')"),
            (
                "right/routes/api.js",
                "app.listen(8000); app.get('/v1/items', run);",
            ),
            ("wrong/other.js", "function unused(){}"),
        ]);
        let data = run(
            &Catalog::default(),
            &s,
            json!({"kind":"callers","target":"store"}),
            json!({"store":"right"}),
        );
        assert_eq!(data["matches"].as_array().unwrap().len(), count, "{data}");
        if count == 1 {
            assert_eq!(data["matches"][0]["candidate"]["receiver_root"], "right");
        } else {
            assert_eq!(data["probes"][0]["gaps"], 1);
        }
    }
}

#[test]
fn mounted_routers_use_the_listener_of_each_mount() {
    let s = snapshot(&[
        (
            "ui/calls.js",
            "fetch('http://api:9999/public/items');fetch('http://api:8000/public/items');fetch('http://api:9999/private/items')",
        ),
        (
            "api/main.js",
            "app.use('/public',router); app.listen(8000); other.use('/private',router); other.listen(9999); router.get('/items',run)",
        ),
    ]);
    let result = find(&s, "ui", "api", "api", "API").unwrap();
    assert_eq!(result.matches.len(), 2, "{result:?}");
    for m in result.matches {
        assert!(m.evidence.iter().any(|e| e.kind == "listener_port"));
    }
}

#[test]
fn independent_receivers_do_not_share_mounts_or_listeners() {
    let s = snapshot(&[
        (
            "ui/send.js",
            "fetch('http://api:9999/items');fetch('http://api:9999/other');fetch('http://api:9999/private/items')",
        ),
        (
            "api/server.js",
            r#"function first(){const app=make(); const router=make();app.listen(8000); app.use('/private',router);}
function second(){const app=make(); const router=make();app.get('/other',run); router.get('/items',run);}"#,
        ),
    ]);
    let result = find(&s, "ui", "api", "api", "API").unwrap();
    assert_eq!(
        result
            .matches
            .iter()
            .map(|m| m.operation.as_str())
            .collect::<Vec<_>>(),
        ["GET /items", "GET /other"]
    );
    assert!(
        result
            .matches
            .iter()
            .all(|m| m.evidence.iter().all(|e| e.kind == "request_port"))
    );
}

#[test]
fn query_or_fragment_ends_the_path_before_or_in_a_suffix() {
    for (base, suffix, expected) in [
        ("/search?filter=private", "/items", "GET /search"),
        ("/search#private", "/items", "GET /search"),
        ("/search", "/items?filter=private", "GET /search/items"),
        ("/search", "/items#private", "GET /search/items"),
    ] {
        let config =
            format!("services: {{ui: {{environment: {{URL: 'http://api{base}'}}}}, api: {{}}}}");
        let code = format!("fetch(process.env.URL + '{suffix}')");
        let s = snapshot(&[
            ("compose.yaml", &config),
            ("web/app.js", &code),
            (
                "server/app.js",
                "app.get('/search',a); app.get('/search/items',b)",
            ),
        ]);
        let data = query(
            &s,
            json!({"kind":"code","from":"ui","to":"api","setting":"URL","from_root":"web","to_root":"server"}),
        );
        assert_eq!(data["matches"][0]["operation"], expected, "{data}");
        assert!(!data.to_string().contains("private"));
    }
}

#[test]
fn rpc_fields_keep_the_package_of_the_actual_constructor() {
    let s = snapshot(&[
        (
            "red.proto",
            "package red; service Bank { rpc Debit(M) returns (R); }",
        ),
        (
            "blue.proto",
            "package blue; service Bank { rpc Debit(M) returns (R); }",
        ),
        (
            "ui/c.ts",
            "class Client { setup(){this.bank = new red.BankClient(process.env.API);} send(){this.bank.debit(req);} }",
        ),
        (
            "api/api.js",
            "server.addService(api.red.Bank.service, {debit: debit}); server.addService(api.blue.Bank.service, {debit: debit});",
        ),
    ]);
    let hits = find(&s, "ui", "api", "api", "API").unwrap().matches;
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].operation, "red.Bank/Debit");
}

#[test]
fn generated_service_base_takes_priority_over_the_implementation_name() {
    let s = snapshot(&[
        ("bank.proto", "service Bank { rpc Debit(M) returns (R); }"),
        (
            "ui/main.py",
            "bank=BankStub(os.getenv('API'))\nbank.Debit(req)",
        ),
        (
            "api/impl.py",
            "class MyServer(BankServicer):\n    def Debit(self,req): pass\nadd_BankServicer_to_server(MyServer(), server)",
        ),
        (
            "api/Other.java",
            "class OtherServer extends BankGrpc.BankImplBase { public void debit(Request req) {} }",
        ),
    ]);
    let hits = find(&s, "ui", "api", "api", "API").unwrap().matches;
    assert_eq!(hits.len(), 2, "{hits:?}");
}

#[test]
fn rpc_reverse_lookup_distinguishes_declarations_on_one_line() {
    let proto = "package demo; service Bank { rpc Charge(M) returns (R); rpc Pay(M) returns (R); }";
    let s = snapshot(&[
        (
            "compose.yaml",
            "services: {ui: {build: ./ui, environment: {API: 'api:8000'}}, api: {build: ./api}}",
        ),
        ("bank.proto", proto),
        (
            "ui/main.py",
            "bank=BankStub(os.getenv('API'))\nbank.Charge(req)\nbank.Pay(req)",
        ),
        (
            "api/server.py",
            "class BankServicer:\n    def Charge(self,req):pass\n    def Pay(self,req):pass",
        ),
    ]);
    let contract = s.file_by_path("bank.proto").unwrap();
    for name in ["Charge", "Pay"] {
        let col = proto.find(&format!("rpc {name}")).unwrap();
        let data = query(
            &s,
            json!({"kind":"callers","target":"api","site":{"file":contract.id(),"version":contract.version(),"line":1,"column":col}}),
        );
        assert_eq!(data["matches"].as_array().unwrap().len(), 1, "{data}");
        let hit = &data["matches"][0]["candidate"];
        assert_eq!(hit["operation"], format!("demo.Bank/{name}"));
        assert_eq!(hit["contract"]["column"], col);
    }
}

#[test]
fn reverse_rust_method_routes_use_the_registration_anchor() {
    let routes = r#"fn setup(){router.route("/orders", get(list));router.route("/users",get(users).post(create));}"#;
    let s = snapshot(&[
        (
            "compose.yaml",
            "services: {ui: {build: ./ui, environment: {API: 'http://api'}}, api: {build: ./api}}",
        ),
        (
            "ui/client.js",
            "fetch('http://api/orders');fetch('http://api/users');fetch('http://api/users',{method:'POST'});",
        ),
        ("api/routes.rs", routes),
    ]);
    let handlers = s.file_by_path("api/routes.rs").unwrap();
    for (name, anchor) in [
        ("GET /orders", "route("),
        ("GET /users", "get(users"),
        ("POST /users", "post(create"),
    ] {
        let data = query(
            &s,
            json!({"kind":"callers","target":"api","site":{"file":handlers.id(),"version":handlers.version(),"line":1,"column":routes.find(anchor).unwrap()}}),
        );
        assert_eq!(data["matches"][0]["candidate"]["operation"], name, "{data}");
    }
}

#[test]
fn truncated_rewrite_table_marks_reverse_search_partial() {
    for size in [32, 33] {
        let rules = (0..size)
            .map(|i| format!("'^/r{i}':'/v1'"))
            .collect::<Vec<_>>()
            .join(",");
        let proxy =
            format!("createProxyMiddleware({{target:'http://store',pathRewrite:{{{rules}}}}})");
        let s = snapshot(&[
            (
                "compose.yaml",
                "services: {ui: {build: ./ui, environment: {URL: 'http://edge'}}, edge: {build: ./edge, environment: {UP: 'http://store'}}, store: {build: ./api}}",
            ),
            ("ui/app.js", "fetch('http://edge/r32/items')"),
            ("edge/proxy.js", &proxy),
            ("api/app.js", "app.get('/v1/items',list)"),
        ]);
        let data = query(&s, json!({"kind":"callers","target":"edge"}));
        assert_eq!(data["limited"], size == 33, "{data}");
        assert_eq!(data["partial"], size == 33);
    }
}

#[test]
fn named_topic_and_group_syntax_agree_across_languages() {
    for (path, code) in [
        (
            "src/worker.rb",
            "q=connect(ENV['BUS'])\nq.publish(message: 'private', topic: 'events')\nq.subscribe(group_id: 'ledger', topic: 'events', callback: handler)",
        ),
        (
            "src/Worker.cs",
            r#"class Worker { void Start(){ var q=Connect(Environment.GetEnvironmentVariable("BUS")); q.Publish(message:"private", topic:"events"); q.Subscribe(group:"ledger", topic:"events", callback:handler); } }"#,
        ),
        (
            "src/worker.ts",
            "const q=connect(process.env.BUS); q.publish({message:'private',topic:'events'}); q.subscribe({groupId:'ledger',topic:'events'},handler);",
        ),
    ] {
        let s = snapshot(&[
            (
                "compose.yaml",
                "services: {worker: {build: ./src, environment: {BUS: 'bus:9000'}}, bus: {}}",
            ),
            (path, code),
        ]);
        let data = query(&s, json!({"kind":"messages"}));
        assert_eq!(data["channels"][0]["topic"], "events", "{path} {data}");
        assert_eq!(
            data["channels"][0]["publishers"].as_array().unwrap().len(),
            1,
            "{path} {data}"
        );
        assert_eq!(
            data["channels"][0]["subscribers"][0]["group"], "ledger",
            "{path} {data}"
        );
        assert!(!data.to_string().contains("private"));
    }
}

#[test]
fn a_router_defined_outside_a_function_keeps_its_listener_unless_shadowed() {
    for (path, handlers) in [
        (
            "api/main.ts",
            "const app=make(); app.listen(8000); function one(){app.get('/outer',run)} function two(app){app.get('/inner',run)}",
        ),
        (
            "api/main.py",
            "app=make()\napp.listen(8000)\ndef one():\n    app.get('/outer',run)\ndef two(app):\n    app.get('/inner',run)",
        ),
    ] {
        let s = snapshot(&[
            (
                "ui/front.js",
                "fetch('http://api:9999/outer');fetch('http://api:9999/inner')",
            ),
            (path, handlers),
        ]);
        let data = find(&s, "ui", "api", "api", "API").unwrap();
        assert_eq!(data.matches.len(), 1, "{path} {data:?}");
        assert_eq!(data.matches[0].operation, "GET /inner");
    }
}

#[test]
fn configured_search_uses_complete_routes_across_nested_mounts() {
    let s = snapshot(&[
        (
            "ui/calls.js",
            "fetch('http://api:8000/items/4');fetch('http://api:8000/v2/items/4');fetch('http://api:9000/v2/items/4')",
        ),
        (
            "api/main.js",
            "app.use('/v2',router); app.listen(8000); router.use('/items',inner); inner.get('/4',run)",
        ),
    ]);
    let result = find(&s, "ui", "api", "api", "API").unwrap();
    assert_eq!(result.matches.len(), 1);
    let handler = &result.matches[0];
    assert_eq!(handler.operation, "GET /v2/items/4");
    assert_eq!(
        handler
            .evidence
            .iter()
            .filter(|e| e.kind == "prefix")
            .count(),
        2
    );
}
