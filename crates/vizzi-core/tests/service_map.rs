//! Declaration-based service discovery crosses implementation boundaries.
use vizzi_core::{
    policy::{Classification, PolicyConfig, SourcePolicy},
    service_map::compose,
};

#[test]
fn capture_selects_compose_variants_without_opening_environment_files() {
    let config = PolicyConfig {
        exclusions: vec!["private".into()],
        ..Default::default()
    };
    for languages in [vec![], vec!["go".to_string(), "python".to_string()]] {
        let policy = SourcePolicy::new(config.clone(), languages).unwrap();
        for path in [
            "compose.yml",
            "x/compose.full.yaml",
            "a/docker-compose.yaml",
            "docker-compose.dev.yml",
        ] {
            assert!(
                matches!(policy.classify(path).unwrap(),
                Some(Classification::SourceOnly {language: Some(name), ..}) if name == "yaml"),
                "{path}"
            );
        }
        for path in [
            "private/compose.yml",
            "node_modules/a/compose.yaml",
            ".env",
            "a/settings.yaml",
            "compose.txt",
            "decompose.yml",
            "compose-.yaml",
            "composer.yaml",
        ] {
            assert_eq!(policy.classify(path).unwrap(), None, "{path}");
        }
    }
}

#[test]
fn preserves_direction_kind_and_evidence_without_copying_values() {
    let map = compose(
        r#"services:
  web:
    build: ./frontend-go
    environment:
      ORDERS_URL: "http://orders:5000/v2?token=secret"
      DB: 'postgres://user:secret@orders:5432/db'
    depends_on: [orders, "queue"]
  'orders':
    build: ./orders-python
    depends_on:
      queue:
        condition: service_healthy
    environment:
      - KAFKA_ADDR=queue:9092
  queue: {}
"#,
    )
    .unwrap();
    assert_eq!(map.services["orders"], 8);
    assert_eq!(map.services["web"], 2);
    assert_eq!(map.services["queue"], 15);
    let facts: Vec<_> = map
        .links
        .iter()
        .map(|l| (l.from.as_str(), l.to.as_str(), l.line, l.setting.as_deref()))
        .collect();
    assert_eq!(
        facts,
        [
            ("web", "orders", 5, Some("ORDERS_URL")),
            ("web", "orders", 7, None),
            ("web", "queue", 7, None),
            ("orders", "queue", 11, None),
            ("orders", "queue", 14, Some("KAFKA_ADDR"))
        ]
    );
    assert!(!serde_json::to_string(&map).unwrap().contains("secret"));
}

#[test]
fn keeps_omissions_visible_and_never_joins_an_unbound_host() {
    let map = compose(
        r#"services:
  api:
    depends_on:
      - absent
    environment:
      - PEER=http://db.example.net:8000
      - DB_URL=http://${HOST}:8090
      - RAW=db
      - PASSTHROUGH
      - X=https://db:443/path
  db: {}
  worker:
    extends: {file: compose.yaml, service: api}
"#,
    )
    .unwrap();
    assert_eq!(map.links.len(), 1);
    assert_eq!(map.links[0].line, 10);
    assert_eq!(map.links[0].to, "db");
    assert!(map.omissions > 0);
}

#[test]
fn rejects_ambiguous_service_definitions_and_broken_files() {
    for bad in [
        "",
        "services: [",
        "services: {a: {}, a: {}}",
        "services: [a,b]",
        "services: {a: {}}\n---\nservices: {b: {}}",
        "services: {x: {}}\nservices: {y: {}}",
    ] {
        assert!(compose(bad).is_err(), "{bad}");
    }
}

#[test]
fn missing_implicit_and_unsupported_entries_do_not_become_edges() {
    let map = compose(
        r#"include: other.yaml
services:
  api: &api
    depends_on: # no value here
    environment: *vars
  worker:
    <<: *api
  external: *api
  "bad name": {}
  db: {environment: {ADDR: 'api:9000', UNUSED: 'raw'}}
"#,
    )
    .unwrap();
    assert_eq!(map.services.len(), 4);
    assert_eq!(map.omissions, 7);
    assert_eq!(map.links.len(), 1);
    assert_eq!(map.links[0].from, "db");
    assert_eq!(map.links[0].to, "api");
}

#[test]
fn one_mib_limit_is_inclusive() {
    let mut input = String::from("services: {web: {}}\n#");
    input.push_str(&"x".repeat(1_048_576 - input.len()));
    assert_eq!(compose(&input).unwrap().services["web"], 1);
    input.push('x');
    assert!(compose(&input).is_err());
}

#[test]
fn large_projections_are_refused_instead_of_silently_truncated() {
    let mut roles = "services:\n".to_string();
    for n in 0..512 {
        roles.push_str(&format!("  s{n}: {{}}\n"));
    }
    assert_eq!(compose(&roles).unwrap().services.len(), 512);
    roles.push_str("  extra: {}\n");
    assert!(compose(&roles).is_err());
    let mut links = String::from("services:\n  sink: {}\n  caller:\n    environment:\n");
    for n in 0..4096 {
        links.push_str(&format!("      - DEST_{n}=sink:80\n"));
    }
    assert_eq!(compose(&links).unwrap().links.len(), 4096);
    links.push_str("      - TOO_MANY=sink:80\n");
    assert!(compose(&links).is_err());
}

#[test]
fn accepts_leading_underscores_and_skips_escaped_urls() {
    let map = compose(
        r#"services:
  _worker:
    environment:
      DIRECT: "http://store/items"
      ESCAPED: "http://store/items\nother"
  store: {}
"#,
    )
    .unwrap();
    assert_eq!(map.services["_worker"], 2);
    assert_eq!(map.links.len(), 1);
    assert_eq!(map.links[0].from, "_worker");
    assert_eq!(map.links[0].setting.as_deref(), Some("DIRECT"));
    assert_eq!(map.omissions, 1);
}
