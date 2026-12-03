//! Dependency matrix route tests over captured source and provider answers.

use axum::{
    Extension,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};
use tokio::sync::oneshot;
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

fn matrix_router(
    root: &Path,
    cache: &Path,
    files: &[(&str, &str)],
    provider: Arc<dyn Provider>,
) -> (axum::Router, String) {
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let engine = Engine::new(Directory::open(root).unwrap(), Cache::new(cache.into()), 1).unwrap();
    let app = Arc::new(Application::new("matrix".into()).unwrap());
    app.publish(
        app.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    let snapshot = app.snapshot().unwrap().id().as_str().to_owned();
    (router(app).layer(Extension(provider)), snapshot)
}

fn matrix_request(snapshot: &str, scope: &str) -> Request<Body> {
    Request::get(format!(
        "/api/dependency-matrix?snapshot={snapshot}&scope={scope}"
    ))
    .body(Body::empty())
    .unwrap()
}

async fn matrix(files: &[(&str, &str)], provider: Arc<dyn Provider>) -> axum::response::Response {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (router, snapshot) = matrix_router(root.path(), cache.path(), files, provider);
    router
        .oneshot(matrix_request(&snapshot, "."))
        .await
        .unwrap()
}

struct PreparingProvider {
    first_file_checks: AtomicUsize,
    later_file_checks: AtomicUsize,
    entered: Mutex<Option<oneshot::Sender<()>>>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl Provider for PreparingProvider {
    fn repository_provider(&self, document: &Document) -> Option<&dyn Provider> {
        match document.path() {
            "busy/a.ts" => {
                if self.first_file_checks.fetch_add(1, Ordering::Relaxed) == 1 {
                    self.entered
                        .lock()
                        .unwrap()
                        .take()
                        .unwrap()
                        .send(())
                        .unwrap();
                    self.release
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(10))
                        .unwrap();
                }
            }
            "busy/b.ts" => {
                self.later_file_checks.fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }
        Some(self)
    }

    fn repository_definition(
        &self,
        _: Arc<Snapshot>,
        _: &str,
        _: usize,
    ) -> Result<RepositoryAnswer, String> {
        Ok(Answer {
            locations: vec![],
            outside: 0,
            context: "preparation fixture".into(),
        }
        .into())
    }

    fn resolve(&self, _: Arc<Snapshot>, _: &CallLookup) -> Result<Answer, String> {
        Err("Expected repository definition lookup".into())
    }
}

#[tokio::test]
async fn dropping_a_matrix_request_stops_semantic_preparation_and_releases_the_slot() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (entered, preparing) = oneshot::channel();
    let (release, released) = mpsc::channel();
    let provider = Arc::new(PreparingProvider {
        first_file_checks: AtomicUsize::new(0),
        later_file_checks: AtomicUsize::new(0),
        entered: Mutex::new(Some(entered)),
        release: Mutex::new(released),
    });
    let (router, snapshot) = matrix_router(
        root.path(),
        cache.path(),
        &[
            ("busy/a.ts", "export const first = 1;"),
            ("busy/b.ts", "export const second = 2;"),
            ("quick/main.ts", "import './target.ts';"),
            ("quick/target.ts", "export const target = 3;"),
        ],
        provider.clone(),
    );
    let abandoned = tokio::spawn(router.clone().oneshot(matrix_request(&snapshot, "busy")));
    tokio::time::timeout(Duration::from_secs(10), preparing)
        .await
        .unwrap()
        .unwrap();
    abandoned.abort();
    assert!(abandoned.await.unwrap_err().is_cancelled());
    release.send(()).unwrap();

    let response = tokio::time::timeout(
        Duration::from_secs(10),
        router.oneshot(matrix_request(&snapshot, "quick")),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(result["cells"][0]["count"], 1);
    assert_eq!(result["coverage"]["typescript"]["semantic_unmatched"], 1);
    assert_eq!(provider.later_file_checks.load(Ordering::Relaxed), 0);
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
