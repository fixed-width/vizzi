use super::*;
use serde_json::{Value, json};

fn projection(files: &[(&str, &str)], provider: &str) -> Value {
    let snapshot = capture(files);
    let view = architecture::discover(
        &snapshot,
        architecture::providers(),
        Query {
            provider: Some(provider),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(view.error.is_none(), "{:?}", view.error);
    serde_json::to_value(view).unwrap()
}

fn targets(files: &[(&str, &str)], include_support: bool) -> Value {
    let snapshot = capture(files);
    let query = serde_json::from_value(json!({"kind":"targets","include_support":include_support}))
        .unwrap();
    serde_json::to_value(architecture::implementation::select(&snapshot, &query).unwrap()).unwrap()
}

#[test]
fn explicit_targets_and_test_utilities_do_not_invent_deployments() {
    let files = [
        (
            "crate/Cargo.toml",
            "[package]\nname='shared'\n[[bin]]\nname='run'\npath='src/start.rs'",
        ),
        ("crate/src/start.rs", "fn run() {}"),
        ("crate/src/lib.rs", "fn shared() {}"),
        (
            "tools/package.json",
            r#"{"bin":{"check":"./check.js","missing":"missing.js"}}"#,
        ),
        ("tools/check.js", "run()"),
        ("tests/__main__.py", "import shared"),
    ];
    let v = targets(&files, true);
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["evidence"][0]["site"]["path"], "crate/Cargo.toml");
    assert_eq!(items[1]["purpose"], "Test");
    assert_eq!(items[2]["target"], "Declared binary path");
    assert_eq!(v["target_omissions"], 1);
    let focused = targets(&files, false);
    assert_eq!(focused["matching"], 1);
    assert_eq!(focused["hidden_support"], 2);
}

#[test]
fn catalogue_keeps_namespaces_systems_owners_and_declared_api_use_separate() {
    let v = projection(
        &[
            (
                "catalog-info.yaml",
                r#"apiVersion: backstage.io/v1alpha1
kind: System
metadata: {name: money, namespace: east}
spec: {owner: group:east/team}
---
apiVersion: backstage.io/v1alpha1
kind: Group
metadata: {name: team, namespace: east}
---
apiVersion: backstage.io/v1alpha1
kind: API
metadata: {name: Charge, namespace: east}
spec: {system: money, owner: team}
---
apiVersion: backstage.io/v1alpha1
kind: Component
metadata: {name: app, namespace: east}
spec: {system: money, owner: team, consumesApis: [charge, west/charge], providesApis: [api:east/charge]}"#,
            ),
            (
                "other/catalog-info.yml",
                "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata: {name: app, namespace: west}",
            ),
            (
                "third/catalog-info.yaml",
                "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata: {name: loose, namespace: east}\nspec: {consumesApis: [dynamic]}",
            ),
        ],
        "backstage",
    );
    assert_eq!(v["grouping"], "System");
    let nodes = &v["map"]["nodes"];
    assert_eq!(nodes.as_object().unwrap().len(), 6);
    assert_eq!(nodes["system:east/money"]["context"], "east/money");
    assert_eq!(nodes["component:east/app"]["context"], "east/money");
    assert_eq!(nodes["component:west/app"]["label"], "west/app");
    let links = v["map"]["links"].as_array().unwrap();
    assert_eq!(links.len(), 7);
    for (kind, to) in [
        ("consumes", "api:east/charge"),
        ("provides", "api:east/charge"),
        ("owner", "group:east/team"),
        ("system", "system:east/money"),
    ] {
        assert!(
            links
                .iter()
                .any(|l| l["kind"] == kind && l["from"] == "component:east/app" && l["to"] == to)
        );
    }
    assert!(links.iter().all(|l| l["lookup"].is_null()));
    assert_eq!(v["map"]["unresolved"], 2);
}

#[test]
fn split_project_keeps_only_referenced_definitions_and_setting_origins() {
    let v = projection(
        &[
            (
                "compose.yaml",
                "services:\n  api:\n    extends: {file: parts/compose.yml, service: template}\n    environment: {B: 'http://new'}\n  new: {}\n  old: {}",
            ),
            (
                "parts/compose.yml",
                "services:\n  template:\n    extends: base\n    environment: {A: 'http://new'}\n  base:\n    environment:\n      B: http://old\n      C: http://old\n  unrelated: {depends_on: [old]}",
            ),
            ("compose.other.yaml", "services: {other: {}}"),
        ],
        "compose",
    );
    let g = &v["map"];
    assert_eq!(g["nodes"].as_object().unwrap().len(), 3);
    assert_eq!(g["omissions"], 0);
    let links = g["links"].as_array().unwrap();
    assert_eq!(links.len(), 3);
    let get = |name| links.iter().find(|l| l["label"] == name).unwrap();
    assert_eq!(get("C")["source"]["path"], "parts/compose.yml");
    assert_eq!(get("C")["source"]["line"], 8);
    assert_eq!(get("C")["evidence"][0]["site"]["line"], 3);
    assert_eq!(get("C")["evidence"][1]["site"]["path"], "parts/compose.yml");
    assert_eq!(get("B")["source"]["path"], "compose.yaml");
    assert_eq!(get("B")["to"], "new");
    assert!(
        get("B")["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["label"] == "Overridden setting" && item["site"]["line"] == 7)
    );
}

#[test]
fn broken_inheritance_is_diagnosed_without_adding_roles() {
    let v = projection(
        &[(
            "compose.yml",
            "services:\n  one: {extends: two}\n  two: {extends: one}\n  lost: {extends: {file: missing.yaml, service: template}}\n  outside: {extends: {file: ../compose.yml, service: other}}",
        )],
        "compose",
    );
    for (code, count) in [
        ("extends_cycle", 2),
        ("extends_missing", 1),
        ("extends_path", 1),
    ] {
        assert_eq!(v["coverage"][code]["count"], count, "{code}");
    }
    assert_eq!(v["map"]["omissions"], 4);
    assert_eq!(v["map"]["links"], json!([]));
}

#[test]
fn config_map_keys_resolve_locally_and_do_not_leak_secrets() {
    let pod = |ns| {
        format!(
            "apiVersion: v1\nkind: Pod\nmetadata: {{name: caller, namespace: {ns}}}\nspec:\n  containers:\n  - env:\n    - name: URL\n      valueFrom:\n        configMapKeyRef: {{name: config, key: endpoint}}\n    - {{name: LOST, valueFrom: {{configMapKeyRef: {{name: config, key: missing}}}}}}\n    - {{name: PRIVATE, valueFrom: {{secretKeyRef: {{name: vault, key: token}}}}}}"
        )
    };
    let settings = |ns, name| {
        format!(
            "apiVersion: v1\nkind: ConfigMap\nmetadata: {{name: config, namespace: {ns}}}\ndata:\n  endpoint: http://{name}:8000/secretpath\n---\napiVersion: v1\nkind: Service\nmetadata: {{name: {name}, namespace: {ns}}}"
        )
    };
    let v = projection(
        &[
            ("k8s/a.yaml", &pod("east")),
            ("k8s/b.yaml", &pod("west")),
            ("k8s/east.yaml", &settings("east", "db")),
            ("k8s/west.yaml", &settings("west", "other")),
        ],
        "kubernetes",
    );
    let g = &v["map"];
    assert_eq!(g["nodes"].as_object().unwrap().len(), 4);
    assert_eq!(g["links"].as_array().unwrap().len(), 2);
    assert_eq!(g["unresolved"], 4);
    assert_eq!(v["coverage"]["config_key"]["count"], 2);
    for (i, (ns, host)) in [("east", "db"), ("west", "other")].into_iter().enumerate() {
        let link = &g["links"][i];
        assert_eq!(link["to"], format!("{ns}/Service/{host}"));
        assert_eq!(link["lookup"]["setting"], "URL");
        assert_eq!(link["source"]["line"], 9);
        assert_eq!(link["evidence"][0]["site"]["line"], 5);
        assert_eq!(
            link["evidence"][0]["site"]["path"],
            format!("k8s/{ns}.yaml")
        );
    }
    for secret in ["vault", "token", "secretpath"] {
        assert!(!v.to_string().contains(secret));
    }
}

#[test]
fn config_map_imports_respect_prefixes_precedence_and_container_boundaries() {
    let v = projection(
        &[
            (
                "k8s/defs.yml",
                r#"apiVersion: v1
kind: ConfigMap
metadata: {name: base}
data: {API: 'db:90', SKIP: 'db:90'}
---
apiVersion: v1
kind: Service
metadata: {name: db}
---
apiVersion: v1
kind: Pod
metadata: {name: client}
spec:
  containers:
    - envFrom: [{prefix: PRE_, configMapRef: {name: base}}]
      env: [{name: PRE_SKIP, value: "not an address"}]
    - envFrom: [{configMapRef: {name: base}}, {secretRef: {name: unknown}}]
    - envFrom: [{configMapRef: {name: outside}}]
"#,
            ),
            (
                "other/k8s/defs.yml",
                "apiVersion: v1\nkind: ConfigMap\nmetadata: {name: outside}\ndata: {API: 'db:90'}",
            ),
        ],
        "kubernetes",
    );
    let g = &v["map"];
    assert_eq!(g["links"].as_array().unwrap().len(), 1);
    assert_eq!(g["links"][0]["label"], "PRE_API");
    assert_eq!(g["links"][0]["source"]["line"], 15);
    assert_eq!(g["links"][0]["evidence"][0]["site"]["line"], 4);
    assert_eq!(v["coverage"]["indirect_settings"]["count"], 2);
}

#[test]
fn catalogue_read_policy_and_duplicate_identity_are_conservative() {
    let policy = SourcePolicy::new(PolicyConfig::default(), []).unwrap();
    for path in [
        "catalog-info.yaml",
        "service.backstage.yml",
        "proj/app.catalog-info.yaml",
    ] {
        assert!(policy.classify(path).unwrap().is_some());
    }
    for path in ["random.yaml", "catalog-info.json", "credentials.yaml"] {
        assert!(
            !matches!(policy.classify(path).unwrap(),Some(vizzi_core::policy::Classification::SourceOnly{language:Some(l),..}) if l=="yaml")
        );
    }
    let src = capture(&[
        (
            "catalog-info.yml",
            "apiVersion: backstage.io/v1alpha1\nkind: API\nmetadata: {name: store}",
        ),
        (
            "api.backstage.yml",
            "apiVersion: backstage.io/v1alpha1\nkind: API\nmetadata: {name: STORE, namespace: default}",
        ),
    ]);
    let v = architecture::discover(&src, architecture::providers(), Default::default()).unwrap();
    assert!(v.map.is_none() && v.error.unwrap().contains("Duplicate"));
    assert_eq!(v.coverage.total(), 2);
}

#[test]
fn overlays_shadow_inherited_settings_even_when_the_new_value_is_unresolved() {
    let s = capture(&[
        (
            "compose.yaml",
            "services:\n  client: {extends: {file: compose.shared.yaml, service: common}}\n  db: {}",
        ),
        (
            "compose.shared.yaml",
            "services:\n  common:\n    environment: {A: 'db:90', B: 'db:91'}",
        ),
        (
            "compose.extra.yaml",
            "services:\n  client:\n    environment: {A: '${MISSING}', B: 'db:1000'}",
        ),
    ]);
    let id = |path| s.file_by_path(path).unwrap().id().as_str();
    let v = architecture::discover(
        &s,
        architecture::providers(),
        Query {
            scope: Some(id("compose.yaml")),
            overlay: Some(id("compose.extra.yaml")),
            provider: Some("compose"),
            ..Default::default()
        },
    )
    .unwrap();
    let g = v.map.unwrap();
    assert_eq!(g.unresolved, 1);
    assert_eq!(g.links.len(), 1);
    assert_eq!(g.links[0].source.path, "compose.extra.yaml");
    assert_eq!(g.links[0].label, "B");
    assert!(
        g.links[0]
            .evidence
            .iter()
            .any(|e| e.site.path == "compose.shared.yaml" && e.site.line == 3)
    );
}

#[test]
fn duplicate_extends_fields_never_select_an_arbitrary_parent() {
    let v = projection(
        &[(
            "compose.yaml",
            r#"services:
  one: {extends: {service: one, service: template}}
  two: {extends: {file: other.yaml, file: compose.yaml, service: template}}
  template: {environment: {URL: 'db:10'}}
  db: {}
"#,
        )],
        "compose",
    );
    assert_eq!(v["coverage"]["extends_invalid"]["count"], 2);
    assert_eq!(v["map"]["links"].as_array().unwrap().len(), 1);
    assert_eq!(v["map"]["links"][0]["from"], "template");
}

#[test]
fn explicit_values_shadow_imports_and_still_keep_their_own_address() {
    let v = projection(
        &[(
            "k8s/defs.yaml",
            r#"apiVersion: v1
kind: ConfigMap
metadata: {name: hosts}
data: {URL: 'other:30'}
---
apiVersion: v1
kind: Service
metadata: {name: db}
---
apiVersion: v1
kind: Pod
metadata: {name: app}
spec: {containers: [{envFrom: [{configMapRef: {name: hosts}}], env: [{name: URL, value: 'db:21'}]}]}
"#,
        )],
        "kubernetes",
    );
    assert_eq!(v["map"]["links"][0]["to"], "default/Service/db");
    assert_eq!(v["map"]["omissions"], 0);
}

#[test]
fn inherited_build_hint_and_bounded_config_origins_follow_the_definition() {
    let v = projection(
        &[
            (
                "compose.yaml",
                "services: {api: {extends: {file: lib/compose.yml, service: common}}}",
            ),
            ("lib/compose.yml", "services: {common: {build: ./backend}}"),
            ("backend/other.py", "def something(): pass"),
            ("lib/backend/start.py", "def run(): pass"),
        ],
        "compose",
    );
    assert_eq!(v["map"]["nodes"]["api"]["root"], "lib/backend");
    assert_eq!(
        v["map"]["nodes"]["api"]["evidence"][0]["site"]["path"],
        "lib/compose.yml"
    );
}

#[test]
fn duplicate_config_keys_refuse_ambiguous_routing() {
    for text in [
        "apiVersion: v1\nkind: ConfigMap\nmetadata: {name: cfg}\ndata: {API: 'db:80', API: 'db:90'}",
        "apiVersion: v1\nkind: ConfigMap\nmetadata: {name: cfg}\ndata: {API: 'db:80'}\n---\napiVersion: v1\nkind: ConfigMap\nmetadata: {name: cfg}\ndata: {API: 'db:90'}",
    ] {
        let src = capture(&[("configmap.yaml", text)]);
        let v =
            architecture::discover(&src, architecture::providers(), Default::default()).unwrap();
        assert!(v.map.is_none() && v.error.unwrap().contains("Duplicate"));
    }
}

#[test]
fn expansion_budget_applies_to_repeated_ancestor_use() {
    let mut base = "services:\n".to_owned();
    for i in 0..10 {
        base.push_str(&format!(
            "  client{i}: {{extends: {{file: compose.shared.yaml, service: common}}}}\n"
        ));
    }
    let shared = format!("services:\n  common:\n    image: {}\n", "a".repeat(930_000));
    let v = projection(
        &[("compose.yaml", &base), ("compose.shared.yaml", &shared)],
        "compose",
    );
    assert_eq!(v["coverage"]["extends_limit"]["count"], 1);
}

#[test]
fn catalogue_keeps_unresolved_owner_evidence_without_inventing_a_group() {
    let v = projection(
        &[(
            "catalog-info.yaml",
            "apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata: {name: api}\nspec:\n  owner: operations\n",
        )],
        "backstage",
    );
    let g = &v["map"];
    assert_eq!(g["nodes"].as_object().unwrap().len(), 1);
    assert_eq!(g["links"], json!([]));
    let evidence = &g["nodes"]["component:default/api"]["evidence"][0];
    assert_eq!(evidence["label"], "Declared owner");
    assert_eq!(evidence["site"]["line"], 5);
    assert_eq!(g["unresolved"], 1);
}

#[test]
fn opaque_child_values_mask_inherited_addresses_but_leave_other_keys_intact() {
    for replacement in ["*url", "|\n        new:90", ">-\n        new:90"] {
        let main = format!(
            "x-url: &url new:90\nservices:\n  old: {{}}\n  new: {{}}\n  client:\n    extends: {{file: compose.base.yaml, service: shared}}\n    environment:\n      A: {replacement}\n"
        );
        let v = projection(
            &[
                ("compose.yaml", &main),
                (
                    "compose.base.yaml",
                    "services: {shared: {environment: {A: 'old:90', B: 'new:80'}}}",
                ),
            ],
            "compose",
        );
        let links = v["map"]["links"].as_array().unwrap();
        assert_eq!(links.len(), 1, "{replacement}");
        assert_eq!(links[0]["label"], "B");
        assert_eq!(links[0]["to"], "new");
        assert_eq!(v["coverage"]["unsupported_declaration"]["count"], 1);
    }
}

#[test]
fn repeated_settings_keep_bounded_recent_distinct_history_and_the_effective_source() {
    let mut text = "services:\n  db: {}\n  client:\n    environment:\n".to_owned();
    for port in 1..=128 {
        text.push_str(&format!("      - URL=db:{port}\n"));
    }
    let v = projection(&[("compose.yaml", &text)], "compose");
    let link = &v["map"]["links"][0];
    assert_eq!(link["source"]["line"], 132);
    let history = link["evidence"].as_array().unwrap();
    assert_eq!(history.len(), 16);
    assert_eq!(history[0]["site"]["line"], 131);
    assert_eq!(history[15]["site"]["line"], 116);
    assert_eq!(v["coverage"]["override_limit"]["count"], 1);
    assert_eq!(v["map"]["omissions"], 1);
    let v = projection(
        &[(
            "compose.yaml",
            "services: {db: {}, client: {environment: [URL=db:1, URL=db:2, URL=db:3]}}",
        )],
        "compose",
    );
    assert_eq!(
        v["map"]["links"][0]["evidence"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn opaque_imports_block_stale_addresses_but_empty_maps_do_not() {
    for (data, expected) in [("*data", 0), ("{<<: *data}", 0), ("{}", 1)] {
        let text = format!(
            r#"apiVersion: v1
kind: ConfigMap
metadata: {{name: base}}
data: {{URL: 'old:91'}}
---
apiVersion: v1
kind: ConfigMap
metadata: {{name: override}}
x: &data {{URL: 'new:92'}}
data: {data}
---
apiVersion: v1
kind: Service
metadata: {{name: old}}
---
apiVersion: v1
kind: Pod
metadata: {{name: client}}
spec: {{containers: [{{envFrom: [{{configMapRef: {{name: base}}}}, {{configMapRef: {{name: override}}}}]}}]}}
"#
        );
        let v = projection(&[("k8s/scope.yaml", &text)], "kubernetes");
        assert_eq!(
            v["map"]["links"].as_array().unwrap().len(),
            expected,
            "{data}"
        );
        assert_eq!(v["map"]["unresolved"], 1 - expected);
    }
}

#[test]
fn config_keys_can_begin_with_punctuation_independently_of_environment_names() {
    let v = projection(
        &[(
            "k8s/scope.yaml",
            r#"apiVersion: v1
kind: ConfigMap
metadata: {name: config}
data: {.endpoint: "db:80", -secondary: "db:81", "bad/key": "db:82", ".": "db:84", "..trail": "db:85"}
---
apiVersion: v1
kind: Service
metadata: {name: db}
---
apiVersion: v1
kind: Pod
metadata: {name: client}
spec:
  containers:
    - env:
      - {name: SERVER_URL, valueFrom: {configMapKeyRef: {name: config, key: .endpoint}}}
      - {name: ALT, valueFrom: {configMapKeyRef: {name: config, key: -secondary}}}
      - {name: DOT, valueFrom: {configMapKeyRef: {name: config, key: "."}}}
      - {name: DOTS, valueFrom: {configMapKeyRef: {name: config, key: "..trail"}}}
      - {name: EXTRA, valueFrom: {configMapKeyRef: {name: config, key: "bad/key"}}}
      - {name: .invalid, valueFrom: {configMapKeyRef: {name: config, key: .endpoint}}}
"#,
        )],
        "kubernetes",
    );
    let settings: Vec<_> = v["map"]["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["lookup"]["setting"].as_str().unwrap())
        .collect();
    assert_eq!(settings, ["SERVER_URL", "ALT"]);
}

#[test]
fn manifest_evidence_follows_each_path_token_including_escaped_and_repeated_names() {
    let v = targets(
        &[
            (
                "Cargo.toml",
                "[package]\nname='tool'\n# path='a.rs'\n[[bin]]\nname='a'\npath='a.rs'\n[[bin]]\nname='b'\npath='b.rs'",
            ),
            ("a.rs", "fn run() {}"),
            ("b.rs", "fn run() {}"),
            (
                "package.json",
                r#"{
  "other": "first.js",
  "bin": {
    "a": "first.js",
    "b":
       "dir\u002fsecond.js",
    "c": "first.js", "d": "first.js"
  }
}"#,
            ),
            ("first.js", "run()"),
            ("dir/second.js", "run()"),
            ("sub/package.json", "{\r\n  \"bin\":\r\n  \"app.js\"\r\n}"),
            ("sub/app.js", "run()"),
        ],
        true,
    );
    for (file, lines) in [
        ("a.rs", vec![6]),
        ("b.rs", vec![9]),
        ("first.js", vec![4, 7]),
        ("dir/second.js", vec![6]),
        ("sub/app.js", vec![3]),
    ] {
        let actual: Vec<_> = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["path"] == file)
            .unwrap()["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["site"]["line"].as_u64().unwrap())
            .collect();
        assert_eq!(actual, lines, "{file}");
    }
}
