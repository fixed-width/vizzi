use super::{find, snapshot};
use serde_json::{Value, json};
use vizzi_core::{architecture::relationships::Catalog, model::Snapshot};

fn run(c: &Catalog, s: &Snapshot, detail: Value, roots: Value) -> Value {
    let id = s.file_by_path("compose.yaml").unwrap().id();
    c.read(
        s,
        &serde_json::from_value(
            json!({"provider":"compose","scope":id,"detail":detail,"roots":roots}),
        )
        .unwrap(),
    )
    .unwrap()
}
fn query(s: &Snapshot, detail: Value) -> Value {
    run(&Catalog::default(), s, detail, json!({}))
}

#[test]
fn messages_follow_a_broker_topic_and_distinct_groups_without_address_only_decoys() {
    let s = snapshot(&[
        (
            "compose.yaml",
            r#"services:
  bus: {}
  other: {}
  checkout: {build: ./checkout, depends_on: [worker], environment: {QUEUE: "bus:9092"}}
  worker: {build: ./worker, environment: {BROKER: "bus:9092"}}
  billing: {build: ./billing, environment: {STREAM: "bus:9092"}}
  decoy: {build: ./decoy, environment: {QUEUE: "other:9092"}}
  idle: {build: ./idle, environment: {QUEUE: "bus:9092"}}"#,
        ),
        (
            "checkout/main.py",
            "q=connect(os.getenv('QUEUE'))\nq.publish('orders', OrderPlaced())",
        ),
        (
            "worker/job.js",
            "const q = connect(process.env.BROKER);\nq.subscribe('orders', {groupId:'journal'}, record)",
        ),
        (
            "billing/main.go",
            "package billing\nfunc run(){ q:=connect(os.Getenv(\"STREAM\")); q.Subscribe(\"orders\", \"accounting\", handle) }",
        ),
        (
            "decoy/job.rb",
            "q = connect(ENV['QUEUE'])\nq.subscribe('orders', handle)",
        ),
        (
            "idle/lib.rs",
            "fn idle(){ let q=connect(env::var(\"QUEUE\")); /* q.publish(\"orders\", request) */ }",
        ),
        (
            "orders.proto",
            "syntax = \"proto3\"; package shop; message OrderPlaced { string id = 1; }",
        ),
    ]);
    let data = query(&s, json!({"kind":"messages"}));
    let rows = data["channels"].as_array().unwrap();
    let bus = rows.iter().find(|r| r["broker"] == "bus").unwrap();
    assert_eq!(bus["topic"], "orders");
    assert_eq!(bus["publishers"].as_array().unwrap().len(), 1);
    assert_eq!(bus["publishers"][0]["role"], "checkout");
    assert_eq!(bus["publishers"][0]["site"]["line"], 2);
    assert_eq!(bus["publishers"][0]["contract"]["path"], "orders.proto");
    let mut groups: Vec<_> = bus["subscribers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["group"].as_str().unwrap())
        .collect();
    groups.sort_unstable();
    assert_eq!(groups, ["accounting", "journal"]);
    assert!(
        rows.iter()
            .any(|r| r["broker"] == "other" && r["publishers"].as_array().unwrap().is_empty())
    );
    assert!(!bus.to_string().contains("decoy"));
}

#[test]
fn http_paths_keep_port_templates_prefixes_and_dynamic_gaps() {
    let s = snapshot(&[
        (
            "compose.yaml",
            "services: {ui: {build: ./ui, environment: {API: 'http://shop:8080/api'}}, shop: {build: ./shop}}",
        ),
        (
            "ui/app.js",
            "fetch(process.env.API+'/orders/42');\nfetch('http://shop:6060/api/orders/42');\nfetch(process.env.API + userId + '/42');",
        ),
        (
            "shop/routes.py",
            "@router.get('/api/orders/{id}')\ndef read(): pass\n@router.post('/api/orders/{id}')\ndef write(): pass\n@app.get('/42')\ndef suffix(): pass",
        ),
    ]);
    let data = query(
        &s,
        json!({"kind":"code","from":"ui","to":"shop","setting":"API","from_root":"ui","to_root":"shop"}),
    );
    assert_eq!(data["matches"].as_array().unwrap().len(), 1, "{data}");
    let m = &data["matches"][0];
    assert_eq!(m["server"]["line"], 1);
    assert_eq!(m["client"]["line"], 1);
    assert!(m["evidence"].to_string().contains("base_path"));
    assert!(m["evidence"].to_string().contains("port"));
    assert!(m["evidence"].to_string().contains("template"));
    assert!(data["gaps"].to_string().contains("dynamic"));
}

#[test]
fn two_rpc_receivers_share_the_method_but_only_one_uses_this_setting() {
    let s = snapshot(&[
        (
            "api.proto",
            "package demo; service Billing { rpc Charge(Request) returns (Reply); rpc Unused(Request) returns (Reply); }",
        ),
        (
            "ui/main.py",
            "a=grpc.insecure_channel(os.getenv('ONE'))\nb=grpc.insecure_channel(os.getenv('TWO'))\nfirst=BillingStub(a)\nsecond=BillingStub(b)\nfirst.Charge(req)\nsecond.Charge(req)\nlogger.Charge(req)",
        ),
        (
            "api/impl.py",
            "class Service(BillingServicer):\n    def Charge(self,req): pass\nadd_BillingServicer_to_server(Service(), server)",
        ),
    ]);
    for (key, line) in [("ONE", 5), ("TWO", 6)] {
        let data = serde_json::to_value(find(&s, "ui", "api", "billing", key).unwrap()).unwrap();
        let hits = data["matches"].as_array().unwrap();
        assert_eq!(hits.len(), 1, "{data}");
        assert_eq!(hits[0]["client"]["line"], line);
        assert_eq!(hits[0]["operation"], "demo.Billing/Charge");
        for marker in ["construction", "registration", "channel"] {
            assert!(hits[0]["evidence"].to_string().contains(marker), "{data}");
        }
    }
}

#[test]
fn prefix_and_port_evidence_select_routes_without_suffix_guessing() {
    for (rule, count) in [("app.use('/public', orders);", 1), ("", 2)] {
        let code = format!("{rule}\norders.get('/items/:id', run);\nother.get('/items/:id', run);");
        let path = if rule.is_empty() {
            "/items/5"
        } else {
            "/public/items/5"
        };
        let caller = format!("fetch('http://gateway{path}');");
        let s = snapshot(&[("shop/c.js", &caller), ("api/run.js", &code)]);
        let data =
            serde_json::to_value(find(&s, "shop", "api", "gateway", "URL").unwrap()).unwrap();
        assert_eq!(data["matches"].as_array().unwrap().len(), count, "{data}");
        if count == 1 {
            assert!(
                data["matches"][0]["evidence"]
                    .to_string()
                    .contains("prefix")
            );
        } else {
            assert_eq!(data["matches"][0]["ambiguous"], true);
        }
    }
    let s = snapshot(&[
        (
            "shop/send.js",
            "fetch('http://gateway:8090/public/orders/5'); fetch('http://gateway/wrong/orders/5');",
        ),
        (
            "api/routes.js",
            "rewritePrefix('/public', '/internal');\napp.listen(8090); app.get('/internal/orders/{id}', run);\nother.listen(7070); other.get('/internal/orders/{id}', run);\napp.post('/internal/orders/{id}', run);",
        ),
    ]);
    let data = serde_json::to_value(find(&s, "shop", "api", "gateway", "URL").unwrap()).unwrap();
    assert_eq!(data["matches"].as_array().unwrap().len(), 1, "{data}");
    assert_eq!(data["matches"][0]["server"]["line"], 2);
    for marker in ["port", "rewrite", "template"] {
        assert!(data["matches"][0]["evidence"].to_string().contains(marker));
    }
}

#[test]
fn same_method_on_unrelated_receivers_and_an_unused_stub_do_not_supply_a_call() {
    let s = snapshot(&[
        (
            "api.proto",
            "package demo; service Sync { rpc Push(Item) returns (Result); }",
        ),
        (
            "client/client.js",
            "const unused = new SyncClient(process.env.API); log.push(1);",
        ),
        (
            "api/server.py",
            "class SyncServicer:\n    def Push(self): pass",
        ),
    ]);
    assert!(
        find(&s, "client", "api", "sync", "API")
            .unwrap()
            .matches
            .is_empty()
    );
}

#[test]
fn reverse_search_is_scoped_cached_and_invalidated_by_source_and_routing() {
    let c = Catalog::default();
    let manifest = "services: {ui: {build: ./ui, environment: {URL: 'http://api:8080/v1'}}, api: {build: ./api}}";
    let target = "app.listen(8080); app.get('/v1/items/:id',handle);";
    let files = |config: &str, handler: &str, extra: &str| {
        snapshot(&[
            ("compose.yaml", config),
            (
                "staging/compose.yaml",
                "services: {client: {build: ., environment: {URL: 'http://api:8080/v1'}}, api: {}}",
            ),
            (
                "staging/other.py",
                "requests.get('http://api:8080/v1/items/4')",
            ),
            ("ui/client.ts", "fetch(process.env.URL + '/items/1')"),
            ("api/server.js", handler),
            ("extra.py", extra),
        ])
    };
    let callers = |s: &Snapshot| run(&c, s, json!({"kind":"callers","target":"api"}), json!({}));
    let s = files(manifest, target, "pass");
    let first = callers(&s);
    assert_eq!(first["matches"].as_array().unwrap().len(), 1, "{first}");
    let m = &first["matches"][0];
    assert_eq!(m["from"], "ui");
    assert_eq!(m["candidate"]["client"]["path"], "ui/client.ts");
    assert_eq!(first["reused"], 0);
    let again = callers(&files(manifest, target, "print(1)"));
    assert_eq!(again["reused"], 1);
    assert_ne!(first["snapshot"], again["snapshot"]);
    let changed = callers(&files(manifest, "app.get('/other',handle);", "pass"));
    assert_eq!(changed["reused"], 0);
    assert_eq!(changed["matches"], json!([]));
    let moved = callers(&files(&manifest.replace("/v1", "/v2"), target, "pass"));
    assert_eq!(moved["reused"], 0);
    assert_eq!(moved["matches"], json!([]));
    let result = run(
        &c,
        &s,
        json!({"kind":"callers","target":"api","site":m["candidate"]["server"]}),
        json!({}),
    );
    assert_eq!(result["matches"], first["matches"]);
}

#[test]
fn an_exhausted_or_unknown_caller_scope_is_partial() {
    let big = " ".repeat(262145);
    let s = snapshot(&[
        (
            "compose.yaml",
            "services: {front: {build: ./front, environment: {URL: 'http://api'}}, missing: {environment: {URL: 'http://api'}}, api: {build: ./api}}",
        ),
        ("front/large.js", &big),
        ("api/api.py", "@get('/ok')\ndef run(): pass"),
    ]);
    let reply = query(&s, json!({"kind":"callers","target":"api"}));
    assert_eq!(reply["partial"], true);
    assert_eq!(reply["unmapped"], 1);
    assert_eq!(reply["searched"][0]["client"]["skipped"], 1);
    assert_eq!(reply["matches"], json!([]));
}

#[test]
fn kubernetes_finds_callers_and_channel_evidence_in_only_the_selected_namespace_and_scope() {
    let service =
        "apiVersion: v1\nkind: Service\nmetadata: {name: api}\nspec: {selector: {app: service}}";
    let manifest = format!(
        "{service}\n---\napiVersion: v1\nkind: Pod\nmetadata: {{name: worker, labels: {{app: service}}}}\n---\napiVersion: v1\nkind: Pod\nmetadata: {{name: client}}\nspec: {{containers: [{{env: [{{name: API, value: 'http://api'}}]}}]}}"
    );
    let s = snapshot(&[
        ("k8s/local/roles.yaml", &manifest),
        ("k8s/prod/roles.yaml", service),
        (
            "src/ui.rb",
            "http.get(ENV['API'] + '/a')\nbus = connect(ENV['API'])\nbus.publish('news', msg)",
        ),
        ("backend/server.py", "@app.get('/a')\ndef handler(): pass"),
    ]);
    let search = |detail: Value| {
        Catalog::default().read(&s,&serde_json::from_value(json!({
        "provider":"kubernetes","scope":"k8s/local","roots":{"default/Pod/client":"src","default/Pod/worker":"backend"},"detail":detail})).unwrap()).unwrap()
    };
    let found = search(json!({"kind":"callers","target":"default/Pod/worker"}));
    assert_eq!(found["matches"][0]["from"], "default/Pod/client", "{found}");
    assert_eq!(found["matches"][0]["via"]["line"], 4);
    let channels = search(json!({"kind":"messages"}));
    assert_eq!(channels["channels"][0]["broker"], "default/Service/api");
}

#[test]
fn transport_bindings_and_rpc_construction_cross_all_analyzers() {
    for (file, text) in [
        (
            "sender.c",
            r#"void send(){ Bus *b=connect(getenv("BUS")); b->publish("orders",item); Client *c=NewSyncClient(getenv("API")); c->Push(req); }"#,
        ),
        (
            "sender.cpp",
            r#"void send(){ auto b=connect(getenv("BUS")); b->publish("orders",item); auto c=Sync::NewStub(getenv("API")); c->Push(req); }"#,
        ),
        (
            "Sender.java",
            r#"class Sender { void send(){ Bus b=connect(System.getenv("BUS")); b.publish("orders",item); SyncStub c=new SyncStub(System.getenv("API")); c.push(req); } }"#,
        ),
        (
            "Sender.cs",
            r#"class Sender { void Send(){ var b=Connect(Environment.GetEnvironmentVariable("BUS")); b.Publish("orders",item); var c=new SyncClient(Environment.GetEnvironmentVariable("API")); c.Push(req); } }"#,
        ),
        (
            "sender.go",
            r#"package sender
func send(){ b:=connect(os.Getenv("BUS")); b.Publish("orders",item); c:=pb.NewSyncClient(os.Getenv("API")); c.Push(req) }"#,
        ),
        (
            "sender.rs",
            r#"fn send(){ let b=connect(std::env::var("BUS")); b.publish("orders",item); let c=SyncClient::new(std::env::var("API")); c.push(req); }"#,
        ),
        (
            "sender.py",
            "b=connect(os.getenv('BUS'))\nb.publish('orders',item)\nc=SyncStub(os.getenv('API'))\nc.Push(req)",
        ),
        (
            "sender.rb",
            "b=connect(ENV['BUS'])\nb.publish('orders',item)\nc=Sync::Stub.new(ENV['API'])\nc.push(req)",
        ),
        (
            "sender.js",
            "const b=connect(process.env.BUS); b.publish('orders',item); const c=new SyncClient(process.env.API); c.push(req);",
        ),
        (
            "sender.ts",
            "const b=connect(process.env.BUS); b.publish('orders',item); const c=new SyncClient(process.env.API); c.push(req);",
        ),
        (
            "sender.tsx",
            "const b=connect(process.env.BUS); b.publish('orders',item); const c=new SyncClient(process.env.API); c.push(req);",
        ),
    ] {
        let s = snapshot(&[
            (
                "compose.yaml",
                "services: {sender: {build: ./src, environment: {BUS: 'broker:9000', API: 'api:9000'}}, broker: {}, api: {build: ./api}}",
            ),
            (&format!("src/{file}"), text),
            (
                "api/handler.py",
                "class SyncServicer:\n    def Push(self,req): pass",
            ),
            (
                "sync.proto",
                "service Sync { rpc Push(Event) returns (Reply); }",
            ),
        ]);
        let events = query(&s, json!({"kind":"messages"}));
        assert_eq!(events["channels"][0]["broker"], "broker", "{file} {events}");
        assert_eq!(events["channels"][0]["publishers"][0]["role"], "sender");
        let calls = query(&s, json!({"kind":"callers","target":"api"}));
        let m = &calls["matches"][0]["candidate"];
        assert_eq!(m["operation"], "Sync/Push", "{file} {calls}");
        assert!(
            m["evidence"].to_string().contains("construction"),
            "{file} {m}"
        );
        assert!(
            !m["gaps"].to_string().contains("unverified_target"),
            "{file} {m}"
        );
    }
}

#[test]
fn message_settings_are_lexical_and_do_not_copy_payloads_or_cross_brokers() {
    let s = snapshot(&[
        (
            "compose.yaml",
            "services: {writer: {build: ./src, environment: {ONE: 'one:9000', TWO: 'two:9000'}}, one: {}, two: {}}",
        ),
        (
            "src/client.ts",
            r#"const a=connect(process.env.ONE);
const b=connect(process.env.TWO);
a.publish('orders', 'private-value');
b.subscribe('orders', record);
a.publish(runtimeName, item);
function decoy(a){a.subscribe('orders', wrong);}
"#,
        ),
    ]);
    let data = query(&s, json!({"kind":"messages"}));
    assert_eq!(data["channels"][0]["subscribers"], json!([]));
    assert_eq!(data["channels"][1]["publishers"], json!([]));
    assert!(!data.to_string().contains("private-value"));
    assert!(data["gaps"].to_string().contains("dynamic_topic"));
}

#[test]
fn literal_broker_addresses_respect_ports_and_unmatched_hosts() {
    let s = snapshot(&[
        (
            "compose.yaml",
            "services: {worker: {build: ./app, environment: {BUS: 'bus:9000'}}, bus: {}}",
        ),
        (
            "app/job.py",
            "a=connect('bus:9000')\na.publish('jobs',msg)\nb=connect('bus:8000')\nb.publish('jobs',msg)\nc=connect('elsewhere:9000')\nc.subscribe('jobs',f)",
        ),
    ]);
    let channels = query(&s, json!({"kind":"messages"}))["channels"].clone();
    assert_eq!(channels.as_array().unwrap().len(), 1);
    assert_eq!(channels[0]["publishers"].as_array().unwrap().len(), 1);
    assert_eq!(channels[0]["subscribers"], json!([]));
}

#[test]
fn template_segments_match_one_nonempty_literal_and_all_static_segments() {
    let s = snapshot(&[
        (
            "ui/cli.js",
            "fetch('http://api/a/');fetch('http://api/other/2');fetch('http://api/a/2/extra');fetch('http://api/a/2');fetch('http://api/static');",
        ),
        (
            "api/routes.py",
            "@get('/a/{id}')\ndef one(): pass\n@get('/static')\ndef direct(): pass\n@post('/a/{id}')\ndef edit(): pass",
        ),
    ]);
    let result = find(&s, "ui", "api", "api", "API").unwrap();
    assert_eq!(result.matches.len(), 2, "{result:?}");
}

#[test]
fn ordinary_address_hops_are_not_implementation_aliases() {
    let s = snapshot(&[
        (
            "compose.yaml",
            "services: {ui: {build: ./ui, environment: {URL: 'http://api'}}, upstream: {build: ./other, environment: {HOST: 'http://ui'}}, api: {build: ./api}}",
        ),
        ("api/a.py", "@app.get('/same')\ndef handler(): pass"),
        ("ui/live.py", "requests.get('http://api/same')"),
        ("other/decoy.js", "fetch('http://ui/same')"),
    ]);
    let result = query(&s, json!({"kind":"callers","target":"api"}));
    assert_eq!(result["searched"].as_array().unwrap().len(), 1, "{result}");
    assert_eq!(result["matches"].as_array().unwrap().len(), 1);
    assert_eq!(result["matches"][0]["from"], "ui");
}

#[test]
fn reverse_rpc_lookup_is_anchored_to_the_selected_contract() {
    let proto = "package example; service Checkout { rpc Verify(Request) returns (Reply); }";
    let s = snapshot(&[
        (
            "compose.yaml",
            "services: {cli: {build: ./cli, environment: {ADDR: 'api:9000'}}, api: {build: ./api}}",
        ),
        (
            "cli/main.py",
            "client=CheckoutStub(os.getenv('ADDR'))\nclient.Verify(msg)",
        ),
        (
            "api/service.py",
            "class CheckoutServicer:\n    def Verify(self,req):pass",
        ),
        ("a.proto", proto),
        ("b.proto", proto),
    ]);
    let key = s.file_by_path("b.proto").unwrap();
    let found = query(
        &s,
        json!({"kind":"callers","target":"api","site":{"file":key.id(),"version":key.version(),"line":1}}),
    );
    assert_eq!(found["matches"].as_array().unwrap().len(), 1);
    assert_eq!(
        found["matches"][0]["candidate"]["contract"]["path"],
        "b.proto"
    );
}

#[test]
fn gateway_target_disambiguates_identical_handlers_and_invalidates_upstream_results() {
    let c = Catalog::default();
    for (rules, count) in [
        (
            "createProxyMiddleware({target:'http://shop:7000',pathRewrite:{'^/buy':'/v1'}});\ncreateProxyMiddleware({target:'http://billing:8000',pathRewrite:{'^/pay':'/v1'}});",
            1,
        ),
        ("rewritePrefix('/buy', '/v1');", 2),
    ] {
        let s = snapshot(&[
            (
                "compose.yaml",
                "services: {ui: {build: ./ui, environment: {API: 'http://edge:9999'}}, edge: {build: ./edge, environment: {UPSTREAM: 'http://shop:7000', OTHER: 'http://billing:8000'}}, shop: {build: ./shop}, billing: {build: ./billing}}",
            ),
            ("ui/main.js", "fetch(process.env.API+'/buy/items');"),
            ("edge/routes.js", rules),
            (
                "shop/handler.js",
                "router.listen(7000);router.get('/v1/items', run);",
            ),
            (
                "billing/handler.py",
                "@app.get('/v1/items')\ndef charge():pass",
            ),
        ]);
        let data = query(
            &s,
            json!({"kind":"code","from":"ui","to":"edge","setting":"API","from_root":"ui","to_root":"edge"}),
        );
        assert_eq!(data["matches"].as_array().unwrap().len(), count, "{data}");
        let hit = &data["matches"][0];
        if count == 1 {
            assert_eq!(hit["server"]["path"], "shop/handler.js");
            assert_eq!(hit["receiver"], "shop");
            assert!(hit["evidence"].to_string().contains("forwarding_address"));
        }
        assert_eq!(hit["ambiguous"], count == 2);
        let up = run(&c, &s, json!({"kind":"callers","target":"edge"}), json!({}));
        assert_eq!(up["matches"].as_array().unwrap().len(), count, "{up}");
        assert_eq!(up["reused"], 0);
        if count == 1 {
            let reverse = run(
                &c,
                &s,
                json!({"kind":"callers","target":"shop","site":hit["server"]}),
                json!({}),
            );
            assert_eq!(reverse["matches"][0]["from"], "ui", "{reverse}");
            assert_eq!(reverse["matches"][0]["candidate"]["receiver"], "shop");
        }
    }
}

#[test]
fn explicit_rpc_package_and_registration_exclude_unrelated_same_named_methods() {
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
            "cli/client.ts",
            "const a=new red.BankClient(process.env.TARGET); a.debit(req);",
        ),
        (
            "server/registration.js",
            "server.addService(api.red.Bank.service, {debit: account}); server.addService(api.blue.Bank.service, {debit: alternate}); class Unrelated { debit(){} }",
        ),
    ]);
    let result = find(&s, "cli", "server", "api", "TARGET").unwrap();
    assert_eq!(result.matches.len(), 1, "{result:?}");
    assert_eq!(result.matches[0].operation, "red.Bank/Debit");
}

#[test]
fn rpc_client_that_has_been_shadowed_or_reassigned_cannot_borrow_a_file_marker() {
    let s = snapshot(&[
        ("bank.proto", "service Bank { rpc Debit(M) returns (R); }"),
        (
            "cli/client.js",
            "let client=new BankClient(process.env.TARGET); function wrong(client){client.debit(req)}; client.debit(req); client=new BankClient(process.env.OTHER); client.debit(req);",
        ),
        (
            "server/bank.py",
            "class BankServicer:\n    def Debit(self):pass\nclass Logger:\n    def Debit(self):pass",
        ),
    ]);
    let matches = find(&s, "cli", "server", "api", "TARGET").unwrap().matches;
    assert_eq!(matches.len(), 1, "{matches:?}");
    assert_eq!(matches[0].server.line, 2);
}

#[test]
fn rpc_setup_fields_keep_target_provenance_and_mark_conditional_replacements() {
    let s = snapshot(&[
        ("demo.proto", "service Ledger { rpc Write(M) returns (R); }"),
        (
            "cli/init.go",
            r#"package app
func setup(){
    readSetting(&svc.primaryAddr,"A")
    channel := createClient(svc.primaryAddr)
    svc.writer = pb.NewLedgerClient(channel)
    readSetting(&svc.backupAddr,"B")
    channel = createClient(svc.backupAddr)
    svc.backup = pb.NewLedgerClient(channel)
}
func (r *runner) run() {
    writer := r.writer
    if offline { writer = pb.NewLedgerClient(other) }
    writer.Write(req)
    r.backup.Write(req)
}"#,
        ),
        (
            "server/impl.py",
            "class LedgerServicer:\n    def Write(self,req): pass",
        ),
    ]);
    for (key, line, ctor) in [("A", 13, 5), ("B", 14, 8)] {
        let result =
            serde_json::to_value(find(&s, "cli", "server", "ledger", key).unwrap()).unwrap();
        let matches = result["matches"].as_array().unwrap();
        assert_eq!(matches.len(), 1, "{key} {result}");
        assert_eq!(matches[0]["client"]["line"], line);
        assert!(
            matches[0]["evidence"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["kind"] == "construction" && e["site"]["line"] == ctor),
            "{result}"
        );
        assert!(matches[0]["gaps"].to_string().contains("field"));
        if key == "A" {
            assert!(matches[0]["gaps"].to_string().contains("conditional"));
        }
    }
}

#[test]
fn unknown_or_ambiguous_mounts_are_visible_gaps() {
    let s = snapshot(&[
        (
            "ui/c.js",
            "fetch('http://api/items'); fetch('http://api/a/items');",
        ),
        (
            "api/routes.js",
            "app.use(prefix, router); router.get('/items',a); rewritePrefix('/a','/left'); rewritePrefix('/a','/right'); app.get('/left/items',a); app.get('/right/items',b);",
        ),
    ]);
    let result = serde_json::to_value(find(&s, "ui", "api", "api", "API").unwrap()).unwrap();
    assert_eq!(result["matches"].as_array().unwrap().len(), 2, "{result}");
    assert!(result["gaps"].to_string().contains("dynamic_prefix"));
    assert!(
        result["matches"][0]["gaps"]
            .to_string()
            .contains("ambiguous_rewrite")
    );
    assert_eq!(result["matches"][1]["ambiguous"], true);
}

#[test]
fn a_caller_outside_the_address_budget_makes_a_negative_search_incomplete() {
    let mut manifest = String::from("services:\n  api: {build: ./api}\n");
    for i in 0..17 {
        manifest.push_str(&format!(
            "  ui{i}: {{build: ./ui, environment: {{URL: 'http://api'}}}}\n"
        ));
    }
    let s = snapshot(&[
        ("compose.yaml", &manifest),
        ("ui/job.js", "function unrelated(){}"),
        ("api/server.py", "@get('/items')\ndef items(): pass"),
    ]);
    let result = query(&s, json!({"kind":"callers","target":"api"}));
    assert_eq!(result["limited"], true);
    assert_eq!(result["partial"], true);
    assert_eq!(result["searched"].as_array().unwrap().len(), 16);
    assert_eq!(result["matches"], json!([]));
}

#[test]
fn gateway_probes_share_the_same_search_allowance_as_direct_addresses() {
    let mut manifest = String::from(
        "services:\n  backend: {build: ./api}\n  edge: {build: ./edge, environment: {URL: 'http://backend'}}\n",
    );
    for i in 0..16 {
        manifest.push_str(&format!(
            "  cli{i}: {{build: ./ui, environment: {{URL: 'http://edge'}}}}\n"
        ));
    }
    let s = snapshot(&[
        ("compose.yaml", &manifest),
        ("ui/job.js", "fetch('http://edge/items')"),
        ("api/handler.py", "@get('/items')\ndef items(): pass"),
        ("edge/proxy.py", "rewrite_prefix('/items','/items')"),
    ]);
    let data = query(&s, json!({"kind":"callers","target":"backend"}));
    assert_eq!(data["limited"], true);
    assert_eq!(data["searched"].as_array().unwrap().len(), 1);
    assert_eq!(data["probes"].as_array().unwrap().len(), 15);
    assert_eq!(data["matches"].as_array().unwrap().len(), 15);
}

#[test]
fn dynamic_handler_registration_does_not_collapse_to_an_apparent_literal() {
    let s = snapshot(&[
        ("ui/send.js", "fetch('http://api/items');"),
        (
            "api/app.js",
            "app.get(prefix + '/items',run);\napp.get('/items/*',run);",
        ),
    ]);
    let result = find(&s, "ui", "api", "api", "URL").unwrap();
    assert!(result.matches.is_empty());
    assert_eq!(result.gaps.len(), 2);
    assert!(result.gaps.iter().all(|g| g.kind == "dynamic_route"));
}

#[test]
fn a_proxy_target_checks_host_and_port_independently() {
    for (target, expected) in [
        ("http://right", 1),
        ("http://right:7000", 1),
        ("http://right:8080", 0),
        ("http://unknown:7000", 0),
    ] {
        let code =
            format!("createProxyMiddleware({{target:'{target}',pathRewrite:{{'^/in':'/out'}}}})");
        let s = snapshot(&[
            (
                "compose.yaml",
                "services: {ui: {build: ./ui, environment: {API: 'http://edge'}}, edge: {build: ./edge, environment: {A: 'right:7000', B: 'wrong:7000'}}, right: {build: ./right}, wrong: {build: ./wrong}}",
            ),
            ("edge/proxy.js", &code),
            ("ui/client.js", "fetch('http://edge/in/items');"),
            (
                "right/right.py",
                "@app.get('/out/items')\ndef right(): pass",
            ),
            (
                "wrong/wrong.py",
                "@app.get('/out/items')\ndef wrong(): pass",
            ),
        ]);
        let result = query(
            &s,
            json!({"kind":"code","from":"ui","to":"edge","setting":"API","from_root":"ui","to_root":"edge"}),
        );
        assert_eq!(
            result["matches"].as_array().unwrap().len(),
            expected,
            "{target} {result}"
        );
        if expected == 1 {
            assert_eq!(result["matches"][0]["receiver"], "right");
        }
    }
}

#[test]
fn generated_java_factories_keep_their_receiver_and_channel_target() {
    let s = snapshot(&[
        (
            "svc.proto",
            "package payments; service Ledger { rpc Write(M) returns (R); }",
        ),
        (
            "client/Caller.java",
            r#"class Caller {
            void send() {
                var first=ManagedChannelBuilder.forTarget(System.getenv("A")).usePlaintext().build();
                var second=ManagedChannelBuilder.forTarget(System.getenv("B")).build();
                var one=LedgerGrpc.newBlockingStub(first);
                var two=LedgerGrpc.newBlockingStub(second);
                one.write(req);
                two.write(req);
            }
        }"#,
        ),
        (
            "server/Ledger.java",
            "class Handler extends LedgerGrpc.LedgerImplBase {public void write(Request req) {}}",
        ),
    ]);
    let result = find(&s, "client", "server", "ledger", "A").unwrap();
    assert_eq!(result.matches.len(), 1, "{result:?}");
    assert_eq!(result.matches[0].client.line, 7);
    assert_eq!(result.matches[0].binding.as_ref().unwrap().line, 3);
}

#[test]
fn a_local_setting_in_an_unrelated_function_is_not_http_address_evidence() {
    let s = snapshot(&[
        (
            "client/app.js",
            "function unrelated(){const base=process.env.API;} function send(){fetch(base+'/orders');}",
        ),
        (
            "server/handler.py",
            "@router.get('/orders')\ndef run():pass",
        ),
    ]);
    assert!(
        find(&s, "client", "server", "shop", "API")
            .unwrap()
            .matches
            .is_empty()
    );
}

#[test]
fn disconnected_rpc_constructors_leave_ambiguous_targets_visible() {
    let s = snapshot(&[
        (
            "billing.proto",
            "service Billing { rpc Charge(Request) returns (Reply); }",
        ),
        (
            "client/main.py",
            "key=os.getenv('ADDRESS')\na=BillingStub(first_channel)\nb=BillingStub(second_channel)\na.Charge(req)\nb.Charge(req)",
        ),
        (
            "api/server.py",
            "class BillingServicer:\n    def Charge(self,req):pass",
        ),
    ]);
    let hits = find(&s, "client", "api", "bank", "ADDRESS")
        .unwrap()
        .matches;
    assert_eq!(hits.len(), 2);
    assert!(
        hits.iter()
            .all(|m| m.ambiguous && m.gaps.contains(&"unverified_target"))
    );
}

#[test]
fn a_send_payload_alone_does_not_become_a_topic() {
    let s = snapshot(&[
        (
            "compose.yaml",
            "services: {worker: {build: ./src, environment: {BUS: 'broker:9092'}}, broker: {}}",
        ),
        (
            "src/main.js",
            "const producer=connect(process.env.BUS); producer.send('privatePayload'); producer.send({topic:'notices',messages:items});",
        ),
    ]);
    let result = query(&s, json!({"kind":"messages"}));
    assert!(!result.to_string().contains("privatePayload"));
    assert_eq!(result["channels"].as_array().unwrap().len(), 1);
    assert_eq!(result["channels"][0]["topic"], "notices");
}
#[path = "relationships/review.rs"]
mod review;
