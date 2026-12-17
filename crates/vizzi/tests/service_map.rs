//! Service map reads are scoped to one retained capture and one selected descriptor.
use serde_json::Value;
use std::{fs, sync::Arc};
use vizzi::{application::Application, cache::Cache, engine::Engine, server, source::Directory};

#[tokio::test]
async fn service_map_uses_only_the_requested_capture_and_file() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let file = root.path().join("compose.yaml");
    fs::write(
        &file,
        "services:\n  frontend: {depends_on: [orders]}\n  orders: {}\n",
    )
    .unwrap();
    fs::write(root.path().join("docker-compose.dev.yml"), "services: [").unwrap();
    fs::write(root.path().join("web.py"), "pass").unwrap();
    let mut boundary = String::from("services: {at_limit: {}}\n#");
    boundary.push_str(&"x".repeat(1_048_576 - boundary.len()));
    fs::write(root.path().join("compose.boundary.yaml"), &boundary).unwrap();
    boundary.push('x');
    fs::write(root.path().join("compose.large.yaml"), boundary).unwrap();
    let engine = Engine::new(
        Directory::open(root.path()).unwrap(),
        Cache::new(cache.path().join("analysis")),
        1,
    )
    .unwrap();
    let app = Arc::new(Application::new("maps".into()).unwrap());
    app.publish(
        app.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    let capture = app.snapshot().unwrap();
    let doc = |name| capture.file_by_path(name).unwrap();
    let uri = format!("/api/service-map?snapshot={}", capture.id().as_str());
    let request = async |query: &str| {
        server::diagnostic(server::router(app.clone()), Value::Null, query)
            .await
            .unwrap()
    };
    fs::write(file, "services: {changed: {}}").unwrap();
    let response = request(&uri).await;
    assert_eq!(response.status, 200);
    let body: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(body["snapshot"], capture.id().as_str());
    assert!(body.get("coverage").is_none(), "legacy Compose response");
    assert_eq!(body["files"].as_array().unwrap().len(), 4);
    assert_eq!(
        body["selected"]["version"],
        doc("compose.yaml").version().as_str()
    );
    assert_eq!(body["map"]["links"][0]["to"], "orders");
    assert_eq!(body["map"]["links"][0]["line"], 2);
    let invalid = request(&format!(
        "{uri}&file={}",
        doc("docker-compose.dev.yml").id().as_str()
    ))
    .await;
    let invalid: Value = serde_json::from_str(&invalid.body).unwrap();
    assert!(invalid["error"].is_string());
    assert!(invalid["map"].is_null());
    for (filename, admitted) in [
        ("compose.boundary.yaml", true),
        ("compose.large.yaml", false),
    ] {
        let response = request(&format!("{uri}&file={}", doc(filename).id().as_str())).await;
        assert_eq!(response.status, 200);
        let body: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(body["error"].is_null(), admitted);
        assert_eq!(body["map"]["services"]["at_limit"].is_number(), admitted);
        let response = request(&format!(
            "{uri}&file={}&overlay={}",
            doc("compose.yaml").id().as_str(),
            doc(filename).id().as_str()
        ))
        .await;
        assert_eq!(response.status, 200);
        let body: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(body["error"].is_null(), admitted);
        assert_eq!(body["map"]["services"]["at_limit"].is_number(), admitted);
    }
    assert_eq!(
        request(&format!("{uri}&file={}", doc("web.py").id().as_str()))
            .await
            .status,
        404
    );
    assert_eq!(
        request("/api/service-map?snapshot=unknown").await.status,
        409
    );
}

#[tokio::test]
async fn explicitly_selected_bindings_are_request_local_and_overlay_is_capture_bound() {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use tower::ServiceExt;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("compose.yaml"),
        "services: {api: {environment: [DEST]}}",
    )
    .unwrap();
    fs::write(
        root.path().join("compose.extra.yaml"),
        "services: {queue: {}, worker: {depends_on: [api]}}",
    )
    .unwrap();
    fs::write(root.path().join(".env"), "DEST=queue:123").unwrap();
    let engine = Engine::new(
        Directory::open(root.path()).unwrap(),
        Cache::new(cache.path().join("cache")),
        1,
    )
    .unwrap();
    let app = Arc::new(Application::new("config".into()).unwrap());
    app.publish(
        app.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    let snapshot = app.snapshot().unwrap();
    let id = |path| snapshot.file_by_path(path).unwrap().id().as_str();
    let uri = format!(
        "/api/service-map?snapshot={}&file={}&overlay={}",
        snapshot.id().as_str(),
        id("compose.yaml"),
        id("compose.extra.yaml")
    );
    fs::write(
        root.path().join("compose.extra.yaml"),
        "services: {different: {}}",
    )
    .unwrap();
    let post = async |data: String| {
        server::router(app.clone())
            .oneshot(Request::post(&uri).body(Body::from(data)).unwrap())
            .await
            .unwrap()
    };
    let response =
        post("DEST=http://queue:9080/path?token=sensitive\nPRIVATE=sensitive".into()).await;
    assert_eq!(response.status(), 200);
    let data = to_bytes(response.into_body(), 8192).await.unwrap();
    assert!(!std::str::from_utf8(&data).unwrap().contains("sensitive"));
    let body: Value = serde_json::from_slice(&data).unwrap();
    assert_eq!(body["map"]["links"][0]["to"], "queue");
    assert_eq!(body["map"]["links"][0]["variable_lines"][0], 1);
    assert_eq!(body["map"]["links"][1]["overlay"], true);
    assert_eq!(body["overlay"]["file"], id("compose.extra.yaml"));
    let again = server::diagnostic(server::router(app.clone()), Value::Null, &uri)
        .await
        .unwrap();
    let body: Value = serde_json::from_str(&again.body).unwrap();
    assert_eq!(body["map"]["links"].as_array().unwrap().len(), 1);
    assert_eq!(body["map"]["unresolved"], 1);
    let modern = format!("{uri}&provider=compose");
    let with_secret = server::router(app.clone())
        .oneshot(
            Request::post(&modern)
                .body(Body::from(
                    "DEST=https://private.unknown:443/path?token=credential",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(with_secret.status(), 200);
    let bytes = to_bytes(with_secret.into_body(), 8192).await.unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    assert!(!text.contains("private.unknown") && !text.contains("credential"));
    let data: Value = serde_json::from_slice(&bytes).unwrap();
    let site = &data["coverage"]["unknown_destination"]["locations"][0];
    assert_eq!(site["file"], id("compose.yaml"));
    assert_eq!(site["line"], 1);
    let again = server::diagnostic(server::router(app.clone()), Value::Null, &modern)
        .await
        .unwrap();
    let again: Value = serde_json::from_str(&again.body).unwrap();
    assert_eq!(again["coverage"]["missing_binding"]["count"], 1);
    assert!(again["coverage"].get("unknown_destination").is_none());
    assert_eq!(post("a".repeat(262145)).await.status(), 413);
    let implicit = format!("/api/service-map?snapshot={}", snapshot.id().as_str());
    let response = server::router(app.clone())
        .oneshot(
            Request::post(&implicit)
                .body(Body::from("DEST=queue:80"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    assert_eq!(
        server::diagnostic(
            server::router(app.clone()),
            Value::Null,
            &format!("{implicit}&overlay={}", id("compose.extra.yaml"))
        )
        .await
        .unwrap()
        .status,
        400
    );
    for (overlay, status) in [(id("compose.yaml"), 400), ("absent", 404)] {
        let invalid = uri.replace(id("compose.extra.yaml"), overlay);
        assert_eq!(
            server::diagnostic(server::router(app.clone()), Value::Null, &invalid)
                .await
                .unwrap()
                .status,
            status
        );
    }
}

#[tokio::test]
async fn operation_search_preserves_each_capture_and_cannot_escape_it() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("caller")).unwrap();
    fs::create_dir(root.path().join("worker")).unwrap();
    fs::write(root.path().join("compose.yaml"),"services:\n  web: {build: ./caller, environment: [PEER=http://svc:9000]}\n  svc: {build: ./worker}").unwrap();
    fs::write(
        root.path().join("caller/index.ts"),
        "fetch(process.env.PEER + '/feed');",
    )
    .unwrap();
    let handler = root.path().join("worker/endpoint.py");
    fs::write(&handler, "@app.get('/feed')\ndef send(): return []").unwrap();
    let engine = Engine::new(
        Directory::open(root.path()).unwrap(),
        Cache::new(cache.path().join("analysis")),
        1,
    )
    .unwrap();
    let app = Arc::new(Application::new("operations".into()).unwrap());
    app.publish(
        app.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    let snapshot = app.snapshot().unwrap();
    let request = async |uri: &str| {
        server::diagnostic(server::router(app.clone()), Value::Null, uri)
            .await
            .unwrap()
    };
    let url = format!("/api/service-map?snapshot={}", snapshot.id().as_str());
    let body: Value = serde_json::from_str(&request(&url).await.body).unwrap();
    assert_eq!(body["map"]["source_roots"]["web"], "caller");
    assert_eq!(body["map"]["source_roots"]["svc"], "worker");
    let query = format!(
        "/api/service-map/code?snapshot={}&from_root=caller&to_root=worker&host=svc&setting=PEER",
        snapshot.id().as_str()
    );
    fs::write(handler, "def changed(): pass").unwrap();
    let response = request(&query).await;
    assert_eq!(response.status, 200);
    let data: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(data["snapshot"], snapshot.id().as_str());
    let hit = &data["matches"][0];
    assert_eq!(hit["operation"], "GET /feed");
    assert_eq!(
        hit["client"]["file"],
        snapshot
            .file_by_path("caller/index.ts")
            .unwrap()
            .id()
            .as_str()
    );
    assert_eq!(
        hit["server"]["version"],
        snapshot
            .file_by_path("worker/endpoint.py")
            .unwrap()
            .version()
            .as_str()
    );
    assert_eq!(
        request(&query.replace("worker", "../worker")).await.status,
        400
    );
    assert_eq!(
        request(&query.replace(snapshot.id().as_str(), "expired"))
            .await
            .status,
        409
    );
}

#[tokio::test]
async fn discovery_uses_only_registered_scopes_from_one_capture() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("k8s")).unwrap();
    let svc = root.path().join("k8s/item.yaml");
    fs::write(
        &svc,
        "apiVersion: v1\nkind: Service\nmetadata: {name: data}\nspec: {selector: {pool: store}}\n",
    )
    .unwrap();
    fs::write(
        root.path().join("k8s/pod.yaml"),
        "apiVersion: v1\nkind: Pod\nmetadata: {name: data, labels: {pool: store}}\n",
    )
    .unwrap();
    let engine = Engine::new(
        Directory::open(root.path()).unwrap(),
        Cache::new(cache.path().join("analysis")),
        1,
    )
    .unwrap();
    let app = Arc::new(Application::new("maps".into()).unwrap());
    app.publish(
        app.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    let snapshot = app.snapshot().unwrap();
    let request = async |query: &str| {
        server::diagnostic(
            server::router(app.clone()),
            Value::Null,
            &format!(
                "/api/service-map?snapshot={}&{query}",
                snapshot.id().as_str()
            ),
        )
        .await
        .unwrap()
    };
    fs::write(svc, "changed: true").unwrap();
    let response = request("provider=auto").await;
    assert_eq!(response.status, 200);
    let data: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(data["provider"], "kubernetes");
    assert_eq!(data["selected"]["id"], "k8s");
    assert_eq!(
        data["map"]["nodes"]["default/Service/data"]["source"]["path"],
        "k8s/item.yaml"
    );
    let link = &data["map"]["links"][0];
    assert_eq!(link["kind"], "selector");
    assert_eq!(link["source"]["line"], 4);
    assert_eq!(link["target"]["line"], 3);
    assert_eq!(
        link["target"]["version"],
        snapshot
            .file_by_path("k8s/pod.yaml")
            .unwrap()
            .version()
            .as_str()
    );
    assert_eq!(
        request("provider=kubernetes&file=missing").await.status,
        404
    );
    assert_eq!(request("provider=missing").await.status, 404);
    assert_eq!(
        request("provider=kubernetes&file=k8s&overlay=other")
            .await
            .status,
        400
    );
    let empty = request("provider=compose").await;
    let data: Value = serde_json::from_str(&empty.body).unwrap();
    assert!(data["map"].is_null() && data["selected"].is_null());
    assert_eq!(data["scopes"], serde_json::json!([]));
}

#[tokio::test]
async fn implementation_selection_uses_the_requested_capture_without_a_deployment() {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::json;
    use tower::ServiceExt;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let file = root.path().join("run.go");
    fs::write(&file, "package main\nfunc main() {}\nfunc charge() {}").unwrap();
    let engine = Engine::new(
        Directory::open(root.path()).unwrap(),
        Cache::new(cache.path().join("analysis")),
        1,
    )
    .unwrap();
    let app = Arc::new(Application::new("implementation".into()).unwrap());
    app.publish(
        app.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    let snapshot = app.snapshot().unwrap();
    let id = snapshot.id();
    let doc = snapshot.file_by_path("run.go").unwrap();
    fs::write(file, "package other\nfunc unrelated() {}").unwrap();
    let request = async |body: Value| {
        server::router(app.clone())
            .oneshot(
                Request::post("/api/architecture/sources")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap()
    };
    let response = request(json!({"snapshot":id,"kind":"declarations","filter":"charge"})).await;
    assert_eq!(response.status(), 200);
    let page: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(page["snapshot"], id.as_str());
    assert_eq!(page["matching"], 1);
    let row = &page["items"][0];
    assert_eq!(row["name"], "charge");
    assert_eq!(row["path"], "run.go");
    assert_eq!(row["line"], 3);
    assert_eq!(row["version"], doc.version().as_str());
    assert_eq!(row["file"], doc.id().as_str());
    assert_eq!(
        request(json!({"snapshot":"expired","kind":"folders"}))
            .await
            .status(),
        409
    );
    assert_eq!(
        request(
            json!({"snapshot":id,"kind":"files","roots":[{"file":doc.id(),"version":"other"}]})
        )
        .await
        .status(),
        400
    );
    assert_eq!(
        request(json!({"snapshot":id,"kind":"targets","roots":[{"folder":"../other"}]}))
            .await
            .status(),
        400
    );
}

#[tokio::test]
async fn component_map_and_evidence_are_bound_to_the_same_capture_and_selection() {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::json;
    use tower::ServiceExt;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("commands.py"),
        "def run():\n    handle()\ndef handle(): pass",
    )
    .unwrap();
    let engine = Engine::new(
        Directory::open(root.path()).unwrap(),
        Cache::new(cache.path().join("analysis")),
        1,
    )
    .unwrap();
    let app = Arc::new(Application::new("components".into()).unwrap());
    app.publish(
        app.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    let snapshot = app.snapshot().unwrap();
    let router = server::router(app.clone());
    let request = async |query: Value| {
        let response = router
            .clone()
            .oneshot(
                Request::post("/api/architecture/components")
                    .header("content-type", "application/json")
                    .body(Body::from(query.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), 16384).await.unwrap();
        (
            status,
            serde_json::from_slice::<Value>(&bytes).unwrap_or_default(),
        )
    };
    let mut query = json!({"snapshot":snapshot.id(),"roots":[{"folder":"."}]});
    let (status, overview) = request(query.clone()).await;
    assert_eq!(status, 200);
    assert_eq!(overview["groups"][0]["declarations"], 2);
    assert_eq!(overview["edges"][0]["count"], 1);
    fs::write(root.path().join("commands.py"), "").unwrap();
    query["detail"] = json!({"kind":"occurrences","index":0});
    let (status, details) = request(query.clone()).await;
    assert_eq!(status, 200);
    assert_eq!(details["snapshot"], snapshot.id().as_str());
    assert_eq!(details["items"][0]["source"]["line"], 2);
    assert_eq!(details["items"][0]["target"]["line"], 3);
    let member = &details["items"][0]["target"];
    let mut grouped = query.clone();
    grouped["responsibilities"] = json!([{
        "name":"Storage","shared":true,
        "members":[{"file":member["file"],"version":member["version"],"entity":member["entity"]}]
    }]);
    let (status, regrouped) = request(grouped.clone()).await;
    assert_eq!(status, 200);
    assert_eq!(regrouped["items"], details["items"]);
    grouped["detail"] = Value::Null;
    let (status, regrouped) = request(grouped.clone()).await;
    assert_eq!(status, 200);
    assert_eq!(regrouped["groups"][0]["basis"], "shared");
    assert_eq!(regrouped["edges"][0]["to"], 0);
    grouped["responsibilities"][0]["members"][0]["version"] = json!("wrong");
    assert_eq!(request(grouped).await.0, 400);
    query["detail"] = Value::Null;
    assert_eq!(request(query.clone()).await.1, overview);
    query["detail"] = json!({"kind":"occurrences","index":0});
    query["detail"]["index"] = json!(1);
    assert_eq!(request(query.clone()).await.0, 400);
    query["roots"] = json!([]);
    assert_eq!(request(query.clone()).await.0, 400);
    query["snapshot"] = json!("expired");
    assert_eq!(request(query).await.0, 409);
}

#[tokio::test]
async fn paged_maps_pin_the_scope_and_reapply_only_explicit_transient_bindings() {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::json;
    use tower::ServiceExt;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let file = root.path().join("compose.yaml");
    fs::write(&file, "services: {caller: {environment: [DEST]}, db: {}}").unwrap();
    let engine = Engine::new(
        Directory::open(root.path()).unwrap(),
        Cache::new(cache.path().join("cache")),
        1,
    )
    .unwrap();
    let app = Arc::new(Application::new("pages".into()).unwrap());
    app.publish(
        app.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    let capture = app.snapshot().unwrap();
    let id = capture.id().as_str();
    let scope = capture.file_by_path("compose.yaml").unwrap().id().as_str();
    fs::write(file, "services: {different: {}}").unwrap();
    let router = server::router(app);
    let systems = server::diagnostic(
        router.clone(),
        Value::Null,
        &format!("/api/architecture/systems?snapshot={id}"),
    )
    .await
    .unwrap();
    assert_eq!(systems.status, 200);
    let body: Value = serde_json::from_str(&systems.body).unwrap();
    assert_eq!(body["items"][0]["scope"], scope);
    let page = async |snapshot: &str, scope: &str, bindings: &str| {
        let request = json!({"snapshot":snapshot,"provider":"compose","scope":scope,"bindings":bindings,
            "detail":{"kind":"references","from":"caller","to":"db"}});
        let response = router
            .clone()
            .oneshot(
                Request::post("/api/architecture/page")
                    .header("content-type", "application/json")
                    .body(Body::from(request.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        (
            response.status().as_u16(),
            to_bytes(response.into_body(), 8192).await.unwrap(),
        )
    };
    let (status, data) = page(id, scope, "DEST=http://db?token=private").await;
    assert_eq!(status, 200);
    assert!(!std::str::from_utf8(&data).unwrap().contains("private"));
    let body: Value = serde_json::from_slice(&data).unwrap();
    assert_eq!(body["snapshot"], id);
    assert_eq!(body["items"][0]["label"], "DEST");
    assert_eq!(
        serde_json::from_slice::<Value>(&page(id, scope, "").await.1).unwrap()["total"],
        0
    );
    assert_eq!(page("expired", scope, "").await.0, 409);
    assert_eq!(page(id, "other", "").await.0, 404);
}

#[tokio::test]
async fn relationship_search_pins_the_configuration_and_never_echoes_transient_values() {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::json;
    use tower::ServiceExt;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("compose.yaml"),
        "services: {client: {environment: [TARGET]}, api: {}}",
    )
    .unwrap();
    for (folder, file, code) in [
        ("ui", "job.js", "fetch(process.env.TARGET+'/ready')"),
        (
            "api",
            "server.py",
            "@router.get('/v1/ready')\ndef ok(): pass",
        ),
    ] {
        fs::create_dir(root.path().join(folder)).unwrap();
        fs::write(root.path().join(folder).join(file), code).unwrap();
    }
    let engine = Engine::new(
        Directory::open(root.path()).unwrap(),
        Cache::new(cache.path().join("cache")),
        1,
    )
    .unwrap();
    let app = Arc::new(Application::new("relationships".into()).unwrap());
    app.publish(
        app.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    let capture = app.snapshot().unwrap();
    let id = capture.id().as_str();
    let scope = capture.file_by_path("compose.yaml").unwrap().id().as_str();
    let router = server::router(app);
    let read = async |snapshot: &str, scope: &str, bindings: &str| {
        let body = json!({"snapshot":snapshot,"provider":"compose","scope":scope,"bindings":bindings,
            "roots":{"client":"ui","api":"api"},"detail":{"kind":"callers","target":"api"}});
        let response = router
            .clone()
            .oneshot(
                Request::post("/api/architecture/relationships")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        (
            response.status().as_u16(),
            to_bytes(response.into_body(), 65536).await.unwrap(),
        )
    };
    let (status, data) = read(id, scope, "TARGET=http://api:9001/v1\nSECRET=private").await;
    assert_eq!(status, 200);
    assert!(!std::str::from_utf8(&data).unwrap().contains("private"));
    let found: Value = serde_json::from_slice(&data).unwrap();
    // Opaque capture IDs can contain the port digits. Changing only the
    // transient port must leave the entire response unchanged.
    let (status, changed) = read(id, scope, "TARGET=http://api:9002/v1\nSECRET=private").await;
    assert_eq!(status, 200);
    assert_eq!(found, serde_json::from_slice::<Value>(&changed).unwrap());
    assert_eq!(found["matches"][0]["from"], "client", "{found}");
    assert_eq!(found["reused"], 0);
    assert_eq!(
        serde_json::from_slice::<Value>(&read(id, scope, "").await.1).unwrap()["matches"],
        json!([])
    );
    assert_eq!(read("stale", scope, "").await.0, 409);
    assert_eq!(read(id, "wrong", "").await.0, 404);
}

#[tokio::test]
async fn maximum_responsibility_plan_allows_evidence_and_rejects_oversized_requests() {
    use axum::{body::Body, http::Request};
    use serde_json::json;
    use tower::ServiceExt;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let source = (0..256)
        .map(|n| format!("def task{n}(): pass\n"))
        .collect::<String>();
    fs::write(root.path().join("tasks.py"), source).unwrap();
    let engine = Engine::new(
        Directory::open(root.path()).unwrap(),
        Cache::new(cache.path().join("analysis")),
        1,
    )
    .unwrap();
    let app = Arc::new(Application::new("components".into()).unwrap());
    app.publish(
        app.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    let snapshot = app.snapshot().unwrap();
    let doc = snapshot.file_by_path("tasks.py").unwrap();
    let router = server::router(app);
    let request = async |payload: Vec<u8>| {
        router
            .clone()
            .oneshot(
                Request::post("/api/architecture/components")
                    .header("content-type", "application/json")
                    .body(Body::from(payload))
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
            .as_u16()
    };
    let groups=(0..64).map(|i|{
        let members=(i*4..i*4+4).map(|n|json!({"file":doc.id(),"version":doc.version(),"entity":doc.entry(n).unwrap().id})).collect::<Vec<_>>();
        json!({"name":format!("{i:0128}"),"members":members,"shared":false})
    }).collect::<Vec<_>>();
    let peers = (0..128)
        .map(|i| json!({"host":format!("{i:0256}"),"setting":"S".repeat(256)}))
        .collect::<Vec<_>>();
    let mut q = json!({"snapshot":snapshot.id(),"roots":[{"folder":"."}],"peers":peers,"responsibilities":groups});
    assert!(q.to_string().len() > 128 * 1024);
    assert_eq!(request(serde_json::to_vec(&q).unwrap()).await, 200);
    q["detail"] = json!({"kind":"declarations","index":63});
    assert_eq!(request(serde_json::to_vec(&q).unwrap()).await, 200);
    assert_eq!(request(vec![b' '; 512 * 1024 + 1]).await, 413);
}

#[tokio::test]
async fn architecture_navigation_tracks_each_pinned_capture_without_publishing_the_graph() {
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let manifest = root.path().join("compose.yaml");
    fs::write(root.path().join("app.rs"), "fn main(){}").unwrap();
    let engine = Engine::new(
        Directory::open(root.path()).unwrap(),
        Cache::new(cache.path().join("analysis")),
        1,
    )
    .unwrap();
    let app = Arc::new(Application::new("context".into()).unwrap());
    let router = server::router(app.clone());
    let publish = || {
        app.publish(
            app.request(),
            engine.refresh(None, &|| false).unwrap().unwrap(),
        );
        app.snapshot().unwrap().id().as_str().to_owned()
    };
    let check = async |snapshot: &str| {
        server::diagnostic(
            router.clone(),
            Value::Null,
            &format!("/api/architecture/availability?snapshot={snapshot}"),
        )
        .await
        .unwrap()
    };
    assert_eq!(check("missing").await.status, 409);
    let initial = publish();
    let verify = async |id: &str, available: bool| {
        let reply = check(id).await;
        assert_eq!(reply.status, 200);
        assert_eq!(
            serde_json::from_str::<Value>(&reply.body).unwrap(),
            json!({"snapshot":id,"available":available})
        );
    };
    verify(&initial, false).await;
    fs::write(&manifest, "services: {one: {depends_on: [one]}, two: {}}").unwrap();
    verify(&publish(), false).await;
    fs::write(&manifest, "services: {one: {depends_on: [two]}, two: {}}").unwrap();
    let connected = publish();
    verify(&connected, true).await;
    verify(&connected, true).await;
    fs::write(&manifest, "services: {one: {}}").unwrap();
    let last = publish();
    verify(&last, false).await;
    verify(&connected, true).await;
    verify(&last, false).await;
    fs::create_dir_all(root.path().join("services/api")).unwrap();
    fs::create_dir_all(root.path().join("services/web")).unwrap();
    fs::write(
        root.path().join("services/api/main.py"),
        "@app.get('/list')\ndef serve():pass",
    )
    .unwrap();
    fs::write(
        root.path().join("services/web/main.go"),
        "package main\nfunc main(){http.Get(\"http://api/list\")}",
    )
    .unwrap();
    verify(&publish(), true).await;
}
