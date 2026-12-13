//! A candidate must retain the exact source, configuration anchor and role scopes.
use std::sync::Arc;
use vizzi_core::{
    analysis::Languages,
    model::{Document, Snapshot, WorkspaceId},
    policy::{PolicyConfig, SourcePolicy},
    service_map::{configured_in, operations::find},
};

fn snapshot(files: &[(&str, &str)]) -> Snapshot {
    let id = WorkspaceId::derive(&[b"operations"]);
    let languages = Languages::builtin().unwrap();
    let policy = SourcePolicy::new(
        PolicyConfig::default(),
        languages.names().map(str::to_owned),
    )
    .unwrap();
    let docs = files
        .iter()
        .map(|(path, text)| {
            let classification = policy.classify(path).unwrap().unwrap();
            Arc::new(
                Document::capture(
                    id.clone(),
                    path.to_string(),
                    text.as_bytes(),
                    vec![],
                    classification,
                )
                .unwrap(),
            )
        })
        .collect();
    Snapshot::new(id, docs, policy.id().clone()).unwrap()
}

#[test]
fn compose_suggests_captured_directories_without_revealing_other_bindings() {
    let src = snapshot(&[
        ("apps/client/main.go", ""),
        ("apps/server/server.py", ""),
        ("api/src/main.rs", ""),
    ]);
    let map = configured_in(
        r#"services:
  caller:
    build: ../apps/client
  backend:
    build:
      context: ..
      dockerfile: ${BUILD_FILE}
  remote: {build: "https://example.org/repo"}
  missing: {build: "${UNKNOWN}"}
  outside: {build: "../../api"}
  worker: {build: ../apps/client}
"#,
        Some("services: {worker: {build: ../api}}"),
        "BUILD_FILE=apps/server/Dockerfile\nUNKNOWN=private-not-a-dir",
        Some((&src, "deploy/compose.yaml")),
    )
    .unwrap();
    let roots = &map.source_roots;
    assert_eq!(roots.len(), 3);
    assert_eq!(roots["caller"], "apps/client");
    assert_eq!(roots["backend"], "apps/server");
    assert_eq!(roots["worker"], "api");
    assert!(
        !serde_json::to_string(&map)
            .unwrap()
            .contains("private-not-a-dir")
    );
}

#[test]
fn follows_output_address_bindings_and_preserves_alternative_routes() {
    let src = snapshot(&[
        (
            "client/run.go",
            r#"package main
func setup() { readSetting(&cfg.itemAddr, "ITEMS_ADDR") }
func send() {
    req, err := http.NewRequestWithContext(ctx, "POST", svc.itemAddr + "/refresh", data)
    http.Get("http://other/refresh")
    http.Get("http://store/absent")
    // http.Post("http://store/ignored", nil)
}"#,
        ),
        (
            "server/api.rb",
            "post \"/refresh\" do\n  persist\nend\nget '/refresh' do\nend\npost '/ignored' do\nend",
        ),
        (
            "server/another.rs",
            "#[post(\"/refresh\")]\nfn refresh() {}",
        ),
        (
            "server-other/unused.py",
            "@app.post('/refresh')\ndef touch(): pass",
        ),
    ]);
    let result = find(&src, "client", "server", "store", "ITEMS_ADDR").unwrap();
    assert_eq!(result.matches.len(), 2);
    for entry in &result.matches {
        assert_eq!(entry.operation, "POST /refresh");
        assert_eq!(entry.binding.as_ref().unwrap().line, 2);
        assert_eq!(entry.client.line, 4);
        assert_eq!(entry.server.line, 1);
        assert_eq!(
            &entry.client.version,
            src.file_by_path("client/run.go").unwrap().version()
        );
        assert!(entry.contract.is_none());
    }
    assert_eq!(result.matches[0].server.path, "server/another.rs");
    assert_eq!(result.matches[1].server.path, "server/api.rb");
    assert!(
        find(&src, "client", "server", "store", "OTHER_SETTING")
            .unwrap()
            .matches
            .is_empty()
    );
}

#[test]
fn http_candidates_cross_every_supported_language_and_ignore_lookalikes() {
    let files = [
        (
            "client/example.c",
            r#"void f(){ http_get("http://shop:8080/cart"); }"#,
        ),
        (
            "client/example.cpp",
            r#"void f(){ client.Get("https://shop/cart"); }"#,
        ),
        (
            "client/example.cs",
            r#"class C { void f(){ http.GetAsync("http://shop/cart"); } }"#,
        ),
        (
            "client/Example.java",
            r#"class Example { void f(){ client.get("http://shop/cart"); } }"#,
        ),
        (
            "client/example.go",
            r#"package pkg
func send() { http.Get("http://shop/cart") }"#,
        ),
        (
            "client/example.rs",
            r#"fn f(){ client.get("https://shop/cart"); }"#,
        ),
        (
            "client/example.py",
            r#"requests.get(os.getenv("CART_URL") + "/cart")"#,
        ),
        (
            "client/example.rb",
            r#"http.get(ENV["CART_URL"] + "/cart")"#,
        ),
        ("client/example.js", r#"fetch("http://shop/cart");"#),
        (
            "client/example.ts",
            r#"fetch(process.env.CART_URL + "/cart");"#,
        ),
        (
            "client/example.tsx",
            r#"const run = () => fetch("http://shop/cart");"#,
        ),
        (
            "client/decoy.js",
            r#"// fetch("http://shop/cart")
const docs = 'fetch("http://shop/cart")';
fetch("http://shop.invalid/cart");
fetch("http://shop/cart", {method:"POST"});
fetch("http://shop/cart/" + id);
fetch("http://shop/cartoon");
"#,
        ),
        ("server/api.py", "@router.get('/cart')\ndef cart(): pass"),
    ];
    let src = snapshot(&files);
    let result = find(&src, "client", "server", "shop", "CART_URL").unwrap();
    let mut paths: Vec<_> = result
        .matches
        .iter()
        .map(|m| m.client.path.as_str())
        .collect();
    paths.sort_unstable();
    let mut expected: Vec<_> = files[..11].iter().map(|f| f.0).collect();
    expected.sort_unstable();
    assert_eq!(paths, expected);
}

#[test]
fn grpc_needs_an_invoked_method_contract_and_receiver_side_evidence() {
    let src = snapshot(&[
        (
            "api/billing.proto",
            r#"syntax = "proto3";
package demo;
service Billing {
  rpc TakePayment (Request) returns (Reply);
  rpc Refund (Request) returns (Reply);
}"#,
        ),
        (
            "caller/main.go",
            r#"package remote
func run(){
  addr := os.Getenv("BANK")
  stub := pb.NewBillingClient(connect(addr))
  stub.TakePayment(ctx, req)
  // stub.Refund(ctx, req)
}"#,
        ),
        (
            "worker/impl.js",
            r#"server.addService(api.demo.Billing.service, {takePayment: debit, refund: repay})"#,
        ),
        ("worker/decoy.py", "def TakePayment(): pass\n# Billing"),
    ]);
    let matches = find(&src, "caller", "worker", "bank", "BANK")
        .unwrap()
        .matches;
    assert_eq!(matches.len(), 1);
    let entry = &matches[0];
    assert_eq!(entry.operation, "demo.Billing/TakePayment");
    assert_eq!(entry.contract.as_ref().unwrap().line, 4);
    assert_eq!(entry.client.line, 5);
    assert_eq!(entry.server.path, "worker/impl.js");
    assert_eq!(entry.server.line, 1);
    assert!(
        find(&src, "caller", "worker", "bank", "OTHER")
            .unwrap()
            .matches
            .is_empty()
    );
}

#[test]
fn registration_shapes_are_searched_in_the_selected_destination_only() {
    let files = [
        (
            "client/main.ts",
            r#"fetch("http://internal/v1/ready", {method:"POST"})"#,
        ),
        (
            "server/api.c",
            r#"void init(){ register_route("POST", "/v1/ready", handler); }"#,
        ),
        (
            "server/router.cpp",
            r#"void init(){ router.Post("/v1/ready", handler); }"#,
        ),
        (
            "server/app.cs",
            r#"class C { [HttpPost("/v1/ready")] public void Run() {} }"#,
        ),
        (
            "server/Api.java",
            r#"class Api { @PostMapping("/v1/ready") void api() {} }"#,
        ),
        (
            "server/router.go",
            "package main\nfunc setup(){ http.HandleFunc(\"POST /v1/ready\", run) }",
        ),
        ("server/api.rs", r#"#[post("/v1/ready")] fn api() {}"#),
        ("server/api.rb", "post '/v1/ready' do\nend"),
        ("server/api.py", "@api.post('/v1/ready')\ndef ready(): pass"),
        ("server/route.js", r#"router.post("/v1/ready", handler)"#),
        ("server/route.ts", r#"router.post("/v1/ready", handler)"#),
        ("server/route.tsx", r#"router.post("/v1/ready", handler)"#),
        (
            "server/decoy.js",
            r#"app.get("/v1/ready", handler); // app.post('/v1/ready', handler)
app.post("/v1/ready/" + version, handler)"#,
        ),
    ];
    let discovery_files = files
        .iter()
        .map(|&(path, text)| (path, text.replace("http://internal/", "http://server/")))
        .collect::<Vec<_>>();
    let src = snapshot(
        &discovery_files
            .iter()
            .map(|(path, text)| (*path, text.as_str()))
            .collect::<Vec<_>>(),
    );
    let graph = vizzi_core::architecture::discover(
        &src,
        vizzi_core::architecture::providers(),
        Default::default(),
    )
    .unwrap()
    .map
    .unwrap();
    assert_eq!(
        graph.links.len(),
        11,
        "{:?}",
        graph
            .links
            .iter()
            .map(|l| &l.target.as_ref().unwrap().path)
            .collect::<Vec<_>>()
    );
    assert!(
        graph
            .links
            .iter()
            .all(|l| l.from == "client" && l.to == "server" && l.label == "POST /v1/ready")
    );
    let src = snapshot(&files);
    let matches = find(&src, "client", "server", "internal", "URL")
        .unwrap()
        .matches;
    let mut actual: Vec<_> = matches.iter().map(|m| m.server.path.as_str()).collect();
    actual.sort_unstable();
    let mut expected: Vec<_> = files[1..12].iter().map(|f| f.0).collect();
    expected.sort_unstable();
    assert_eq!(actual, expected);
}

#[test]
fn coverage_and_partial_results_are_explicit() {
    let large = " ".repeat(262145);
    let routes = "app.get('/items', handler);\n".repeat(65);
    let src = snapshot(&[
        ("web/get.js", "fetch('http://shop/items')"),
        ("web/extra.rb", &large),
        ("target-dir/routes.js", &routes),
    ]);
    let result = find(&src, "web", "target-dir", "shop", "SHOP").unwrap();
    assert_eq!(result.client.skipped, 1);
    assert_eq!(result.client.scanned, 1);
    assert_eq!(result.server.scanned, 1);
    assert_eq!(result.matches.len(), 64);
    assert!(result.limited);
}

#[test]
fn client_calls_and_handlers_need_compatible_rpc_service_markers() {
    let src = snapshot(&[
        (
            "contracts/action.proto",
            r#"syntax = "proto3";
service Warehouse { rpc GetStock (Item) returns (Count); }
service Dispatch { rpc GetStock (Item) returns (Count); }"#,
        ),
        (
            "client/send.py",
            "addr = os.environ['WAREHOUSE_URL']\nclient = WarehouseStub(channel)\nclient.GetStock(query)",
        ),
        (
            "client/decoy.js",
            "const warehouse = process.env.WAREHOUSE_URL;\nobj.getStock(query);",
        ),
        (
            "server/Impl.java",
            "class Impl extends WarehouseImplBase { public void getStock() {} }",
        ),
        (
            "server/Wrong.java",
            "class Wrong extends DispatchImplBase { public void getStock() {} }",
        ),
    ]);
    let matches = find(&src, "client", "server", "warehouse", "WAREHOUSE_URL")
        .unwrap()
        .matches;
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].operation, "Warehouse/GetStock");
    assert_eq!(matches[0].client.path, "client/send.py");
    assert_eq!(matches[0].server.path, "server/Impl.java");
}

#[test]
fn verbs_and_dynamic_components_are_distinct() {
    let src = snapshot(&[
        (
            "client/client.ts",
            r#"const base = process.env.PEER;
const other = process.env.OTHER;
fetch(other+"/change");
fetch(base+"/change", {method: 'DELETE'});
fetch(base+"/change", settings);
fetch("http://peer:secret@wrong/change");
fetch("http://peer:abc/change");
fetch("http://peer/change"+suffix);
client.patch(base + "/change");
client.head(base + "/change");
client.options(base + "/change");
client.request("PUT", base + "/change");"#,
        ),
        (
            "server/server.js",
            r#"app.get("/change", list);
app.delete("/change", remove);
app.patch("/change", change);
app.head("/change", headers);
app.options("/change", options);
app.put("/change", update);"#,
        ),
    ]);
    let matches = find(&src, "client", "server", "peer", "PEER")
        .unwrap()
        .matches;
    assert_eq!(
        matches
            .iter()
            .map(|m| m.operation.as_str())
            .collect::<Vec<_>>(),
        [
            "DELETE /change",
            "HEAD /change",
            "OPTIONS /change",
            "PATCH /change",
            "PUT /change"
        ]
    );
    assert!(
        matches
            .iter()
            .all(|m| m.binding.as_ref().unwrap().line == 1)
    );
}

#[test]
fn generated_stubs_do_not_compete_with_the_registered_service() {
    let src = snapshot(&[
        (
            "contracts/sync.proto",
            "service Sync { rpc Push (Event) returns (Reply); }",
        ),
        (
            "sender/main.py",
            "channel=connect(os.getenv('SINK'))\nc=SyncStub(channel)\nc.Push(data)",
        ),
        (
            "receiver/main.go",
            "package receiver\nfunc setup(){ pb.RegisterSyncServer(server, handler) }\nfunc (h *Handler) Push() {}",
        ),
        (
            "receiver/generated.go",
            "// Code generated by protoc-gen-go-grpc. DO NOT EDIT.\npackage rpc\nfunc (s *SyncServer) Push() {}",
        ),
        (
            "receiver/sync_pb2_grpc.py",
            "class SyncServicer:\n    def Push(self): pass",
        ),
    ]);
    let result = find(&src, "sender", "receiver", "target", "SINK").unwrap();
    assert_eq!(result.matches.len(), 1);
    assert_eq!(result.matches[0].server.path, "receiver/main.go");
    assert_eq!(result.server.skipped, 2);
    assert_eq!(result.server.generated, 2);
}

#[test]
fn malformed_scopes_or_out_of_tree_builds_cannot_suggest_an_unrelated_folder() {
    let src = snapshot(&[
        ("ops/app/src.rb", ""),
        ("ops/a:b/main.ts", ""),
        ("ops/child/main.go", ""),
    ]);
    let map=configured_in("services:\n  root: {build: /app}\n  remote: {build: 'a:b'}\n  relative: {build: child}\n  empty: {build: ''}\n",None,"",Some((&src,"ops/compose.yaml"))).unwrap();
    assert_eq!(map.source_roots.len(), 1);
    assert_eq!(map.source_roots["relative"], "ops/child");
}

#[test]
fn addresses_distinguish_field_bindings_and_one_argument_client_calls_from_routes() {
    let src = snapshot(&[
        (
            "ui/run.go",
            "package ui\nfunc send(){\n host := os.Getenv(\"FEED\")\n http.Get(host + \"/status\")\n}",
        ),
        (
            "api/run.js",
            "client.get('/status');\nrouter.get('/status', run)",
        ),
    ]);
    let result = find(&src, "ui", "api", "reports", "FEED").unwrap();
    assert_eq!(result.matches.len(), 1);
    assert_eq!(result.matches[0].binding.as_ref().unwrap().line, 3);
    assert_eq!(result.matches[0].server.line, 2);
}

#[test]
fn bounded_files_and_parse_failures_keep_independent_coverage() {
    let block = " ".repeat(256 * 1024);
    let paths: Vec<_> = (0..16).map(|i| format!("ui/file{i}.js")).collect();
    let mut files: Vec<_> = paths.iter().map(|p| (p.as_str(), block.as_str())).collect();
    files.extend([("ui/too-many.js", "run()"), ("api/recovery.js", "missing(")]);
    let src = snapshot(&files);
    let mut docs = src.documents().to_vec();
    docs.push(Arc::new(
        Document::capture(
            src.workspace().clone(),
            "api/invalid.js".into(),
            &[255],
            vec![],
            src.file_by_path("api/recovery.js")
                .unwrap()
                .classification()
                .clone(),
        )
        .unwrap(),
    ));
    let snapshot = Snapshot::new(src.workspace().clone(), docs, src.policy().clone()).unwrap();
    let result = find(&snapshot, "ui", "api", "service", "SETTING").unwrap();
    assert_eq!(
        (
            result.client.scanned,
            result.client.skipped,
            result.client.bytes
        ),
        (16, 1, 4 * 1024 * 1024)
    );
    assert_eq!(
        (
            result.server.scanned,
            result.server.skipped,
            result.server.partial
        ),
        (1, 1, 1)
    );
}

#[test]
fn contract_qualification_and_method_limits_are_visible() {
    let schema = |package: usize| {
        format!(
            "syntax = \"proto3\"; package {}; service Sync {{ rpc Push (A) returns (B); }}",
            "p".repeat(package)
        )
    };
    let run = |proto: &str| {
        find(
            &snapshot(&[
                ("api.proto", proto),
                (
                    "sender/a.py",
                    "channel = os.getenv('ADDR')\nclient = SyncStub(channel)\nclient.Push(msg)",
                ),
                (
                    "receiver/a.py",
                    "class Endpoint(SyncServicer):\n    def Push(self): pass",
                ),
                (
                    "receiver/server.cpp",
                    "class SyncServer { public: void Push() {} };",
                ),
            ]),
            "sender",
            "receiver",
            "sync",
            "ADDR",
        )
        .unwrap()
    };
    let included = run(&schema(255));
    assert!(!included.limited);
    assert_eq!(included.matches.len(), 2);
    let excluded = run(&schema(256));
    assert!(excluded.limited && excluded.matches.is_empty());
    assert!(
        run("service Sync { rpc Push (A) returns (); }")
            .matches
            .is_empty()
    );
    assert!(
        run(&format!(
            "service Sync {{ rpc P{}ush (A) returns (B); }}",
            "_".repeat(253)
        ))
        .matches
        .is_empty()
    );
}

#[test]
fn only_bounded_literal_urls_with_valid_authorities_count() {
    let address = |len: usize| {
        format!(
            "fetch('http://peer/check?q={}');",
            "a".repeat(len - "'http://peer/check?q='".len())
        )
    };
    let text = format!(
        "{}\n{}\nfetch('http://unrelated:80/check');\nfetch('http://peer:+77/check');\nfetch('http://peer:65536/check');",
        address(2048),
        address(2049)
    );
    let src = snapshot(&[
        ("from/client.js", &text),
        ("to/app.js", "app.get('/check', run)"),
    ]);
    let result = find(&src, "from", "to", "peer", "URL").unwrap();
    assert_eq!(result.matches.len(), 1);
    assert_eq!(result.matches[0].client.line, 1);
}

#[test]
fn limits_are_reported_even_when_the_other_side_is_empty() {
    let many = "fetch('http://db/item');\n".repeat(514);
    let src = snapshot(&[("web/send.js", &many)]);
    let result = find(&src, "web", "other", "db", "ADDR").unwrap();
    assert!(result.matches.is_empty());
    assert!(result.limited);
    let many = "app.get('/item',handler);\n".repeat(514);
    let src = snapshot(&[("server/app.js", &many)]);
    assert!(find(&src, "other", "server", "db", "ADDR").unwrap().limited);
}

#[test]
fn default_build_context_is_the_project_directory_only_when_omitted() {
    let src = snapshot(&[("deploy/api/main.go", ""), ("deploy/worker/src/app.py", "")]);
    let map = configured_in(
        r#"services:
  implicit: {build: {dockerfile: api/Dockerfile}}
  explicit: {build: {context: ., dockerfile: api/Dockerfile}}
  missing: {build: {context: "${NO_VALUE}", dockerfile: api/Dockerfile}}
  unsupported: {build: {context: [bad], dockerfile: api/Dockerfile}}
  worker: {build: ./worker}
"#,
        Some("services: {worker: {build: {dockerfile: src/Dockerfile}}}"),
        "",
        Some((&src, "deploy/compose.yaml")),
    )
    .unwrap();
    assert_eq!(map.source_roots["implicit"], "deploy/api");
    assert_eq!(map.source_roots["explicit"], "deploy/api");
    assert_eq!(map.source_roots["worker"], "deploy/worker/src");
    assert_eq!(map.source_roots.len(), 3);
}

#[test]
fn grpc_recognizes_qualified_stub_factories_and_service_bases() {
    let src = snapshot(&[
        (
            "shared/rpc.proto",
            "package helloworld; service Greeter { rpc SayHello (Request) returns (Reply); }",
        ),
        (
            "client/main.cpp",
            r#"void send(){
  auto channel = connect(getenv("HOST"));
  auto stub = helloworld::Greeter::NewStub(channel);
  stub->SayHello(ctx, request, reply);
}"#,
        ),
        (
            "client/main.rb",
            r#"stub = Hello::Greeter::Stub.new(ENV["HOST"])
stub.say_hello(request)"#,
        ),
        (
            "client/unrelated.cpp",
            r#"void send(){auto s = Greeter::Other::NewStub(getenv("HOST")); s->SayHello(req);}"#,
        ),
        (
            "client/unrelated.rb",
            r#"s = Other::Stub.new(ENV['HOST'])
s.say_hello(request) # Greeter::Stub"#,
        ),
        (
            "server/main.cpp",
            "class Implementation final : public helloworld::Greeter::Service { public: Status SayHello(Request req) override {return ok;} };",
        ),
        (
            "server/other.cpp",
            "class Other final : public helloworld::Other::Service { public: Status SayHello(Request req) override {return ok;} };",
        ),
    ]);
    let hits = find(&src, "client", "server", "greeter", "HOST")
        .unwrap()
        .matches;
    assert_eq!(
        hits.iter()
            .map(|m| (
                m.client.path.as_str(),
                m.client.line,
                m.server.path.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            ("client/main.cpp", 4, "server/main.cpp"),
            ("client/main.rb", 2, "server/main.cpp")
        ]
    );
}

#[test]
fn http_matches_keep_the_nearest_preceding_setting_per_use() {
    let src = snapshot(&[
        (
            "client/calls.ts",
            r#"function first() {
  const base = process.env.API;
  fetch(base + '/first');
}
function second() {
  const base = process.env.API;
  fetch(base + '/second');
}
fetch(later + '/wrong'); const later = process.env.API;"#,
        ),
        (
            "server/routes.js",
            "app.get('/first', a); app.get('/second', b); app.get('/wrong', c);",
        ),
    ]);
    let hits = find(&src, "client", "server", "store", "API")
        .unwrap()
        .matches;
    assert_eq!(
        hits.iter()
            .map(|m| (m.client.line, m.binding.as_ref().unwrap().line))
            .collect::<Vec<_>>(),
        [(3, 2), (7, 6)]
    );
}

#[test]
fn http_requires_a_complete_literal_route_after_the_setting() {
    let src = snapshot(&[
        (
            "client/run.js",
            r#"const base = process.env.API;
fetch(base + '/v1' + '/items');
fetch(base + userId + '/items');
fetch((base + userId) + '/items');
fetch('http://store/v2' + '/items');
fetch(base + ('/v3' + '/items'));
fetch(base - '/items');"#,
        ),
        (
            "server/routes.rb",
            "get '/items' do\nend\nget '/v1/items' do\nend\nget '/v2/items' do\nend\nget '/v3/items' do\nend",
        ),
    ]);
    let hits = find(&src, "client", "server", "store", "API")
        .unwrap()
        .matches;
    assert_eq!(
        hits.iter()
            .map(|m| (m.operation.as_str(), m.client.line))
            .collect::<Vec<_>>(),
        [
            ("GET /v1/items", 2),
            ("GET /v2/items", 5),
            ("GET /v3/items", 6)
        ]
    );
}

#[test]
fn fetch_defaults_to_get_only_for_options_without_a_possible_method_override() {
    let src = snapshot(&[
        (
            "client/run.js",
            r#"fetch('http://shop/items', {headers: {Accept:'application/json'}});
fetch('http://shop/items', {});
fetch('http://shop/items', {headers});
fetch('http://shop/items', {method});
fetch('http://shop/items', {...options});
fetch('http://shop/items', {[key]: 'POST'});
fetch('http://shop/items', {method: which});
fetch('http://shop/items', {method:'GET',...options});
fetch('http://shop/items', {method:'POST'});
fetch('http://shop/items', opts);
fetch('http://shop/items', {"headers":{}});
fetch('http://shop/items', {__proto__: custom});
fetch('http://shop/items', {"meth\u006fd":"POST"});"#,
        ),
        ("server/api.py", "@api.get('/items')\ndef items(): pass"),
    ]);
    assert_eq!(
        find(&src, "client", "server", "shop", "SHOP")
            .unwrap()
            .matches
            .iter()
            .map(|m| m.client.line)
            .collect::<Vec<_>>(),
        [1, 2, 3, 11]
    );
}

#[test]
fn generated_paths_are_free_but_content_inspection_consumes_a_read() {
    let paths: Vec<_> = (0..200).map(|n| format!("web/{n:03}.pb.go")).collect();
    let mut files: Vec<_> = paths
        .iter()
        .map(|s| (s.as_str(), "package generated"))
        .collect();
    files.push(("web/z.js", "fetch('http://db/x')"));
    let result = find(&snapshot(&files), "web", "server", "db", "URL").unwrap();
    assert_eq!(result.client.generated, 200);
    assert_eq!(result.client.skipped, 200);
    assert_eq!(result.client.scanned, 1);
    assert_eq!(result.client.bytes, "fetch('http://db/x')".len());

    let paths: Vec<_> = (0..200).map(|n| format!("src/{n:03}.go")).collect();
    let banner = "// Code generated by protoc. DO NOT EDIT.";
    let mut files: Vec<_> = paths.iter().map(|s| (s.as_str(), banner)).collect();
    files.push(("src/z.go", "package app"));
    let result = find(&snapshot(&files), "src", "server", "db", "URL").unwrap();
    assert_eq!(result.client.bytes, 128 * banner.len());
    assert_eq!(result.client.generated, 128);
    assert_eq!(result.client.skipped, 201);
    assert_eq!(result.client.scanned, 0);
}

#[path = "service_operations/relationships.rs"]
mod relationships;
