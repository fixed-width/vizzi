//! Discovery contracts with a source-only provider and two deployment adapters.
use std::sync::Arc;
use vizzi_core::{
    architecture::{self, Error, Graph, Info, Input, Node, Provider, Query, Relation, Scope},
    model::{Document, Snapshot, WorkspaceId},
    policy::{PolicyConfig, SourcePolicy},
};

fn capture(files: &[(&str, &str)]) -> Snapshot {
    let workspace = WorkspaceId::derive(&[b"architecture"]);
    let policy =
        SourcePolicy::new(PolicyConfig::default(), ["go".into(), "python".into()]).unwrap();
    let docs = files
        .iter()
        .map(|(path, text)| {
            Arc::new(
                Document::capture(
                    workspace.clone(),
                    path.to_string(),
                    text.as_bytes(),
                    vec![],
                    policy.classify(path).unwrap().unwrap(),
                )
                .unwrap(),
            )
        })
        .collect();
    Snapshot::new(workspace, docs, policy.id().clone()).unwrap()
}

// Independent of descriptors and YAML. The provider uses two existing source files.
struct Modules;
impl Provider for Modules {
    fn info(&self) -> Info {
        Info {
            id: "modules",
            label: "Modules",
            scope_label: "Workspace",
            help: "Source modules",
            empty: "No source",
            relations: const { &[Relation::new("imports", "Imports", "Import")] },
            configuration: false,
        }
    }
    fn scopes<'a>(&self, snapshot: &'a Snapshot) -> Vec<Scope<'a>> {
        vec![Scope::new(
            "all",
            "All source",
            snapshot.documents().iter().map(AsRef::as_ref).collect(),
        )]
    }
    fn discover(&self, input: Input<'_>) -> Result<Graph, Error> {
        let mut graph = Graph::default();
        let files = &input.scope.documents;
        for file in files {
            graph.add_node(file.path(), Node::new("Module", file.path(), file, 1))?;
        }
        graph.nodes.get_mut(files[0].path()).unwrap().suggest_file = true;
        graph
            .connect(
                files[0].path(),
                files[1].path(),
                "imports",
                "source import",
                files[0],
                1,
            )?
            .evidence
            .push(architecture::Evidence {
                label: "Import target",
                site: architecture::Site::at(files[1], 1),
            });
        Ok(graph)
    }
}

#[test]
fn an_independent_provider_needs_no_compose_descriptors_or_options() {
    let snapshot = capture(&[
        ("client/main.go", "package main"),
        ("lib/api.py", "def run(): pass"),
    ]);
    let providers: [&dyn Provider; 1] = [&Modules];
    let view = architecture::discover(&snapshot, &providers, Query::default()).unwrap();
    assert_eq!(view.provider, "modules");
    assert_eq!(view.selected.unwrap().id, "all");
    let graph = view.map.unwrap();
    assert_eq!(graph.nodes.len(), 2);
    assert_eq!(graph.links[0].kind, "imports");
    assert_eq!(
        graph.links[0].source.file,
        *snapshot.file_by_path("client/main.go").unwrap().id()
    );
    assert!(graph.links[0].lookup.is_none());
    assert!(graph.nodes["client/main.go"].suggest_file);
    assert_eq!(graph.links[0].evidence[0].site.path, "lib/api.py");
    for query in [
        Query {
            provider: Some("unknown"),
            ..Default::default()
        },
        Query {
            bindings: "PRIVATE=secret",
            ..Default::default()
        },
        Query {
            overlay: Some("all"),
            ..Default::default()
        },
        Query {
            scope: Some("missing"),
            ..Default::default()
        },
    ] {
        assert!(architecture::discover(&snapshot, &providers, query).is_err());
    }
}

#[test]
fn compose_keeps_distinct_relationships_overlay_evidence_and_code_search() {
    let snapshot = capture(&[
        (
            "compose.yaml",
            "services:\n  api: {build: ./app, depends_on: [worker]}\n  worker: {}",
        ),
        (
            "compose.extra.yml",
            "services:\n  api:\n    environment: [PEER]",
        ),
        ("app/run.py", "print(1)"),
    ]);
    let id = |path| snapshot.file_by_path(path).unwrap().id().as_str();
    let view = architecture::discover(
        &snapshot,
        architecture::providers(),
        Query {
            provider: Some("compose"),
            scope: Some(id("compose.yaml")),
            overlay: Some(id("compose.extra.yml")),
            bindings: "PEER=http://worker:8080",
        },
    )
    .unwrap();
    let map = view.map.unwrap();
    assert_eq!(map.nodes["api"].root.as_deref(), Some("app"));
    assert_eq!(
        serde_json::to_value(&map.nodes["api"]).unwrap()["root_reason"],
        "Compose build context"
    );
    assert_eq!(map.links.len(), 2);
    assert_eq!(map.links[0].kind, "startup");
    assert!(map.links[0].lookup.is_none());
    assert_eq!(map.links[1].kind, "address");
    assert_eq!(map.links[1].source.path, "compose.extra.yml");
    assert_eq!(map.links[1].source.line, 3);
    assert_eq!(map.links[1].lookup.as_ref().unwrap().host, "worker");
    assert_eq!(map.nodes["worker"].source.path, "compose.yaml");
    assert_eq!(map.nodes["worker"].source.line, 3);
}

const FRONT: &str = r#"apiVersion: apps/v1
kind: Deployment
metadata: {name: entry, namespace: storefront}
spec:
  template:
    metadata: {labels: {app: entry}}
    spec:
      containers:
        - name: frontend
          env:
            - name: URL
              value: http://items.sales.svc.cluster.local:8080
            - name: LOCAL
              value: items:1234
"#;

const SERVICE: &str = r#"apiVersion: v1
kind: Service
metadata: {namespace: sales, name: items}
spec:
  selector: {app: items, track: stable}
"#;

#[test]
fn namespace_and_resource_kind_disambiguate_cross_file_selector_and_address_evidence() {
    let snapshot = capture(&[
        ("k8s/dev/entry.yaml", FRONT),
        ("k8s/dev/services.yaml", SERVICE),
        (
            "k8s/dev/pods.yml",
            r#"apiVersion: v1
kind: Pod
metadata: {namespace: sales, name: items, labels: {app: items, track: stable}}
---
apiVersion: v1
kind: Pod
metadata: {namespace: sales, name: old, labels: {app: items, track: old}}
---
apiVersion: v1
kind: Pod
metadata: {namespace: elsewhere, name: items, labels: {app: items, track: stable}}"#,
        ),
        ("k8s/prod/items.yaml", SERVICE),
    ]);
    let view =
        architecture::discover(&snapshot, architecture::providers(), Query::default()).unwrap();
    assert_eq!(view.provider, "kubernetes");
    assert_eq!(view.scopes.len(), 2);
    let graph = view.map.unwrap();
    assert_eq!(graph.nodes.len(), 5);
    assert_eq!(graph.links.len(), 2);
    let link = graph.links.iter().find(|e| e.kind == "address").unwrap();
    assert_eq!(link.from, "storefront/Deployment/entry");
    assert_eq!(link.to, "sales/Service/items");
    assert_eq!(link.source.path, "k8s/dev/entry.yaml");
    assert_eq!(link.source.line, 12);
    assert_eq!(
        link.lookup.as_ref().unwrap().host,
        "items.sales.svc.cluster.local"
    );
    assert_eq!(link.lookup.as_ref().unwrap().setting, "URL");
    let selection = graph.links.iter().find(|e| e.kind == "selector").unwrap();
    assert_eq!(selection.from, link.to);
    assert_eq!(selection.to, "sales/Pod/items");
    assert_eq!(selection.source.line, 5);
    assert_eq!(selection.target.as_ref().unwrap().path, "k8s/dev/pods.yml");
    assert_eq!(selection.target.as_ref().unwrap().line, 3);
    assert!(selection.lookup.is_none());
    assert_eq!(graph.unresolved, 1);
}

#[test]
fn directory_inventory_respects_existing_policy_and_does_not_mix_methods() {
    let policy = SourcePolicy::new(
        PolicyConfig {
            exclusions: vec!["k8s/private".into()],
            ..Default::default()
        },
        [],
    )
    .unwrap();
    for path in [
        "k8s/service.yml",
        "ops/kubernetes/demo.yaml",
        "kubernetes-manifests/store.yml",
        "ops/api.k8s.yaml",
        "ops/daemonset.yml",
    ] {
        assert!(policy.classify(path).unwrap().is_some(), "{path}");
    }
    for path in [
        "k8s/private/app.yml",
        "notk8s/test.yaml",
        "kubernetes/app.txt",
        "k8s/.env",
        "anything.yml",
    ] {
        assert!(policy.classify(path).unwrap().is_none(), "{path}");
    }
    let snapshot = capture(&[
        ("k8s/compose.yml", "services: {web: {}}"),
        ("k8s/service.yaml", SERVICE),
    ]);
    let run = |query| architecture::discover(&snapshot, architecture::providers(), query);
    assert_eq!(run(Query::default()).unwrap().provider, "compose");
    let view = run(Query {
        provider: Some("kubernetes"),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(view.scopes[0].documents.len(), 1);
    assert_eq!(view.map.unwrap().unresolved, 1);
    assert!(matches!(
        run(Query {
            provider: Some("kubernetes"),
            scope: Some("k8s"),
            bindings: "SECRET=x",
            ..Default::default()
        }),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        run(Query {
            provider: Some("compose"),
            scope: Some("k8s"),
            ..Default::default()
        }),
        Err(Error::Missing(_))
    ));
    assert!(matches!(
        architecture::discover(&snapshot, &[&Modules, &Modules], Query::default()),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn multiple_templates_are_possible_and_invalid_or_empty_selectors_never_match_everything() {
    let workload = |kind: &str, name: &str| {
        format!(
            r#"apiVersion: apps/v1
kind: {kind}
metadata: {{name: {name}}}
spec:
  template:
    metadata:
      labels: {{app: events, team: tools}}
    spec:
      containers:
        - env: [{{name: BROKER, value: 'bus:9092'}}, {{name: FROM_CONFIG, valueFrom: {{}}}}]
"#
        )
    };
    let src = capture(&[
        (
            "k8s/bus.yaml",
            "apiVersion: v1\nkind: Service\nmetadata: {name: bus}\nspec: {selector: {app: events}}",
        ),
        (
            "k8s/empty.yaml",
            "apiVersion: v1\nkind: Service\nmetadata: {name: empty}\nspec: {selector: {}}",
        ),
        (
            "k8s/unknown.yaml",
            "apiVersion: v1\nkind: ConfigMap\nmetadata: {name: ignored}",
        ),
        ("k8s/broken.yaml", "bad: ["),
        ("k8s/workers.yaml", &workload("StatefulSet", "one")),
        ("k8s/sidecar.yaml", &workload("DaemonSet", "two")),
    ]);
    let view = architecture::discover(&src, architecture::providers(), Query::default()).unwrap();
    let coverage = serde_json::to_value(&view.coverage).unwrap();
    assert_eq!(coverage["indirect_value"]["count"], 2);
    assert_eq!(coverage["invalid_labels"]["count"], 1);
    assert!(coverage.get("conflicting_declarations").is_none());
    assert!(coverage.get("unmatched_selector").is_none());
    let providers = serde_json::to_value(&view.providers).unwrap();
    let relations = &providers
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "kubernetes")
        .unwrap()["relations"];
    let candidates: Vec<_> = relations
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["implementation"] == true)
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(candidates, ["selector"]);
    let graph = view.map.unwrap();
    assert_eq!(graph.nodes.len(), 4);
    assert_eq!(graph.links.len(), 4);
    assert_eq!(
        graph.links.iter().filter(|l| l.kind == "selector").count(),
        2
    );
    assert_eq!(
        graph.links.iter().filter(|l| l.kind == "address").count(),
        2
    );
    assert_eq!(graph.omissions, 5);
    assert_eq!(graph.unresolved, 2);
    assert!(graph.links.iter().all(|l| !l.from.contains("empty")));
    let duplicated = capture(&[("k8s/x.yml", SERVICE), ("k8s/y.yaml", SERVICE)]);
    let view =
        architecture::discover(&duplicated, architecture::providers(), Query::default()).unwrap();
    assert!(view.error.unwrap().contains("Duplicate"));
    assert!(view.map.is_none());
}

#[test]
fn rejects_dangling_references_wrong_revisions_and_unknown_relationships() {
    struct Broken(&'static str);
    impl Provider for Broken {
        fn info(&self) -> Info {
            Modules.info()
        }
        fn scopes<'a>(&self, s: &'a Snapshot) -> Vec<Scope<'a>> {
            Modules.scopes(s)
        }
        fn discover(&self, input: Input<'_>) -> Result<Graph, Error> {
            let mut graph = Modules.discover(input)?;
            match self.0 {
                "origin" => graph.links[0].evidence[0].site.line = 0,
                "support" => {
                    graph
                        .nodes
                        .values_mut()
                        .next()
                        .unwrap()
                        .evidence
                        .push(architecture::Evidence {
                            label: "",
                            site: graph.links[0].source.clone(),
                        })
                }
                "source" => graph.links[0].source.line = 99,
                "from" => graph.links[0].from.clear(),
                "to" => graph.links[0].to.clear(),
                "node" => graph.nodes.values_mut().next().unwrap().source.line = 0,
                "version" => {
                    graph.links[0].source.version =
                        vizzi_core::model::DocumentVersion::derive(&[b"other"])
                }
                "kind" => graph.links[0].kind = "undefined",
                _ => unreachable!(),
            }
            Ok(graph)
        }
    }
    let snapshot = capture(&[("main.go", "package main"), ("api.py", "def run(): pass")]);
    for broken in [
        "source", "from", "to", "node", "version", "kind", "origin", "support",
    ] {
        let view = architecture::discover(&snapshot, &[&Broken(broken)], Query::default()).unwrap();
        assert!(view.error.is_some() && view.map.is_none(), "{broken}");
    }
}

#[test]
fn resource_versions_names_and_missing_targets_have_separate_coverage() {
    let snapshot = capture(&[(
        "release/kubernetes-manifests.yaml",
        r#"apiVersion: apps/v1
kind: ReplicaSet
metadata: {name: index}
spec:
  template:
    spec:
      containers:
        - env:
            - {name: UNKNOWN, value: "external:9090"}
            - {name: TEXT, value: "local"}
            - {name: _HOST, value: "svc:8080"}
---
apiVersion: v1
kind: Service
metadata: {name: svc}
spec:
  selector: {pool: missing}
---
apiVersion: v1
kind: Service
---
apiVersion: v1
kind: Service
metadata: {name: "bad name"}
---
apiVersion: v1
kind: Service
metadata: {name: "valid", namespace: "wrong!"}
"#,
    )]);
    let graph = architecture::discover(&snapshot, architecture::providers(), Query::default())
        .unwrap()
        .map
        .unwrap();
    assert_eq!(graph.nodes.len(), 2);
    assert_eq!(graph.nodes["default/ReplicaSet/index"].source.line, 3);
    assert_eq!(graph.nodes["default/Service/svc"].source.line, 15);
    assert_eq!(graph.links.len(), 1);
    assert_eq!(graph.links[0].lookup.as_ref().unwrap().setting, "_HOST");
    assert_eq!(graph.unresolved, 2);
    assert_eq!(graph.omissions, 6);
}

#[test]
fn oversized_inputs_and_invalid_encodings_do_not_hide_later_resources() {
    let base = capture(&[("k8s/last.yaml", SERVICE)]);
    let mut files = Vec::new();
    let mut add = |name: &str, bytes: &[u8]| {
        files.push(Arc::new(
            Document::capture(
                base.workspace().clone(),
                format!("k8s/{name}.yaml"),
                bytes,
                vec![],
                base.documents()[0].classification().clone(),
            )
            .unwrap(),
        ))
    };
    let limit = 1024 * 1024;
    add("00", &vec![b'a'; limit + 1]);
    add("01", &[255]);
    for index in 0..4 {
        let mut text = format!("apiVersion: v1\nkind: Service\nmetadata: {{name: item{index}}}\n#");
        text.push_str(&" ".repeat(limit - text.len() - usize::from(index == 3)));
        add(&format!("item{index}"), text.as_bytes());
    }
    add("last", SERVICE.as_bytes());
    let snapshot = Snapshot::new(base.workspace().clone(), files, base.policy().clone()).unwrap();
    let view =
        architecture::discover(&snapshot, architecture::providers(), Query::default()).unwrap();
    let coverage = serde_json::to_value(&view.coverage).unwrap();
    for (reason, path) in [
        ("file_size", "k8s/00.yaml"),
        ("invalid_encoding", "k8s/01.yaml"),
        ("byte_limit", "k8s/last.yaml"),
    ] {
        assert_eq!(coverage[reason]["count"], 1);
        assert_eq!(coverage[reason]["locations"][0]["path"], path);
        assert!(coverage[reason]["locations"][0]["line"].is_null());
    }
    let graph = view.map.unwrap();
    assert_eq!(graph.nodes.len(), 4);
    assert_eq!(graph.omissions, 3);
    assert_eq!(graph.unresolved, 0);
    assert!(graph.nodes.contains_key("default/Service/item3"));
}

#[test]
fn the_129th_manifest_is_skipped_and_a_service_cannot_supply_a_pod_template() {
    let name = |i| format!("k8s/{i:03}.yaml");
    let fake = r#"apiVersion: v1
kind: Service
metadata: {name: x}
spec:
  template:
    spec:
      containers:
        - env: [{name: INVALID, value: 'x:90'}]
"#;
    let entries: Vec<_> = (0..129)
        .map(|i| (name(i), fake.replace("name: x", &format!("name: x{i}"))))
        .collect();
    let files: Vec<_> = entries
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let snapshot = capture(&files);
    let view =
        architecture::discover(&snapshot, architecture::providers(), Query::default()).unwrap();
    let coverage = serde_json::to_value(&view.coverage).unwrap();
    assert_eq!(coverage["file_limit"]["locations"][0]["path"], name(128));
    let graph = view.map.unwrap();
    assert_eq!(graph.nodes.len(), 128);
    assert_eq!(graph.omissions, 1);
    assert_eq!(graph.unresolved, 0);
    assert!(graph.links.is_empty());
}

#[test]
fn empty_inventory_and_duplicate_scopes_are_distinct() {
    let snapshot = capture(&[("src/main.go", "package main")]);
    let view =
        architecture::discover(&snapshot, architecture::providers(), Query::default()).unwrap();
    assert_eq!(view.provider, "compose");
    assert!(view.scopes.is_empty() && view.map.is_none() && view.error.is_none());
    struct BadScopes;
    impl Provider for BadScopes {
        fn info(&self) -> Info {
            Modules.info()
        }
        fn scopes<'a>(&self, s: &'a Snapshot) -> Vec<Scope<'a>> {
            let mut scopes = Modules.scopes(s);
            scopes.push(scopes[0].clone());
            scopes
        }
        fn discover(&self, _: Input<'_>) -> Result<Graph, Error> {
            Ok(Graph::default())
        }
    }
    assert!(matches!(
        architecture::discover(&snapshot, &[&BadScopes], Query::default()),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn providers_cannot_bypass_graph_size_limits_at_publication() {
    struct Large(usize, usize);
    impl Provider for Large {
        fn info(&self) -> Info {
            Modules.info()
        }
        fn scopes<'a>(&self, s: &'a Snapshot) -> Vec<Scope<'a>> {
            Modules.scopes(s)
        }
        fn discover(&self, input: Input<'_>) -> Result<Graph, Error> {
            let mut graph = Graph::default();
            let doc = input.scope.documents[0];
            for i in 0..self.0 {
                graph
                    .nodes
                    .insert(i.to_string(), Node::new("Module", i.to_string(), doc, 1));
            }
            for _ in 0..self.1 {
                let mut link = Graph::default();
                link.connect("0", "1", "imports", "import", doc, 1)?;
                graph.links.extend(link.links);
            }
            Ok(graph)
        }
    }
    let snapshot = capture(&[("main.go", "package main")]);
    for (nodes, links, ok) in [(512, 4096, true), (513, 4096, false), (512, 4097, false)] {
        let view =
            architecture::discover(&snapshot, &[&Large(nodes, links)], Query::default()).unwrap();
        assert_eq!(view.map.is_some(), ok);
        assert_eq!(view.error.is_none(), ok);
    }
}

#[test]
fn registration_rejects_reserved_or_duplicate_filter_keys_before_scanning() {
    struct Invalid(&'static str, &'static [Relation]);
    impl Provider for Invalid {
        fn info(&self) -> Info {
            Info {
                id: self.0,
                relations: self.1,
                ..Modules.info()
            }
        }
        fn scopes<'a>(&self, _: &'a Snapshot) -> Vec<Scope<'a>> {
            vec![]
        }
        fn discover(&self, _: Input<'_>) -> Result<Graph, Error> {
            Ok(Graph::default())
        }
    }
    const REPEATED: Relation = Relation::new("reads", "Reads", "Read");
    let snapshot = capture(&[]);
    for provider in [
        Invalid("auto", &[]),
        Invalid("example", &[REPEATED, REPEATED]),
        Invalid("example", const { &[Relation::new("all", "All", "All")] }),
    ] {
        assert!(matches!(
            architecture::discover(&snapshot, &[&provider], Query::default()),
            Err(Error::Invalid(_))
        ));
    }
}

#[test]
fn automatic_selection_prefers_root_compose_and_keeps_coverage() {
    let snapshot = capture(&[
        ("compose.dev.yaml", "services: {staging: {}}"),
        (
            "compose.yaml",
            "services: {client: {environment: [MISSING, TEXT=local]}}",
        ),
        ("service.yaml", SERVICE),
    ]);
    let view =
        architecture::discover(&snapshot, architecture::providers(), Query::default()).unwrap();
    assert_eq!(view.provider, "compose");
    assert_eq!(view.selected.unwrap().label, "compose.yaml");
    assert_eq!(view.scopes.len(), 2);
    let graph = view.map.unwrap();
    assert_eq!(graph.omissions, 2);
    assert_eq!(graph.unresolved, 1);
}

#[test]
fn unknown_merged_namespace_does_not_join_default_pods_or_services() {
    let snapshot = capture(&[(
        "k8s/merged.yaml",
        r#"apiVersion: v1
kind: Service
metadata: {<<: {namespace: sales}, name: items}
spec: {selector: {app: items}}
---
apiVersion: v1
kind: Pod
metadata: {name: default-pod, labels: {app: items}}
---
apiVersion: v1
kind: Pod
metadata:
  <<: {namespace: sales}
  name: hidden
  labels: {app: items}
---
apiVersion: v1
kind: Service
metadata: {<<: {namespace: sales}, name: explicit, namespace: default}
spec: {selector: {app: items}}
"#,
    )]);
    let graph = architecture::discover(&snapshot, architecture::providers(), Query::default())
        .unwrap()
        .map
        .unwrap();
    assert_eq!(graph.nodes.len(), 2);
    assert_eq!(graph.omissions, 2);
    assert_eq!(graph.links.len(), 1);
    assert_eq!(graph.links[0].from, "default/Service/explicit");
    assert_eq!(graph.links[0].to, "default/Pod/default-pod");
}

#[test]
fn compose_reports_the_effective_reference_without_disclosing_values() {
    let snapshot = capture(&[
        (
            "compose.yaml",
            "services:\n  api:\n    depends_on: [missing]\n    environment: [URL=http://worker, PLAIN=hello]\n  worker: {}",
        ),
        (
            "compose.dev.yml",
            r#"services:
  api:
    environment:
      URL: ${UNSET}
      DEST: ${PRIVATE}
      BAD: ${PORT:?invalid}
      BIG: ${LONG}${LONG}"#,
        ),
    ]);
    let base = snapshot.file_by_path("compose.yaml").unwrap();
    let overlay = snapshot.file_by_path("compose.dev.yml").unwrap();
    let bindings = format!(
        "PRIVATE=http://private-destination:8080/path?key=redacted\nLONG={}",
        "x".repeat(2500)
    );
    let view = architecture::discover(
        &snapshot,
        architecture::providers(),
        Query {
            scope: Some(base.id().as_str()),
            overlay: Some(overlay.id().as_str()),
            bindings: &bindings,
            ..Default::default()
        },
    )
    .unwrap();
    let json = serde_json::to_value(view).unwrap();
    let coverage = &json["coverage"];
    assert_eq!(coverage["missing_binding"]["count"], 1);
    let source = &coverage["missing_binding"]["locations"][0];
    assert_eq!(source["path"], overlay.path());
    assert_eq!(source["file"], overlay.id().as_str());
    assert_eq!(source["version"], overlay.version().as_str());
    assert_eq!(source["line"], 4);
    assert_eq!(coverage["unknown_destination"]["count"], 2);
    assert_eq!(
        coverage["unknown_destination"]["locations"][0]["path"],
        base.path()
    );
    assert_eq!(coverage["unknown_destination"]["locations"][1]["line"], 5);
    assert_eq!(
        coverage["unsupported_expression"]["locations"][0]["line"],
        6
    );
    assert_eq!(coverage["expansion_limit"]["locations"][0]["line"], 7);
    assert_eq!(coverage["non_address"]["count"], 1);
    assert_eq!(coverage["non_address"]["locations"][0]["setting"], "PLAIN");
    assert_eq!(json["workspace"], snapshot.workspace().as_str());
    assert_eq!(json["map"]["omissions"], 6);
    assert_eq!(json["map"]["unresolved"], 3);
    assert_eq!(json["map"]["links"], serde_json::json!([]));
    for secret in [
        "private-destination",
        "redacted",
        "hello",
        "PRIVATE",
        "xxxx",
    ] {
        assert!(!json.to_string().contains(secret));
    }
}

#[test]
fn coverage_remains_available_for_an_empty_graph_and_bounds_samples_per_reason() {
    let unsupported = "apiVersion: v1\nkind: ConfigMap\nmetadata: {name: unused}\n---\n".repeat(25);
    let big = "x".repeat(1024 * 1024 + 1);
    let snapshot = capture(&[
        ("k8s/big.yaml", &big),
        ("k8s/ignored.yaml", &unsupported),
        ("k8s/broken.yaml", "kind: ["),
        (
            "k8s/metadata.yaml",
            "apiVersion: v1\nkind: Pod\nmetadata: {name: \"bad name\"}",
        ),
    ]);
    let view =
        architecture::discover(&snapshot, architecture::providers(), Query::default()).unwrap();
    let json = serde_json::to_value(view).unwrap();
    let coverage = &json["coverage"];
    assert_eq!(json["map"]["nodes"], serde_json::json!({}));
    assert_eq!(coverage["file_size"]["count"], 1);
    assert_eq!(
        coverage["file_size"]["locations"][0]["path"],
        "k8s/big.yaml"
    );
    assert_eq!(coverage["invalid_yaml"]["count"], 1);
    assert_eq!(coverage["invalid_metadata"]["locations"][0]["line"], 3);
    assert_eq!(coverage["unsupported_resource"]["count"], 25);
    assert_eq!(
        coverage["unsupported_resource"]["locations"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
}

#[test]
fn conflicting_declarations_are_located_and_rejected_in_both_providers() {
    for files in [
        vec![("k8s/a.yaml", SERVICE), ("k8s/b.yaml", SERVICE)],
        vec![("compose.yaml", "services:\n  api: {}\n  api: {}")],
    ] {
        let snapshot = capture(&files);
        let view =
            architecture::discover(&snapshot, architecture::providers(), Query::default()).unwrap();
        let json = serde_json::to_value(view).unwrap();
        assert!(json["map"].is_null());
        assert!(json["error"].as_str().unwrap().contains("Duplicate"));
        let conflict = &json["coverage"]["conflicting_declarations"];
        assert_eq!(conflict["count"], 2);
        assert_eq!(conflict["locations"][0]["path"], files[0].0);
        assert_eq!(conflict["locations"][1]["path"], files.last().unwrap().0);
        assert_eq!(conflict["locations"][1]["line"], 3);
    }
}

#[test]
fn coverage_samples_must_match_the_capture_even_on_rejected_selections() {
    struct Faulty;
    impl Provider for Faulty {
        fn info(&self) -> Info {
            Modules.info()
        }
        fn scopes<'a>(&self, snapshot: &'a Snapshot) -> Vec<Scope<'a>> {
            Modules.scopes(snapshot)
        }
        fn discover(&self, input: Input<'_>) -> Result<Graph, Error> {
            let other = capture(&[("other.py", "pass")]);
            let reason = architecture::Reason::new("ignored", "Ignored", "Check source.");
            let file = input.scope.documents[0];
            match file.path() {
                "foreign.py" => input
                    .coverage
                    .record(reason, &other.documents()[0], Some(1)),
                "other.py" => input.coverage.record(reason, &other.documents()[0], None),
                "zero.py" => input.coverage.record(reason, file, Some(0)),
                _ => input.coverage.record(reason, file, Some(2)),
            }
            Err(Error::Data("Rejected"))
        }
    }
    for name in ["foreign.py", "other.py", "zero.py", "past.py"] {
        let snapshot = capture(&[(name, "different")]);
        assert!(
            matches!(
                architecture::discover(&snapshot, &[&Faulty], Query::default()),
                Err(Error::Invalid(_))
            ),
            "{name}"
        );
    }
}

#[test]
fn compose_rejections_report_the_correct_input_and_no_transient_source() {
    for (text, reason) in [
        ("services: [", "invalid_yaml"),
        ("key: value", "services_mapping"),
        (
            "services: {a: {environment: *merge}}",
            "unsupported_declaration",
        ),
        (&" ".repeat(1024 * 1024 + 1), "file_size"),
    ] {
        let snapshot = capture(&[
            ("compose.yaml", "services: {a: {}}"),
            ("compose.extra.yml", text),
        ]);
        let id = |name| snapshot.file_by_path(name).unwrap().id().as_str();
        let view = architecture::discover(
            &snapshot,
            architecture::providers(),
            Query {
                scope: Some(id("compose.yaml")),
                overlay: Some(id("compose.extra.yml")),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(view.map.is_none() && view.error.is_some());
        let coverage = serde_json::to_value(view.coverage).unwrap();
        assert_eq!(
            coverage[reason]["locations"][0]["path"], "compose.extra.yml",
            "{reason}"
        );
    }
    let snapshot = capture(&[("compose.yaml", "services: {a: {}}")]);
    let view = architecture::discover(
        &snapshot,
        architecture::providers(),
        Query {
            scope: Some(snapshot.documents()[0].id().as_str()),
            bindings: "SECRET=topsecret\nSECRET=second",
            ..Default::default()
        },
    )
    .unwrap();
    let json = serde_json::to_value(view).unwrap();
    assert_eq!(
        json["coverage"]["invalid_bindings"]["locations"],
        serde_json::json!([])
    );
    assert!(!json.to_string().contains("topsecret"));
}

#[test]
fn indirect_settings_and_unsupported_lists_explain_missing_addresses_without_guessing() {
    let snapshot = capture(&[
        (
            "compose.yaml",
            "services:\n  api:\n    env_file: private.env\n    environment: *alias",
        ),
        (
            "k8s/app.yaml",
            r#"apiVersion: v1
kind: Pod
metadata: {name: client}
spec:
  containers:
    - envFrom: [{secretRef: {name: sensitive}}]
      env: *alias
---
apiVersion: v1
kind: Service
metadata: {name: other}
spec:
  selector: {role: absent}
"#,
        ),
    ]);
    for (provider, field, line, count) in [
        ("compose", "unsupported_declaration", 4, 2),
        ("kubernetes", "unsupported_environment", 7, 3),
    ] {
        let view = architecture::discover(
            &snapshot,
            architecture::providers(),
            Query {
                provider: Some(provider),
                ..Default::default()
            },
        )
        .unwrap();
        let data = serde_json::to_value(&view.coverage).unwrap();
        assert_eq!(data["indirect_settings"]["count"], 1, "{provider}");
        assert_eq!(data[field]["locations"][0]["line"], line);
        if provider == "kubernetes" {
            assert_eq!(data["unmatched_selector"]["locations"][0]["line"], 13);
        }
        assert_eq!(view.coverage.total(), count);
        let graph = view.map.unwrap();
        assert!(graph.links.is_empty());
        assert_eq!(graph.omissions, count);
        assert!(!data.to_string().contains("private.env"));
        assert!(!data.to_string().contains("sensitive"));
    }
}

#[test]
fn rejected_graph_limits_locate_the_entry_beyond_the_allowance() {
    let mut compose = String::from("services:\n");
    let mut kube = String::new();
    for index in 0..513 {
        compose.push_str(&format!("  svc{index}: {{}}\n"));
        kube.push_str(&format!(
            "---\napiVersion: v1\nkind: Service\nmetadata: {{name: svc{index}}}\n"
        ));
    }
    for (path, text, line) in [
        ("compose.yaml", compose, 514),
        ("k8s/services.yaml", kube, 513 * 4),
    ] {
        let snapshot = capture(&[(path, &text)]);
        let view =
            architecture::discover(&snapshot, architecture::providers(), Query::default()).unwrap();
        assert!(view.map.is_none() && view.error.unwrap().contains("512"));
        let data = serde_json::to_value(view.coverage).unwrap();
        assert_eq!(data["graph_limit"]["locations"][0]["path"], path);
        assert_eq!(data["graph_limit"]["locations"][0]["line"], line);
    }
}

#[test]
fn coverage_counts_repeated_entries_once_per_reference_and_samples_distinct_lines() {
    let mut text =
        "services:\n  api:\n    environment: [ONE, TWO, THREE, FOUR, FIVE, RAW]\n  worker: {}\n#"
            .to_string();
    text.push_str(&" ".repeat(1024 * 1024 - text.len()));
    let snapshot = capture(&[("compose.yaml", &text)]);
    let view = architecture::discover(
        &snapshot,
        architecture::providers(),
        Query {
            scope: Some(snapshot.documents()[0].id().as_str()),
            bindings: "ONE=${NOT_GIVEN}\nTWO=${ONE:-worker:9000}\n\
                       THREE=${BAD:?unsupported}\nRAW='worker:9090'",
            ..Query::default()
        },
    )
    .unwrap();
    let data = serde_json::to_value(view.coverage).unwrap();
    assert_eq!(data["missing_binding"]["count"], 4);
    assert_eq!(
        data["missing_binding"]["locations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(data["unsupported_expression"]["count"], 1);
    let graph = view.map.unwrap();
    assert_eq!(graph.links.len(), 1);
    assert_eq!(graph.links[0].label, "RAW");
    assert_eq!(graph.omissions, 5);
    assert_eq!(graph.unresolved, 5);
}

#[test]
fn indirect_settings_count_entries_and_sample_their_lines_in_both_providers() {
    for (path, text, expected_lines) in [
        (
            "compose.yaml",
            r#"services:
  api:
    env_file:
      - private-one
      - path: private-two
        required: false
"#,
            [4, 5],
        ),
        (
            "k8s/app.yaml",
            r#"apiVersion: v1
kind: Pod
metadata: {name: api}
spec:
  containers:
    - envFrom:
        - secretRef: {name: private-one}
        - configMapRef: {name: private-two}
"#,
            [7, 8],
        ),
    ] {
        let snapshot = capture(&[(path, text)]);
        let view =
            architecture::discover(&snapshot, architecture::providers(), Query::default()).unwrap();
        let coverage = serde_json::to_value(&view.coverage).unwrap();
        let group = &coverage["indirect_settings"];
        assert_eq!(group["count"], 2, "{path}");
        assert_eq!(view.map.unwrap().omissions, 2);
        assert!(!coverage.to_string().contains("private-"));
        for (i, line) in expected_lines.into_iter().enumerate() {
            assert_eq!(group["locations"][i]["path"], path);
            assert_eq!(group["locations"][i]["line"], line);
        }
    }
}

#[test]
fn empty_and_inline_indirect_settings_lists_have_exact_counts() {
    for (path, text, names) in [
        (
            "compose.yaml",
            "services:\n  api:\n    env_file: []",
            "[a.env, b.env]",
        ),
        (
            "k8s/app.yaml",
            "apiVersion: v1\nkind: Pod\nmetadata: {name: api}\nspec:\n  containers:\n    - envFrom: []",
            "[{secretRef: {name: a}}, {configMapRef: {name: b}}]",
        ),
    ] {
        let snapshot = capture(&[(path, text)]);
        let view =
            architecture::discover(&snapshot, architecture::providers(), Query::default()).unwrap();
        assert_eq!(view.coverage.total(), 0, "{path}");
        assert_eq!(view.map.unwrap().omissions, 0);
        let snapshot = capture(&[(path, &text.replace("[]", names))]);
        let view =
            architecture::discover(&snapshot, architecture::providers(), Query::default()).unwrap();
        assert_eq!(view.map.unwrap().omissions, 2);
        let coverage = serde_json::to_value(view.coverage).unwrap();
        assert_eq!(coverage["indirect_settings"]["count"], 2);
        assert_eq!(
            coverage["indirect_settings"]["locations"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
}

#[test]
fn unsupported_pass_through_names_are_distinct_from_missing_bindings_and_explicit_values() {
    let snapshot = capture(&[(
        "compose.yaml",
        r#"services:
  api:
    environment:
      - SERVICE-URL
      - 5HOST
      - SERVICE.URL
      - API_URL
      - OTHER-URL=http://worker
      - _BACKEND2
  second:
    environment: {OTHER.HOST: null, TARGET-URL: "${SERVICE}"}
  worker: {}"#,
    )]);
    let view = architecture::discover(
        &snapshot,
        architecture::providers(),
        Query {
            scope: Some(snapshot.documents()[0].id().as_str()),
            bindings: "SERVICE=http://worker\n_BACKEND2=http://worker",
            ..Default::default()
        },
    )
    .unwrap();
    let graph = view.map.unwrap();
    assert_eq!(graph.omissions, 5);
    assert_eq!(graph.unresolved, 5);
    assert_eq!(graph.links.len(), 3);
    let reasons = serde_json::to_value(view.coverage).unwrap();
    assert_eq!(reasons["unsupported_binding_name"]["count"], 4);
    assert_eq!(
        reasons["unsupported_binding_name"]["locations"][0]["line"],
        4
    );
    assert_eq!(reasons["missing_binding"]["count"], 1);
    assert_eq!(reasons["missing_binding"]["locations"][0]["line"], 7);
}

#[test]
fn compose_prerequisites_require_literal_service_keys_before_destination_lookup() {
    let snapshot = capture(&[(
        "compose.yaml",
        r#"x-deps: &shared
  worker: {condition: service_started}
services:
  api:
    depends_on:
      <<: *shared
      worker: {condition: service_started}
  consumer:
    depends_on:
      - "${TARGET}"
      - other-unavailable
      - db.cache
  worker: {}
  db.cache: {}"#,
    )]);
    let view = architecture::discover(
        &snapshot,
        architecture::providers(),
        Query {
            scope: Some(snapshot.documents()[0].id().as_str()),
            bindings: "TARGET=worker",
            ..Default::default()
        },
    )
    .unwrap();
    let graph = view.map.unwrap();
    assert_eq!(
        graph
            .links
            .iter()
            .map(|link| link.to.as_str())
            .collect::<Vec<_>>(),
        ["worker", "db.cache"]
    );
    assert_eq!(graph.omissions, 3);
    let coverage = serde_json::to_value(view.coverage).unwrap();
    let unsupported = &coverage["unsupported_declaration"];
    assert_eq!(unsupported["count"], 2);
    assert_eq!(unsupported["locations"][0]["line"], 6);
    assert_eq!(unsupported["locations"][1]["line"], 10);
    assert_eq!(coverage["unknown_destination"]["count"], 1);
    assert_eq!(coverage["unknown_destination"]["locations"][0]["line"], 11);
}

#[path = "architecture/scale.rs"]
mod scale;

#[path = "architecture/discovery.rs"]
mod discovery;
#[path = "architecture/source_http.rs"]
mod source_http;
