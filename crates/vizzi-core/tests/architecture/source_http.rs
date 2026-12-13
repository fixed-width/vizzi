use super::*;
use serde_json::{Value, json};
use vizzi_core::architecture::paging;

fn open(files: &[(&str, &str)]) -> Value {
    let s = capture_sources(files);
    serde_json::to_value(
        paging::open(&s, architecture::providers(), Query::default(), false).unwrap(),
    )
    .unwrap()
}

fn capture_sources(files: &[(&str, &str)]) -> Snapshot {
    let workspace = WorkspaceId::derive(&[b"http discovery"]);
    let languages = vizzi_core::analysis::Languages::builtin().unwrap();
    let policy = SourcePolicy::new(
        PolicyConfig::default(),
        languages.names().map(str::to_owned),
    )
    .unwrap();
    let docs = files
        .iter()
        .map(|&(path, text)| {
            let classification = policy.classify(path).unwrap().unwrap();
            let analyses = classification
                .assigned_language()
                .filter(|_| !text.is_empty() && text.len() < 256 * 1024)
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
    Snapshot::new(workspace, docs, policy.id().clone()).unwrap()
}

#[test]
fn only_connected_roots_are_published_with_both_versioned_sites() {
    let v = open(&[
        (
            "services/web/src/index.ts",
            "const api='http://shop:8000';\nfunction load(){ fetch(api+'/items/4?token=private'); fetch(api+'/items/5'); }",
        ),
        (
            "services/shop/src/main.py",
            "@app.get('/items/{id}')\ndef show(id): pass",
        ),
        ("services/unused/__main__.py", "print(1)"),
        ("examples/shop/index.js", "router.get('/items/:id', show)"),
        (
            "services/tests/runner.js",
            "fetch('http://shop:8000/items/1')",
        ),
    ]);
    assert_eq!(v["provider"], "source");
    assert!(
        v["providers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["id"] != "programs")
    );
    let g = &v["map"];
    assert_eq!(g["nodes"].as_object().unwrap().len(), 2, "{v}");
    assert_eq!(g["nodes"]["services/web"]["root"], "services/web");
    assert_eq!(g["nodes"]["services/shop"]["label"], "shop");
    let links = g["links"].as_array().unwrap();
    assert_eq!(links.len(), 2);
    let l = &links[0];
    assert_eq!(l["from"], "services/web");
    assert_eq!(l["to"], "services/shop");
    assert_eq!(l["label"], "GET /items/{id}");
    assert_eq!(l["source"]["line"], 2);
    assert_eq!(l["target"]["path"], "services/shop/src/main.py");
    assert_eq!(l["target"]["line"], 1);
    assert_ne!(
        l["operation"]["client"]["column"],
        links[1]["operation"]["client"]["column"]
    );
    assert!(l["lookup"].is_null());
    assert!(!v.to_string().contains("private"));
}

#[test]
fn loopback_requires_a_unique_matching_listener_and_the_mounted_route() {
    let client = (
        "cli/run.py",
        "requests.get('http://127.0.0.1:7100/v1/list')",
    );
    let server = (
        "backend/start.js",
        "app.use('/v1', router);\napp.listen(7100);\nrouter.get('/list', list)",
    );
    let v = open(&[client, server]);
    assert_eq!(v["map"]["links"][0]["to"], "backend", "{v}");
    let evidence = v["map"]["links"][0]["evidence"].as_array().unwrap();
    assert!(evidence.iter().any(|e| e["site"]["line"] == 2));
    assert!(evidence.iter().any(|e| e["site"]["line"] == 1));
    let conflict = open(&[
        client,
        server,
        ("second/api.js", "a.listen(7100); a.get('/v1/list', run);"),
    ]);
    assert_eq!(conflict["map"]["links"], json!([]));
    assert!(conflict["map"]["unresolved"].as_u64().unwrap() > 0);
}

#[test]
fn never_join_by_path_alone_across_environments_or_inside_one_application() {
    for (caller, url, receiver) in [
        ("web/client.js", "http://outside/items", "shop/api.js"),
        ("web/client.js", "http://shop:99/items", "shop/api.js"),
        ("web/client.js", "http://shop/missing", "shop/api.js"),
        ("web/client.js", "http://shop.example/items", "shop/api.js"),
        ("web/client.js", "http://localhost/items", "shop/api.js"),
        ("shop/client.js", "http://shop/items", "shop/api.js"),
        (
            "dev/front/client.js",
            "http://shop/items",
            "prod/shop/api.js",
        ),
        (
            "examples/web/app.js",
            "http://shop/items",
            "examples/shop/api.js",
        ),
        ("tests/client.js", "http://shop/items", "shop/api.js"),
        ("web/client.js", "http://shop/items", "shop/example.test.js"),
    ] {
        let v = open(&[
            (caller, &format!("fetch('{url}')")),
            (receiver, "app.listen(80); app.get('/items',run)"),
        ]);
        assert!(
            v["map"].is_null() || v["map"]["nodes"] == json!({}),
            "{caller} {url} {receiver} {v}"
        );
    }
    let v = open(&[
        (
            "web/client.js",
            "// fetch('http://shop/items')\nconst s=\"fetch('http://shop/items')\"; fetch('http://shop/items',{method:'POST'}); fetch('http://shop/'+id+'/items')",
        ),
        ("shop/api.py", "@api.get('/items')\ndef load(): pass"),
    ]);
    assert_eq!(v["map"]["links"], json!([]));
}

#[test]
fn source_matching_uses_the_shared_http_syntax_across_analyzers() {
    for (ext, client) in [
        ("c", "void load(){http_get(\"http://shop/list\");}"),
        ("cpp", "void load(){client.Get(\"http://shop/list\");}"),
        (
            "cs",
            "class C {void Load(){ http.GetAsync(\"http://shop/list\"); }}",
        ),
        (
            "java",
            "class C {void load(){ client.get(\"http://shop/list\"); }}",
        ),
        (
            "go",
            "package main\nfunc main(){ http.Get(\"http://shop/list\") }",
        ),
        ("rs", "fn main(){ client.get(\"http://shop/list\"); }"),
        ("py", "requests.get('http://shop/list')"),
        ("rb", "http.get('http://shop/list')"),
        ("js", "fetch('http://shop/list')"),
        ("ts", "fetch('http://shop/list')"),
        ("tsx", "const run = ()=>fetch('http://shop/list')"),
    ] {
        let v = open(&[
            (&format!("web/app.{ext}"), client),
            (
                "shop/main.rs",
                "fn main(){ router.route(\"/list\", get(list)); }",
            ),
        ]);
        assert_eq!(v["map"]["links"][0]["label"], "GET /list", "{ext} {v}");
    }
}

#[test]
fn automatic_opening_prefers_connections_without_combining_or_overriding_explicit_scopes() {
    let s = capture_sources(&[
        ("compose.yaml", "services: {tool: {}}"),
        ("web/index.js", "fetch('http://shop/list')"),
        ("shop/api.rb", "get '/list' do\nend"),
    ]);
    let read = |provider| {
        serde_json::to_value(
            paging::open(
                &s,
                architecture::providers(),
                Query {
                    provider,
                    ..Default::default()
                },
                false,
            )
            .unwrap(),
        )
        .unwrap()
    };
    assert_eq!(read(None)["provider"], "source");
    assert_eq!(
        read(Some("compose"))["map"]["nodes"]["tool"]["label"],
        "tool"
    );
    let v = open(&[
        (
            "compose.yaml",
            "services: {web: {depends_on: [shop]}, shop: {}}",
        ),
        ("web/index.js", "fetch('http://shop/list')"),
        ("shop/api.rb", "get '/list' do\nend"),
    ]);
    assert_eq!(v["provider"], "compose");
    assert_eq!(v["map"]["links"].as_array().unwrap().len(), 1);
}

#[test]
fn source_scan_ignores_dictionary_access_tests_and_scoped_local_calls() {
    for (client, server) in [
        ("cache.fetch('http://shop/items')", "app.get('/items',run)"),
        (
            "fetch('http://shop/items')",
            "values.get('/items',fallback)",
        ),
        ("fetch('http://shop/items')", "axios.get('/items',options)"),
        (
            "function send(){const addr='http://shop/items'; {const addr=other;fetch(addr)}}",
            "app.get('/items',run)",
        ),
    ] {
        let view = open(&[("web/main.js", client), ("shop/index.js", server)]);
        assert_eq!(view["map"]["links"], json!([]), "{client} {server}");
    }
    let v = open(&[
        (
            "web/ShopTest.java",
            "class ShopTest {void test(){client.get(\"http://shop/items\");}}",
        ),
        ("web/Tests/run.py", "requests.get('http://shop/items')"),
        ("shop/api.js", "app.get('/items',run)"),
        ("web/lib.js", "export const x=0;"),
    ]);
    assert_eq!(v["map"]["links"], json!([]));
}

#[test]
fn duplicate_folder_names_are_qualified_and_only_join_siblings() {
    let v = open(&[
        ("dev/web/app.js", "fetch('http://catalog/items')"),
        ("prod/web/app.js", "fetch('http://catalog/items')"),
        (
            "dev/catalog/routes.py",
            "@app.get('/items')\ndef items():pass",
        ),
        (
            "prod/catalog/routes.py",
            "@app.get('/items')\ndef items():pass",
        ),
    ]);
    let nodes = &v["map"]["nodes"];
    assert_eq!(nodes["dev/web"]["context"], "dev");
    assert_eq!(nodes["prod/web"]["context"], "prod");
    assert_eq!(nodes["dev/catalog"]["kind"], "HTTP handler");
    assert_eq!(nodes["dev/web"]["kind"], "HTTP caller");
    assert_eq!(v["map"]["links"].as_array().unwrap().len(), 2);
    for link in v["map"]["links"].as_array().unwrap() {
        assert_eq!(
            link["from"].as_str().unwrap().split('/').next(),
            link["to"].as_str().unwrap().split('/').next()
        );
    }
}

#[test]
fn a_ten_service_chain_needs_no_deployment_and_has_no_tooling_participants() {
    let files = (0..10)
        .map(|n| {
            let next = if n == 9 {
                "return 1".into()
            } else {
                format!("return fetch('http://svc{}/poll')", n + 1)
            };
            (
                format!("services/svc{n}/app.js"),
                format!("app.get('/poll',run); function run(){{{next}}}"),
            )
        })
        .collect::<Vec<_>>();
    let view = open(
        &files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect::<Vec<_>>(),
    );
    assert_eq!(view["map"]["nodes"].as_object().unwrap().len(), 10);
    assert_eq!(
        view["map"]["nodes"]["services/svc5"]["kind"],
        "HTTP caller and handler"
    );
    assert_eq!(view["map"]["links"].as_array().unwrap().len(), 9);
}

#[test]
fn skipped_source_files_are_reported_before_admission() {
    let large = " ".repeat(256 * 1024 + 1);
    let v = open(&[
        ("a/request.js", "fetch('http://b/items')"),
        ("b/api.js", "app.get('/items',run)"),
        ("c/large.js", &large),
    ]);
    assert_eq!(v["coverage"]["http_limit"]["count"], 1);
    assert_eq!(v["map"]["links"].as_array().unwrap().len(), 1);
}

#[test]
fn root_level_source_directories_and_nested_service_boundaries_do_not_collapse() {
    let root = open(&[
        ("src/app.py", "requests.get('http://shop/list')"),
        ("shop/server.py", "@app.get('/list')\ndef run():pass"),
    ]);
    assert_eq!(root["map"]["links"][0]["from"], "src");
    let nested = open(&[
        ("services/ui/views/index.js", "fetch('http://shop/list')"),
        ("services/shop/routes/v1.js", "router.get('/list', show)"),
    ]);
    assert_eq!(nested["map"]["links"][0]["to"], "services/shop");
    let internal = open(&[
        ("product/main.go", "package main\nfunc main(){}"),
        ("product/ui/load.js", "fetch('http://shop/list')"),
        ("product/shop/api.py", "@app.get('/list')\ndef run():pass"),
    ]);
    assert_eq!(internal["map"]["links"], json!([]));
}

#[test]
fn a_loopback_match_needs_explicit_equal_ports_on_both_ends() {
    for (request, handler) in [
        ("http://localhost/list", "app.get('/list', run)"),
        ("http://localhost:7100/list", "app.get('/list', run)"),
        (
            "http://localhost:7100/list",
            "app.get('/list', run); app.listen(7200)",
        ),
    ] {
        let v = open(&[
            ("web/index.js", &format!("fetch('{request}')")),
            ("shop/api.js", handler),
        ]);
        assert_eq!(v["map"]["links"], json!([]));
        assert_eq!(v["map"]["unresolved"], 1);
    }
}

#[test]
fn automatic_opening_can_find_a_connected_scope_after_a_disconnected_default() {
    let s = capture_sources(&[
        ("compose.yaml", "services: {alone: {}}"),
        (
            "ops/compose.yml",
            "services: {api: {depends_on: [db]}, db: {}}",
        ),
    ]);
    let available = architecture::providers();
    let view = architecture::discover(&s, available, Query::default()).unwrap();
    assert_eq!(view.selected.unwrap().label, "ops/compose.yml");
    let chosen = architecture::discover(
        &s,
        available,
        Query {
            provider: Some("compose"),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(chosen.selected.unwrap().label, "compose.yaml");
}

#[test]
fn partial_source_is_counted_once_when_both_client_and_handler_are_present() {
    let v = open(&[
        (
            "web/client.js",
            "fetch('http://shop/list'); app.get('/show', run);\nfunction broken(",
        ),
        ("shop/api.js", "app.get('/list', run)"),
    ]);
    assert_eq!(v["coverage"]["http_syntax"]["count"], 1);
}

#[test]
fn named_destinations_respect_the_protocol_port_when_the_url_has_no_explicit_port() {
    for (scheme, port, want) in [
        ("http", 80, 1),
        ("https", 443, 1),
        ("http", 8000, 0),
        ("https", 80, 0),
    ] {
        let v = open(&[
            ("web/client.ts", &format!("fetch('{scheme}://shop/orders')")),
            (
                "shop/server.js",
                &format!("app.listen({port}); app.get('/orders',list);"),
            ),
        ]);
        assert_eq!(v["map"]["links"].as_array().unwrap().len(), want);
    }
}

#[test]
fn same_service_listener_cannot_be_mistaken_for_a_different_loopback_destination() {
    let v = open(&[
        (
            "ui/start.js",
            "app.get('/ping',local); app.listen(7777); fetch('http://localhost:7777/ping')",
        ),
        (
            "api/main.js",
            "server.get('/ping',ping); server.listen(7777)",
        ),
    ]);
    assert_eq!(v["map"]["links"], json!([]));
}

#[test]
fn self_references_and_sibling_names_in_separate_launch_profiles_remain_separate() {
    let v = open(&[
        ("a/compose.yaml", "services: {only: {depends_on: [only]}}"),
        (
            "b/compose.yaml",
            "services: {web: {depends_on: [api]},api: {}}",
        ),
    ]);
    assert_eq!(v["selected"]["label"], "b/compose.yaml");
    assert_eq!(v["map"]["nodes"].as_object().unwrap().len(), 2);
}

#[test]
fn high_signal_syntax_gets_a_turn_when_unrelated_sources_exhaust_the_file_allowance() {
    let paths = (0..1024)
        .map(|n| format!("base/{n}.js"))
        .collect::<Vec<_>>();
    let mut inputs = paths.iter().map(|p| (p.as_str(), "")).collect::<Vec<_>>();
    inputs.push(("services/web/app.js", "fetch('http://stock/ready')"));
    inputs.push(("services/stock/router.js", "app.get('/ready',check)"));
    let v = open(&inputs);
    assert_eq!(v["map"]["links"][0]["label"], "GET /ready");
    assert_eq!(v["coverage"]["http_limit"]["count"], 2);
    assert_eq!(v["map"]["omissions"], 2);
}

#[test]
fn header_eligibility_agrees_with_adaptive_maps_across_providers_and_paged_scopes() {
    let mut large = String::from("services:\n  api: {depends_on: [db]}\n  db: {}\n");
    for i in 0..512 {
        large.push_str(&format!("  unused{i}: {{}}\n"));
    }
    let cases = vec![
        (
            false,
            vec![
                ("main.rs", "fn main(){}"),
                ("examples/sample.rs", "fn main(){}"),
            ],
        ),
        (
            false,
            vec![(
                "compose.yaml",
                "services: {app: {depends_on: [app]}, other: {}}",
            )],
        ),
        (
            false,
            vec![(
                "compose.yaml",
                "services: {app: {environment: [URL]}, other: {}}",
            )],
        ),
        (
            false,
            vec![(
                "k8s/pod.yaml",
                "apiVersion: v1\nkind: Pod\nmetadata: {name: app}",
            )],
        ),
        (
            false,
            vec![(
                "catalog-info.yaml",
                "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata: {name: api}\nspec: {owner: missing}",
            )],
        ),
        (true, vec![("compose.yaml", large.as_str())]),
        (
            true,
            vec![
                ("compose.yaml", "services: {app: {}}"),
                (
                    "second/compose.yaml",
                    "services: {app: {depends_on: [db]}, db: {}}",
                ),
            ],
        ),
        (
            true,
            vec![(
                "k8s/app.yaml",
                "apiVersion: v1\nkind: Pod\nmetadata: {name: reader, labels: {app: task}}\n---\napiVersion: v1\nkind: Service\nmetadata: {name: public}\nspec: {selector: {app: task}}",
            )],
        ),
        (
            true,
            vec![(
                "catalog-info.yaml",
                "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata: {name: app}\nspec: {consumesApis: [backend]}\n---\napiVersion: backstage.io/v1alpha1\nkind: API\nmetadata: {name: backend}",
            )],
        ),
        (
            true,
            vec![
                ("compose.yaml", "services: {unrelated: {}}"),
                ("services/web/start.js", "fetch('http://api/items')"),
                (
                    "services/api/view.py",
                    "@app.get('/items')\ndef show():pass",
                ),
            ],
        ),
    ];
    for (expected, files) in cases {
        let snapshot = capture_sources(&files);
        assert_eq!(
            architecture::available(&snapshot).unwrap(),
            expected,
            "{}",
            files[0].0
        );
    }
}

#[test]
fn disconnected_compose_does_not_hide_a_kubernetes_system_from_the_header() {
    let s = capture_sources(&[
        ("compose.yaml", "services: {local: {}}"),
        (
            "k8s/app.yaml",
            "apiVersion: v1\nkind: Pod\nmetadata: {name: reader, labels: {app: task}}\n---\napiVersion: v1\nkind: Service\nmetadata: {name: public}\nspec: {selector: {app: task}}",
        ),
    ]);
    assert!(architecture::available(&s).unwrap());
    let view = architecture::discover(&s, architecture::providers(), Default::default()).unwrap();
    assert_eq!(view.provider, "kubernetes");
    assert_eq!(view.map.unwrap().links.len(), 1);
}

const ITEMS: (&str, &str) = ("web/index.js", "fetch('http://shop/items')");
const SHOP: (&str, &str) = ("shop/api.js", "app.get('/items', run)");

#[test]
fn client_factories_and_options_are_insufficient_for_registration() {
    for (path, code) in [
        (
            "shop/api.js",
            "const api=axios.create({baseURL:'http://upstream'}); api.get('/items',{timeout:200})",
        ),
        (
            "shop/api.ts",
            "const client=axios.create(); const api=client; api.get('/items',opts)",
        ),
        (
            "shop/api.js",
            "app.listen(80); app.get('/items', {timeout:200})",
        ),
        (
            "shop/api.py",
            "api=requests.Session()\napi.get('/items', opts)",
        ),
        ("shop/api.py", "api.get('/items', timeout=200)"),
        (
            "shop/api.js",
            "const options = {timeout:100}; api.get('/items',options)",
        ),
    ] {
        assert_eq!(
            open(&[ITEMS, (path, code)])["map"]["links"],
            json!([]),
            "{code}"
        );
    }
    let v = open(&[
        ITEMS,
        (
            "shop/api.js",
            "const api=axios.create(); function register(api){ api.get('/items', {schema}, run) }",
        ),
    ]);
    assert_eq!(v["map"]["links"][0]["to"], "shop");
}

#[test]
fn nested_main_preserves_service_and_project_boundaries() {
    let java = "class App { public static void main(String[] args){} @GetMapping(\"/items\") public int items(){ return 1; } }";
    for (prefix, manifest, path, server) in [
        (
            "services",
            Some("pom.xml"),
            "src/main/java/org/shop/App.java",
            java,
        ),
        ("services", None, "src/main/java/org/shop/App.java", java),
        (
            "repo",
            Some("pyproject.toml"),
            "src/shopapp/__main__.py",
            "@app.get('/items')\ndef items(): pass",
        ),
    ] {
        let client = format!("{prefix}/web/start.js");
        let service = format!("{prefix}/shop");
        let source = format!("{service}/{path}");
        let mut files = vec![(client.as_str(), ITEMS.1), (source.as_str(), server)];
        let project;
        if let Some(name) = manifest {
            project = format!("{service}/{name}");
            files.push((&project, ""));
        }
        let v = open(&files);
        assert_eq!(v["map"]["links"][0]["to"], service, "{path} {manifest:?}");
    }
}

#[test]
fn ruby_interpolations_cannot_become_url_fragments() {
    let server = ("shop/api.js", "app.get('/', run)");
    for code in [
        "http.get(\"http://shop#{env}/items\")",
        "url=\"http://shop#{env}/items\"\nhttp.get(url)",
    ] {
        assert_eq!(
            open(&[("web/load.rb", code), server])["map"]["links"],
            json!([]),
            "{code}"
        );
    }
    assert_eq!(
        open(&[("web/load.rb", "http.get(\"http://shop/#items\")"), server])["map"]["links"][0]["to"],
        "shop"
    );
}

#[test]
fn compound_writes_invalidate_literal_urls() {
    for (ext, code) in [
        ("ts", "let url='http://shop/items'; url+='/42'; fetch(url)"),
        ("js", "let url='http://shop/items'; url+='/42'; fetch(url)"),
        ("tsx", "let url='http://shop/items'; url+='/42'; fetch(url)"),
        (
            "c",
            "void run(){char* url=\"http://shop/items\"; url+=\"/42\";http_get(url);}",
        ),
        (
            "cpp",
            "void run(){auto url=\"http://shop/items\"; url+=\"/42\";client.Get(url);}",
        ),
        (
            "cs",
            "class Web { void Run(){var url=\"http://shop/items\"; url+=\"/42\"; http.GetAsync(url);}}",
        ),
        (
            "py",
            "url='http://shop/items'\nurl += '/42'\nrequests.get(url)",
        ),
        ("rb", "url='http://shop/items'\nurl += '/42'\nhttp.get(url)"),
        (
            "rs",
            "fn run(){ let mut url = \"http://shop/items\"; url += \"/42\"; client.get(url); }",
        ),
        (
            "go",
            "package web\nfunc run(){ url:=\"http://shop/items\"; url += \"/42\"; http.Get(url) }",
        ),
        (
            "java",
            "class Web {void run(){String url=\"http://shop/items\"; url+=\"/42\"; client.get(url);}}",
        ),
    ] {
        let path = format!("web/run.{ext}");
        let v = open(&[(&path, code), SHOP]);
        assert_eq!(v["map"]["links"], json!([]), "{ext}");
        let append = code.replace("/42", "http://shop/items");
        assert_eq!(
            open(&[(&path, &append), SHOP])["map"]["links"],
            json!([]),
            "{ext} appended address"
        );
        let overwrite = append.replace("+=", "=");
        assert_eq!(
            open(&[(&path, &overwrite), SHOP])["map"]["links"][0]["to"],
            "shop",
            "{ext} ordinary assignment"
        );
    }
}

#[test]
fn nested_route_mounts_require_every_prefix_and_the_outer_listener() {
    let server = (
        "shop/app.js",
        "app.use('/v2', router);\nrouter.use('/items',inner);\ninner.get('/4',run);\napp.listen(8000)",
    );
    for url in ["http://shop:8000/items/4", "http://shop:9000/v2/items/4"] {
        assert_eq!(
            open(&[("web/start.js", &format!("fetch('{url}')")), server])["map"]["links"],
            json!([]),
            "{url}"
        );
    }
    let client = ("web/start.js", "fetch('http://shop:8000/v2/items/4')");
    let v = open(&[client, server]);
    let link = &v["map"]["links"][0];
    assert_eq!(link["label"], "GET /v2/items/4");
    for line in [1, 2, 4] {
        assert!(
            link["evidence"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["site"]["line"] == line)
        );
    }
    let cycle = open(&[
        client,
        (
            "shop/app.js",
            "app.use('/v2', router);router.use('/items',app);app.get('/4',run);",
        ),
    ]);
    assert_eq!(cycle["map"]["links"], json!([]));
    assert_eq!(cycle["coverage"]["http_dynamic_prefix"]["count"], 1);
    let dynamic = open(&[
        client,
        (
            "shop/app.js",
            "app.use(prefix, router); router.use('/items',inner); inner.get('/4',run);",
        ),
    ]);
    assert_eq!(dynamic["map"]["links"], json!([]));
    assert_eq!(dynamic["coverage"]["http_dynamic_prefix"]["count"], 1);
}

#[test]
fn competing_loopback_ports_still_prevent_unique_matches() {
    let server = ("shop/app.js", "app.get('/items',run);app.listen(8000)");
    let read = |port| {
        open(&[
            (
                "web/start.js",
                &format!(
                    "app.get('/items',local);app.listen({port});app.listen(9000);fetch('http://localhost:8000/items')"
                ),
            ),
            server,
        ])
    };
    let v = read(8000);
    assert_eq!(v["map"]["links"], json!([]));
    assert_eq!(v["coverage"]["ambiguous_receiver"]["count"], 1);
    assert_eq!(read(8100)["map"]["links"][0]["to"], "shop");
    let single = open(&[
        ITEMS,
        (
            "shop/app.js",
            "app.get('/items',run);app.listen(80);app.listen(9000)",
        ),
    ]);
    assert_eq!(single["map"]["links"], json!([]));
    assert_eq!(single["coverage"]["http_ambiguous_port"]["count"], 1);
    assert_eq!(single["map"]["unresolved"], 1);
    let repeated = open(&[
        (
            "web/start.js",
            "fetch('http://shop/items');fetch('http://shop/items')",
        ),
        (
            "shop/app.js",
            "app.get('/items',run);app.listen(80);app.listen(9000)",
        ),
    ]);
    assert_eq!(repeated["map"]["unresolved"], 2);
    assert_eq!(repeated["coverage"]["http_ambiguous_port"]["count"], 1);
    assert_eq!(repeated["map"]["omissions"], 3);
}

#[test]
fn truncated_routing_tables_cannot_suggest_compatible_handlers() {
    let mut code = (0..512)
        .map(|i| format!("m{i}.listen(1000);\n"))
        .collect::<String>();
    let read = |s: &str| open(&[ITEMS, ("shop/api.js", s)]);
    code.push_str("app.get('/items',run);");
    let full = read(&code);
    assert_eq!(full["map"]["links"][0]["to"], "shop");
    assert!(full["coverage"]["http_limit"].is_null());
    code.push_str("app.listen(8080);");
    let truncated = read(&code);
    assert_eq!(truncated["map"]["links"], json!([]));
    assert_eq!(truncated["coverage"]["http_limit"]["count"], 1);
}

#[test]
fn unsupported_route_and_mount_sites_are_visible_in_coverage() {
    let v = open(&[
        ITEMS,
        (
            "shop/api.js",
            "app.get('/items',run);\napp.post('/update/'+version,write);\napp.use(prefix,router);\nrouter.get('/other',run);",
        ),
    ]);
    assert_eq!(v["map"]["links"].as_array().unwrap().len(), 1);
    assert_eq!(
        v["coverage"]["http_dynamic_route"]["locations"][0]["line"],
        2
    );
    assert_eq!(
        v["coverage"]["http_dynamic_prefix"]["locations"][0]["line"],
        3
    );
}

#[test]
fn mount_traversal_has_a_reported_depth_limit() {
    let search = |depth| {
        let mut mounts = (0..depth)
            .map(|i| format!("r{i}.use('/x',r{});", i + 1))
            .collect::<String>();
        mounts.push_str(&format!("r{depth}.get('/items',run);"));
        open(&[
            (
                "web/client.js",
                &format!("fetch('http://shop{}/items')", "/x".repeat(depth)),
            ),
            ("shop/main.js", &mounts),
        ])
    };
    assert_eq!(search(16)["map"]["links"][0]["to"], "shop");
    let limited = search(17);
    assert_eq!(limited["map"]["links"], json!([]));
    assert_eq!(limited["coverage"]["http_limit"]["count"], 1);
}
