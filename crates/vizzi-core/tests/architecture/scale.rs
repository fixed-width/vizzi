use super::{Modules, capture};
use serde_json::{Value, json};
use vizzi_core::{
    architecture::{Query, paging, providers},
    model::Snapshot,
};

fn open(s: &Snapshot) -> Value {
    serde_json::to_value(paging::open(s, providers(), Query::default(), false).unwrap()).unwrap()
}
fn detail(s: &Snapshot, query: Value) -> Value {
    serde_json::to_value(
        paging::read(
            s,
            providers(),
            Query::default(),
            &serde_json::from_value(query).unwrap(),
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn compact_inventory_and_last_incoming_pair_at_both_node_boundaries() {
    for count in [512, 513] {
        let mut compose = format!("services:\n  first: {{depends_on: [svc{}]}}\n", count - 1);
        let mut kube = format!(
            "apiVersion: v1\nkind: Pod\nmetadata: {{name: first}}\nspec: {{containers: [{{env: [{{name: DEST, value: 'http://svc{}'}}]}}]}}\n",
            count - 1
        );
        for i in 1..count {
            compose.push_str(&format!("  svc{i}: {{}}\n"));
            kube.push_str(&format!(
                "---\napiVersion: v1\nkind: Service\nmetadata: {{name: svc{i}}}\n"
            ));
        }
        for (path, text, prefix) in [
            ("compose.yaml", compose, ""),
            ("k8s/map.yaml", kube, "default/Service/"),
        ] {
            let s = capture(&[(path, &text)]);
            let data = open(&s);
            if count == 512 {
                assert_eq!(data["map"]["nodes"].as_object().unwrap().len(), 512);
                assert!(data["index"].is_null());
                continue;
            }
            assert!(data["map"].is_null());
            let index = &data["index"];
            assert_eq!(index["nodes"].as_object().unwrap().len(), count);
            assert_eq!(index["references"], 1);
            let last = format!("{prefix}svc512");
            assert_eq!(index["nodes"][&last]["incoming"], 1);
            let first = if prefix.is_empty() {
                "first"
            } else {
                "default/Pod/first"
            };
            assert_eq!(index["nodes"][first]["outgoing"], 1);
            assert!(!index.to_string().contains("source"));
            let page = detail(&s, json!({"kind":"pairs","focus":last,"direction":"in"}));
            assert_eq!(page["total"], 1);
            assert_eq!(page["items"][0]["to"], last);
            assert_eq!(page["node"]["label"], "svc512");
            assert_eq!(
                detail(&s, json!({"kind":"pairs","focus":last,"direction":"out"}))["total"],
                0
            );
        }
    }
}

#[test]
fn references_cross_the_response_limit_without_truncating_parallel_evidence() {
    for count in [4096, 4097] {
        let mut text = String::from("services:\n  app:\n    environment:\n");
        for i in 0..count {
            text.push_str(&format!("      URL{i}: http://last\n"));
        }
        text.push_str("  last: {}\n");
        let s = capture(&[("compose.yaml", &text)]);
        let data = open(&s);
        if count == 4096 {
            assert_eq!(data["map"]["links"].as_array().unwrap().len(), 4096);
            continue;
        }
        assert_eq!(data["index"]["references"], 4097);
        assert_eq!(data["index"]["pairs"], 1);
        assert_eq!(
            detail(&s, json!({"kind":"pairs","focus":"last"}))["items"][0]["count"],
            4097
        );
        let page = detail(
            &s,
            json!({"kind":"references","from":"app","to":"last","offset":4096}),
        );
        assert_eq!(page["items"].as_array().unwrap().len(), 1);
        assert_eq!(page["items"][0]["label"], "URL4096");
        assert_eq!(page["items"][0]["source"]["line"], 4100);
        assert_eq!(page["to"]["source"]["line"], 4101);
        assert!(page["next"].is_null());
        let first = detail(&s, json!({"kind":"references","from":"app","to":"last"}));
        assert_eq!(first["next"], 32);
        assert_eq!(first["items"].as_array().unwrap().len(), 32);
    }
}

#[test]
fn grouped_connections_are_exact_sets_of_pairs_not_transitive_paths() {
    let s = capture(&[(
        "compose.yaml",
        "services: {a: {depends_on: [x], environment: {X: 'http://x'}}, x: {}, y: {depends_on: [b]}, b: {}}",
    )]);
    let groups = json!({"a":1,"x":2,"y":2,"b":3});
    let page = detail(&s, json!({"kind":"groups","groups":groups}));
    assert_eq!(
        page["items"],
        json!([{"from":1,"to":2,"count":2,"pairs":1},{"from":2,"to":3,"count":1,"pairs":1}])
    );
    let pairs = detail(
        &s,
        json!({"kind":"pairs","groups":groups,"between":[1,2],"filter":"address"}),
    );
    assert_eq!(pairs["total"], 1);
    assert_eq!(pairs["items"][0]["to"], "x");
    assert_eq!(pairs["items"][0]["count"], 1);
    assert_eq!(
        detail(&s, json!({"kind":"pairs","groups":groups,"between":[1,3]}))["total"],
        0
    );
}

#[test]
fn catalog_lists_scopes_and_inputs_without_opening_any_graph() {
    let s = capture(&[
        ("compose.yaml", "invalid: ["),
        ("k8s/a.yaml", "bad"),
        ("k8s/b.yaml", "bad"),
    ]);
    let systems =
        serde_json::to_value(paging::systems(&s, providers(), &Default::default()).unwrap())
            .unwrap();
    assert_eq!(systems["total"], 2);
    assert_eq!(systems["items"][1]["inputs"], 2);
    assert_eq!(systems["items"][1]["label"], "k8s");
    let query = serde_json::from_value(json!({"provider":"kubernetes","scope":"k8s"})).unwrap();
    let docs = serde_json::to_value(paging::systems(&s, providers(), &query).unwrap()).unwrap();
    assert_eq!(docs["items"][1]["path"], "k8s/b.yaml");
    assert!(!docs.to_string().contains("bad"));
    let s = capture(&[("client/main.go", "package app"), ("worker.py", "pass")]);
    let view = paging::open(&s, &[&Modules], Query::default(), true).unwrap();
    assert_eq!(
        serde_json::to_value(view).unwrap()["index"]["references"],
        1
    );
}

#[test]
fn pages_bound_expansion_and_refresh_matches_to_visible_exact_occurrences() {
    let mut code = String::from("services:\n  client:\n    environment:\n");
    for n in 0..65 {
        code.push_str(&format!("      K{n}: http://db\n"));
    }
    code.push_str("  db: {}\n");
    for n in 0..64 {
        code.push_str(&format!("  peer{n}: {{depends_on: [db]}}\n"));
    }
    let s = capture(&[("compose.yaml", &code)]);
    let head = detail(&s, json!({"kind":"pairs","focus":"db","direction":"in"}));
    assert_eq!(head["items"].as_array().unwrap().len(), 64);
    assert_eq!(head["total"], 65);
    assert_eq!(head["next"], 64);
    assert_eq!(
        detail(&s, json!({"kind":"pairs","hidden":["client"]}))["next"],
        Value::Null
    );
    assert_eq!(
        detail(&s, json!({"kind":"pairs","groups":{"client":0,"db":1}}))["total"],
        1
    );
    let page = detail(
        &s,
        json!({"kind":"references","from":"client","to":"db",
        "locate":{"path":"compose.yaml","kind":"address","label":"K64"}}),
    );
    assert_eq!(page["offset"], 64);
    assert_eq!(page["total"], 65);
    assert_eq!(page["selected"], 64);
    assert_eq!(page["items"][0]["label"], "K64");
    for (kind, label) in [("startup", "K64"), ("address", "unknown")] {
        assert!(
            detail(
                &s,
                json!({"kind":"references","from":"client","to":"db",
            "locate":{"path":"compose.yaml","kind":kind,"label":label}})
            )["selected"]
                .is_null()
        );
    }
    assert_eq!(
        detail(
            &s,
            json!({"kind":"references","from":"client","to":"db",
        "locate":{"path":"other","kind":"address","label":"K64"}})
        )["selected"],
        Value::Null
    );
    assert_eq!(
        detail(
            &s,
            json!({"kind":"pairs","focus":"client","direction":"out"})
        )["total"],
        1
    );
    assert_eq!(
        detail(
            &s,
            json!({"kind":"pairs","focus":"client","direction":"in"})
        )["total"],
        0
    );
    assert_eq!(
        detail(&s, json!({"kind":"pairs","filter":"startup","offset":32}))["total"],
        64
    );
    for invalid in [
        json!({"kind":"pairs","filter":"bad"}),
        json!({"kind":"references","from":"client","to":"other"}),
        json!({"kind":"groups"}),
    ] {
        assert!(
            paging::read(
                &s,
                providers(),
                Query::default(),
                &serde_json::from_value(invalid).unwrap()
            )
            .is_err()
        );
    }
}

#[test]
fn compact_index_rejects_overflow_without_returning_a_partial_map() {
    let mut text = String::from("services:\n");
    for n in 0..4096 {
        text.push_str(&format!("  n{n}: {{}}\n"));
    }
    assert_eq!(
        open(&capture(&[("compose.yaml", &text)]))["index"]["nodes"]
            .as_object()
            .unwrap()
            .len(),
        4096
    );
    text.push_str("  excess: {}\n");
    let over = open(&capture(&[("compose.yaml", &text)]));
    assert!(over["map"].is_null() && over["index"].is_null());
    assert_eq!(over["coverage"]["graph_limit"]["count"], 1);
}

#[test]
fn kubernetes_reference_pages_preserve_every_workload_selection() {
    let mut text = String::new();
    for i in 0..64 {
        text.push_str(&format!("---\napiVersion: v1\nkind: Service\nmetadata: {{name: svc{i}}}\nspec: {{selector: {{work: all}}}}\n"));
        text.push_str(&format!(
            "---\napiVersion: v1\nkind: Pod\nmetadata: {{name: pod{i}, labels: {{work: all}}}}\n"
        ));
    }
    let s = capture(&[("k8s/base.yaml", &text)]);
    assert_eq!(open(&s)["map"]["links"].as_array().unwrap().len(), 4096);
    text.push_str("spec: {containers: [{env: [{name: URL, value: 'http://svc0'}]}]}\n");
    let s = capture(&[("k8s/base.yaml", &text)]);
    let index = open(&s);
    assert_eq!(index["index"]["references"], 4097);
    assert_eq!(
        index["index"]["nodes"]["default/Service/svc0"]["incoming"],
        1
    );
    let incoming = detail(
        &s,
        json!({"kind":"pairs","focus":"default/Service/svc0","direction":"in"}),
    );
    assert_eq!(incoming["items"][0]["from"], "default/Pod/pod63");
    assert_eq!(incoming["total"], 1);
}

#[test]
fn system_pages_reveal_the_last_input_and_allow_method_or_path_search() {
    let names: Vec<_> = (0..65)
        .map(|n| format!("k8s/{n:02}/resources.yaml"))
        .collect();
    let files: Vec<_> = names.iter().map(|p| (p.as_str(), "unknown")).collect();
    let s = capture(&files);
    let systems =
        |query| paging::systems(&s, providers(), &serde_json::from_value(query).unwrap()).unwrap();
    assert_eq!(systems(json!({}))["next"], 64);
    assert_eq!(systems(json!({}))["items"].as_array().unwrap().len(), 64);
    assert_eq!(systems(json!({"offset":64}))["items"][0]["scope"], "k8s/64");
    assert_eq!(systems(json!({"filter":"KUBERNETES"}))["total"], 65);
    assert_eq!(systems(json!({"filter":"K8S/61"}))["total"], 1);
    assert_eq!(systems(json!({"filter":"compose"}))["total"], 0);
}

#[test]
fn implementation_pages_keep_all_matches_and_exclude_unrelated_roles_and_addresses() {
    let mut text = String::from(
        "apiVersion: v1\nkind: Service\nmetadata: {name: public}\nspec: {selector: {app: store}}\n",
    );
    for n in 0..33 {
        text.push_str(&format!("---\napiVersion: v1\nkind: Pod\nmetadata: {{name: pod{n:02}, labels: {{app: store}}}}\n"));
    }
    text.push_str("---\napiVersion: v1\nkind: Pod\nmetadata: {name: other, labels: {app: other}}\nspec: {containers: [{env: [{name: URL, value: 'http://public'}]}]}\n");
    let s = capture(&[("k8s/map.yaml", &text)]);
    let page = |offset| {
        detail(
            &s,
            json!({"kind":"implementations","focus":"default/Service/public","offset":offset,
        "filter":"address","hidden":["default/Pod/pod32"]}),
        )
    };
    let first = page(0);
    assert_eq!(first["total"], 33);
    assert_eq!(first["items"].as_array().unwrap().len(), 32);
    assert_eq!(first["next"], 32);
    let last = page(32);
    assert_eq!(last["items"].as_array().unwrap().len(), 1);
    assert_eq!(last["items"][0]["to"], "default/Pod/pod32");
    assert_eq!(last["items"][0]["source"]["path"], "k8s/map.yaml");
    assert!(last["next"].is_null());
    assert_eq!(
        detail(
            &s,
            json!({"kind":"implementations","focus":"default/Pod/other"})
        )["total"],
        0
    );
    let compose = capture(&[(
        "compose.yaml",
        "services: {front: {depends_on: [db]}, db: {}}",
    )]);
    assert_eq!(
        detail(&compose, json!({"kind":"implementations","focus":"front"}))["total"],
        0
    );
}

#[test]
fn compact_connections_count_each_directed_pair_once_per_participant() {
    let source = capture(&[(
        "compose.yaml",
        "services:\n  a: {depends_on: [b], environment: {URL: 'http://b'}}\n  b: {depends_on: [a, b]}\n  c: {}",
    )]);
    let data =
        serde_json::to_value(paging::open(&source, providers(), Query::default(), true).unwrap())
            .unwrap();
    let index = &data["index"];
    assert_eq!(index["references"], 4);
    assert_eq!(index["pairs"], 3);
    let nodes = &index["nodes"];
    assert_eq!(nodes["a"]["outgoing"], 2);
    assert_eq!(nodes["b"]["incoming"], 3);
    assert_eq!(nodes["a"]["connections"], 2);
    assert_eq!(nodes["b"]["connections"], 3);
    assert_eq!(nodes["c"]["connections"], 0);
}

#[test]
fn inventory_can_limit_a_search_to_one_discovery_method_before_choosing_a_scope() {
    let s = capture(&[
        ("team/compose.yaml", "invalid"),
        ("k8s/team/a.yaml", "unknown"),
    ]);
    let query = |value| paging::systems(&s, providers(), &serde_json::from_value(value).unwrap());
    let team = query(json!({"provider":"kubernetes","filter":"team"})).unwrap();
    assert_eq!(team["total"], 1);
    assert_eq!(team["items"][0]["scope"], "k8s/team");
    assert_eq!(
        query(json!({"provider":"compose","filter":"k8s"})).unwrap()["total"],
        0
    );
    assert!(query(json!({"scope":"k8s/team"})).is_err());
    assert!(query(json!({"provider":"invalid"})).is_err());
    let limit = "é".repeat(512);
    assert_eq!(
        query(json!({"provider":"compose","filter":limit})).unwrap()["total"],
        0
    );
    assert!(query(json!({"provider":"compose","filter":limit + "a"})).is_err());
}

#[test]
fn overlay_keeps_shared_dependencies_without_reviving_replaced_destinations() {
    let s = capture(&[
        (
            "compose.yaml",
            r#"services:
  worker:
    depends_on: {db: {condition: service_healthy}}
    environment: {SAME: "${HOST}", MOVED: 'http://old', REMOVED: 'http://old', MISSING: "${UNKNOWN}"}
  db: {}
  old: {}
  cache: {}
"#,
        ),
        (
            "compose.test.yml",
            r#"services:
  worker:
    extends: {file: compose.common.yml, service: common}
    depends_on: [db, cache]
    environment: {SAME: 'http://db:80', MOVED: 'http://cache', REMOVED: 'http://external', MISSING: 'http://db'}
  db: {}
  cache: {}
"#,
        ),
        (
            "compose.common.yml",
            "services: {common: {depends_on: [cache], environment: {SAME: 'http://old'}}}",
        ),
    ]);
    let id = |path| s.file_by_path(path).unwrap().id().as_str();
    let query = || Query {
        provider: Some("compose"),
        scope: Some(id("compose.yaml")),
        overlay: Some(id("compose.test.yml")),
        bindings: "HOST=http://db:8080",
    };
    let view =
        serde_json::to_value(paging::open(&s, providers(), query(), false).unwrap()).unwrap();
    let links = view["map"]["links"].as_array().unwrap();
    assert_eq!(links.len(), 5);
    assert_eq!(view["map"]["unresolved"], 0);
    for link in links {
        assert_ne!(link["to"], "old");
        assert_eq!(link["overlay"], true);
        assert_eq!(link["source"]["path"], "compose.test.yml");
        let shared = link["to"] == "db" && link["label"] != "MISSING";
        assert_eq!(link["also_in_base"] == true, shared, "{link}");
    }
    let page = paging::read(
        &s,
        providers(),
        query(),
        &serde_json::from_value(json!({
            "kind":"references", "from":"worker", "to":"db", "filter":"startup"
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["also_in_base"], true);
    assert_eq!(
        page["items"][0]["evidence"][0]["site"]["path"],
        "compose.yaml"
    );
}

#[test]
fn overlay_names_have_distinct_origins_and_both_declarations_survive() {
    let s = capture(&[
        (
            "compose.yaml",
            "services:\n  shared: {depends_on: [base]}\n  base: {}\n",
        ),
        (
            "compose.test.yml",
            "services:\n  extra: {}\n  shared: {depends_on: [extra]}\n",
        ),
    ]);
    let id = |path| s.file_by_path(path).unwrap().id().as_str();
    let query = || Query {
        provider: Some("compose"),
        scope: Some(id("compose.yaml")),
        overlay: Some(id("compose.test.yml")),
        ..Default::default()
    };
    for compact in [false, true] {
        let data =
            serde_json::to_value(paging::open(&s, providers(), query(), compact).unwrap()).unwrap();
        let graph = &data[if compact { "index" } else { "map" }];
        let nodes = &graph["nodes"];
        assert_eq!(nodes["shared"]["layer"], "both");
        assert_eq!(nodes["extra"]["layer"], "overlay");
        assert_eq!(nodes["base"]["layer"], "base");
        if !compact {
            assert_eq!(nodes["shared"]["source"]["line"], 2);
            let extra = &nodes["shared"]["evidence"][0];
            assert_eq!(extra["label"], "Overlay declaration");
            assert_eq!(extra["site"]["path"], "compose.test.yml");
            assert_eq!(extra["site"]["line"], 3);
            assert_eq!(graph["links"][1]["overlay"], true);
            assert!(graph["links"][0]["overlay"].is_null());
        }
    }
    let single = open(&s);
    assert!(single["map"]["nodes"]["shared"]["layer"].is_null());
}
