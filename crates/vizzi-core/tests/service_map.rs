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

use vizzi_core::service_map::configured;

#[test]
fn one_overlay_joins_new_roles_and_replaces_addresses_by_setting_name() {
    let base = r#"services:
  go:
    depends_on: [python, queue]
    environment:
      DB: postgres://old:123
      API: "http://old:8080"
      UNCHANGED: queue:9092
  python: {}
  old: {}
"#;
    let extra = r#"services:
  go:
    environment:
      - DB=postgres://python:5432
      - API=${MISSING}
    depends_on: {python: {condition: service_healthy}}
  queue:
    environment: [TARGET=python:3000]
"#;
    let map = configured(base, Some(extra), "").unwrap();
    assert_eq!(map.services.len(), 4);
    assert_eq!(map.services["go"], 2);
    assert_eq!(map.services["queue"], 7);
    assert_eq!(map.overlay_services.iter().collect::<Vec<_>>(), ["queue"]);
    let links: Vec<_> = map
        .links
        .iter()
        .map(|link| {
            (
                link.from.as_str(),
                link.to.as_str(),
                link.overlay,
                link.line,
                link.setting.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        links,
        [
            ("go", "queue", false, 3, None),
            ("go", "queue", false, 7, Some("UNCHANGED")),
            ("go", "python", true, 4, Some("DB")),
            ("go", "python", true, 6, None),
            ("queue", "python", true, 8, Some("TARGET")),
        ]
    );
    assert_eq!(map.unresolved, 1);
}

#[test]
fn explicit_inputs_resolve_passthrough_and_inline_addresses_with_line_provenance() {
    let text = r#"services:
  frontend:
    environment:
      - EMAIL_ADDR
      - CART=http://$HOST:${PORT}/cart?secret=${TOKEN}
      - BROKER=${BROKER:-kafka:9092}
      - NOT_BOUND=${UNKNOWN}
  email: {}
  cart: {}
  kafka: {}
  payments:
    environment: {EMAIL_ADDR: null, OTHER: "${EMPTY-default}:123"}
  default: {}
"#;
    let env = "# local fixture\nPORT=9000\nEMAIL_ADDR=\"http://email:${PORT}\" # mail\nHOST=cart\nTOKEN=confidential\nEMPTY=\n";
    let map = configured(text, None, env).unwrap();
    let links: Vec<_> = map
        .links
        .iter()
        .map(|l| (l.to.as_str(), l.variable_lines.as_slice(), l.used_default))
        .collect();
    assert_eq!(
        links,
        [
            ("email", &[2, 3][..], false),
            ("cart", &[2, 4, 5][..], false),
            ("kafka", &[][..], true),
            ("email", &[2, 3][..], false),
        ]
    );
    assert_eq!(map.unresolved, 1);
    assert!(
        !serde_json::to_string(&map)
            .unwrap()
            .contains("confidential")
    );
    let base = compose(text).unwrap();
    assert_eq!(base.links.len(), 2);
    assert!(base.links.iter().all(|l| l.used_default));
}

#[test]
fn environment_never_uses_ambient_values_or_guesses_at_unsupported_inputs() {
    let input = r#"services:
  caller:
    environment:
      - NO_PORT=${HOST}:${PORT}
      - SINGLE
      - ESCAPED=$${HOST}:80
      - FORWARD
      - MISSING=${UNSET}:80
      - DEFAULT=${EMPTY:-service}:80
  service: {}
"#;
    let vars =
        "HOST=service\nPORT=8080\nSINGLE='$HOST:80'\nFORWARD=$LATER:80\nLATER=service\nEMPTY=\n";
    let map = configured(input, None, vars).unwrap();
    assert_eq!(map.links.len(), 2);
    assert_eq!(map.links[0].setting.as_deref(), Some("NO_PORT"));
    assert_eq!(map.links[1].setting.as_deref(), Some("DEFAULT"));
    assert!(map.links[1].used_default);
    assert_eq!(map.links[1].variable_lines, [6]);
    for invalid in [
        "not an assignment",
        "TOKEN='multiline\nvalue'",
        "A=first\nA=second",
    ] {
        assert!(configured(input, None, invalid).is_err());
    }
    assert!(
        configured(
            input,
            Some("services: {caller: {environment: !reset []}}"),
            vars
        )
        .is_err()
    );
    assert!(configured(input, Some("services: {caller: *alias}"), vars).is_err());
    assert!(configured(input, None, &"A".repeat(262145)).is_err());
}

#[test]
fn defaults_are_traced_and_unsupported_expressions_stay_unresolved() {
    let input = r#"services:
  api:
    environment:
      - _SERVICE
      - LITERAL
      - ALT=http://${UNSET:-$NAME}/path
      - INVALID=${1HOST:-db}:5000
      - BARE=http://$_NAME/test
  db: {}
"#;
    let vars = "export _NAME=db # local\n_SERVICE=${EMPTY:-db}:2000\nLITERAL='db:123'\n";
    let map = configured(input, None, vars).unwrap();
    assert_eq!(map.links.len(), 3);
    assert_eq!(map.links[0].setting.as_deref(), Some("_SERVICE"));
    assert!(map.links[0].used_default);
    assert_eq!(map.links[1].variable_lines, [3]);
    assert_eq!(map.links[2].variable_lines, [1]);
    for bad in [
        "1HOST=x",
        "A-B=y",
        "_X='v' extra",
        r#"KEY="a\tb""#,
        r#"X='v\'"#,
    ] {
        assert!(configured(input, None, bad).is_err(), "{bad}");
    }
}

#[test]
fn expansion_and_input_allowances_are_inclusive() {
    let input = "services: {api: {environment: [ENDPOINT]}, db: {}}";
    let mut padded = "ENDPOINT=db:80\n#".to_string();
    padded.push_str(&"a".repeat(262144 - padded.len()));
    assert_eq!(configured(input, None, &padded).unwrap().links.len(), 1);
    padded.push('x');
    assert!(configured(input, None, &padded).is_err());
    let mut vars = "V0=db:80\n".to_string();
    for i in 1..64 {
        vars.push_str(&format!("V{i}=$V{}\n", i - 1));
    }
    assert!(configured(input, None, &vars).is_ok());
    vars.push_str("ENDPOINT=$V63\n");
    assert!(configured(input, None, &vars).is_err());
    let mut expanded = format!("V0='{}'\n", "x".repeat(4096));
    for i in 1..256 {
        expanded.push_str(&format!("V{i}=$V0\n"));
    }
    assert!(configured(input, None, &expanded).is_ok());
    expanded.push_str("EXTRA=y\n");
    assert!(configured(input, None, &expanded).is_err());
    assert!(configured(input, None, &format!("LONG='{}'", "x".repeat(4097))).is_err());
}

#[test]
fn unresolved_and_over_budget_interpolation_are_counted_without_guessing() {
    let mut input = "services:\n  db: {}\n  api:\n    environment:\n      - MISSING\n      - DYNAMIC=http://db/${MISS:-$DYNAMIC}\n      - LONG=http://db/".to_owned();
    let mut bindings = String::new();
    for i in 0..65 {
        bindings.push_str(&format!("P{i}=x\n"));
        input.push_str(&format!("${{P{i}}}"));
    }
    let map = configured(&input, None, &bindings).unwrap();
    assert!(map.links.is_empty());
    assert_eq!(map.omissions, 3);
    assert_eq!(map.unresolved, 3);
}

#[test]
fn bare_environment_names_are_not_fallback_expressions() {
    let result = configured(
        r#"services:
  api:
    environment: [SERVICE-URL, SERVICE, "OTHER=${MISSING-http://db}"]
  db: {}
"#,
        None,
        "SERVICE=http://db",
    )
    .unwrap();
    assert_eq!(
        result
            .links
            .iter()
            .map(|l| l.setting.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["SERVICE", "OTHER"]
    );
    assert_eq!(result.links[0].variable_lines, [1]);
    assert!(result.links[1].used_default);
    assert_eq!(result.unresolved, 1);
}
