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
