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
        graph.connect(
            files[0].path(),
            files[1].path(),
            "imports",
            "source import",
            files[0],
            1,
        )?;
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
    let graph = architecture::discover(&src, architecture::providers(), Query::default())
        .unwrap()
        .map
        .unwrap();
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
    for broken in ["source", "from", "to", "node", "version", "kind"] {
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
    let graph = architecture::discover(&snapshot, architecture::providers(), Query::default())
        .unwrap()
        .map
        .unwrap();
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
    let graph = architecture::discover(&snapshot, architecture::providers(), Query::default())
        .unwrap()
        .map
        .unwrap();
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
