//! Dependency matrix route tests over captured source and provider answers.

use axum::{
    Extension,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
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

async fn matrix(files: &[(&str, &str)], provider: Arc<dyn Provider>) -> axum::response::Response {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let path = root.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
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
    router(app)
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
        .unwrap()
}

#[tokio::test]
async fn matrix_rejects_a_shared_provider_context_change_between_c_and_cpp() {
    let response = matrix(
        &[
            ("caller.c", "#include <shared.h>\n"),
            ("caller.cpp", "#include <shared.h>\n"),
            ("shared.h", "void work(void);\n"),
        ],
        Arc::new(ChangingClangd),
    )
    .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&body).contains("Semantic analysis changed"));
}

#[derive(Default)]
struct SlowJava {
    calls: Mutex<Vec<String>>,
}

impl Provider for SlowJava {
    fn repository_provider(&self, document: &Document) -> Option<&dyn Provider> {
        (document.path() != "target.rs").then_some(self)
    }

    fn repository_definition(
        &self,
        _: Arc<Snapshot>,
        path: &str,
        _: usize,
    ) -> Result<RepositoryAnswer, String> {
        self.calls.lock().unwrap().push(path.to_owned());
        if path.ends_with(".java") {
            std::thread::sleep(Duration::from_millis(4_100));
        }
        Ok(Answer {
            locations: vec![Location {
                capture: None,
                path: "target.rs".into(),
                position: Position {
                    line: 0,
                    character: 0,
                },
            }],
            outside: 0,
            context: "shared fixture".into(),
        }
        .into())
    }

    fn resolve(&self, _: Arc<Snapshot>, _: &CallLookup) -> Result<Answer, String> {
        Err("Expected repository definition lookup".into())
    }
}

#[tokio::test]
async fn a_slow_java_lookup_does_not_spend_the_rust_time_allowance() {
    let provider = Arc::new(SlowJava::default());
    let response = matrix(
        &[
            ("a-rust/caller.rs", "use first::One;\nuse second::Two;\n"),
            (
                "b-java/Caller.java",
                "import package.Target; class Caller {}",
            ),
            ("target.rs", "// destination\n"),
        ],
        provider.clone(),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        *provider.calls.lock().unwrap(),
        ["a-rust/caller.rs", "b-java/Caller.java", "a-rust/caller.rs"]
    );
    assert_eq!(result["coverage"]["rust"]["deferred"], 0);
}
