//! Dependency matrix route tests over captured source and provider answers.

use axum::{
    Extension,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use std::sync::Arc;
use tower::ServiceExt;
use vizzi::{
    application::Application,
    cache::Cache,
    definitions::{Answer, Location, Position, Provider, RepositoryAnswer},
    engine::Engine,
    server::router,
    source::Directory,
};
use vizzi_core::{
    model::{Document, Snapshot},
    structure::CallLookup,
};

struct ChangingClangd;

impl Provider for ChangingClangd {
    fn repository_provider(&self, _: &Document) -> Option<&dyn Provider> {
        Some(self)
    }

    fn repository_definition(
        &self,
        _: Arc<Snapshot>,
        path: &str,
        _: usize,
    ) -> Result<RepositoryAnswer, String> {
        Ok(Answer {
            locations: vec![Location {
                capture: None,
                path: "shared.h".into(),
                position: Position {
                    line: 0,
                    character: 0,
                },
            }],
            outside: 0,
            context: if path.ends_with(".c") {
                "old compile commands"
            } else {
                "new compile commands"
            }
            .into(),
        }
        .into())
    }

    fn resolve(&self, _: Arc<Snapshot>, _: &CallLookup) -> Result<Answer, String> {
        Err("Expected repository definition lookup".into())
    }
}

#[tokio::test]
async fn matrix_rejects_a_shared_provider_context_change_between_c_and_cpp() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    for (path, text) in [
        ("caller.c", "#include <shared.h>\n"),
        ("caller.cpp", "#include <shared.h>\n"),
        ("shared.h", "void work(void);\n"),
    ] {
        std::fs::write(root.path().join(path), text).unwrap();
    }
    let engine = Engine::new(
        Directory::open(root.path()).unwrap(),
        Cache::new(cache.path().into()),
        1,
    )
    .unwrap();
    let app = Arc::new(Application::new("matrix".into()).unwrap());
    app.publish(
        app.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    let snapshot = app.snapshot().unwrap();
    let provider: Arc<dyn Provider> = Arc::new(ChangingClangd);
    let response = router(app)
        .layer(Extension(provider))
        .oneshot(
            Request::get(format!(
                "/api/dependency-matrix?snapshot={}",
                snapshot.id().as_str()
            ))
            .body(Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&body).contains("Semantic analysis changed"));
}
