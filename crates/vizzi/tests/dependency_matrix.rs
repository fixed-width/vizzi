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
    application::{Application, MatrixCacheLimits},
    cache::Cache,
    definitions::{
        Answer, Location, Position, Provider, RepositoryAnswer, RepositoryPhase, RepositoryScan,
    },
    engine::Engine,
    server::router,
    source::Directory,
};
use vizzi_core::{
    model::{Document, Snapshot},
    structure::CallLookup,
};

// The route admits one evidence reader per process and returns 429 on contention.
static INSPECTOR: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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
    let (app, snapshot) = matrix_application(root, cache, files);
    (router(app).layer(Extension(provider)), snapshot)
}

fn matrix_application(
    root: &Path,
    cache: &Path,
    files: &[(&str, &str)],
) -> (Arc<Application>, String) {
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
    (app, snapshot)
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

struct NoDefinitions;

impl Provider for NoDefinitions {
    fn repository_provider(&self, _: &Document) -> Option<&dyn Provider> {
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
            context: "fixture".into(),
        }
        .into())
    }

    fn resolve(&self, _: Arc<Snapshot>, _: &CallLookup) -> Result<Answer, String> {
        Err("Expected repository definition lookup".into())
    }
}

#[tokio::test]
async fn coverage_enrichment_preserves_paged_evidence_identity() {
    let _inspector = INSPECTOR.lock().await;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let imports = "import './target.ts';\n".repeat(19);
    let (route, snapshot) = matrix_router(
        root.path(),
        cache.path(),
        &[("caller.ts", &imports), ("target.ts", "")],
        Arc::new(NoDefinitions),
    );
    let source = json_response(
        route
            .clone()
            .oneshot(
                Request::get(format!(
                    "/api/dependency-matrix?snapshot={snapshot}&source_only=true"
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    let enriched = json_response(
        route
            .clone()
            .oneshot(matrix_request(&snapshot, "."))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(enriched["coverage"]["typescript"]["semantic_unmatched"], 19);
    assert_eq!(source["evidence_key"], enriched["evidence_key"]);
    assert_ne!(source["coverage_key"], enriched["coverage_key"]);
    let anchor = format!(
        "{}&anchor=18&offset=16",
        evidence_endpoint(&snapshot, &source, 0)
    );
    let page = json_response(
        route
            .oneshot(Request::get(anchor).body(Body::empty()).unwrap())
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(page["anchor"], 18);
    assert_eq!(page["items"][2]["line"], 19);
}

#[tokio::test]
async fn coverage_pages_locate_unmatched_references_and_skipped_files() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let typescript = "import './missing.ts';\n".repeat(18);
    let oversized = " ".repeat(256 * 1024 + 1);
    let (app, snapshot) = matrix_application(
        root.path(),
        cache.path(),
        &[
            ("app/routes.ts", &typescript),
            ("app/tasks.py", "from .missing import task\n"),
            ("generated.ts", &oversized),
        ],
    );
    let app = router(app);
    let matrix = json_response(
        app.clone()
            .oneshot(matrix_request(&snapshot, "."))
            .await
            .unwrap(),
    )
    .await;
    let key = matrix["coverage_key"].as_str().unwrap();
    let details = |reason, offset| {
        Request::get(format!(
            "/api/dependency-matrix/coverage?snapshot={snapshot}&key={key}&reason={reason}&offset={offset}"
        ))
        .body(Body::empty())
        .unwrap()
    };
    let response = app.clone().oneshot(details("unmatched", 16)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let page = json_response(response).await;
    assert_eq!(page["total"], 19);
    assert_eq!(page["offset"], 16);
    assert_eq!(page["items"][0]["source"], "app/routes.ts");
    assert_eq!(page["items"][0]["line"], 17);
    assert_eq!(page["items"][0]["written"], "'./missing.ts'");
    assert_eq!(page["items"][2]["source"], "app/tasks.py");
    assert_eq!(page["items"][2]["line"], 1);
    assert_eq!(page["items"][2]["written"], ".missing");

    let page = json_response(app.oneshot(details("file_size", 0)).await.unwrap()).await;
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["source"], "generated.ts");
    assert!(page["items"][0].get("line").is_none());
}

#[tokio::test]
async fn evidence_pages_cover_counted_occurrences_and_search_across_the_cell() {
    let _inspector = INSPECTOR.lock().await;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let imports = "import '../lib/ApiConfig.ts';\n".repeat(19);
    let (app, snapshot) = matrix_application(
        root.path(),
        cache.path(),
        &[
            ("wire/NativeBridge.c", "#include \"../lib/ApiClient.h\"\n"),
            ("wire/module.ts", &imports),
            ("lib/ApiClient.h", ""),
            ("lib/ApiConfig.ts", ""),
        ],
    );
    let app = router(app);
    let matrix = json_response(
        app.clone()
            .oneshot(matrix_request(&snapshot, "."))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(matrix["cells"][0]["count"], 20);
    assert_eq!(matrix["cells"][0]["evidence"].as_array().unwrap().len(), 12);
    let endpoint = evidence_endpoint(&snapshot, &matrix, 0);
    let read = |query: String| {
        app.clone().oneshot(
            Request::get(format!("{endpoint}{query}"))
                .body(Body::empty())
                .unwrap(),
        )
    };
    let last_page = json_response(read("&offset=16&anchor=19".into()).await.unwrap()).await;
    assert_eq!(last_page["total"], 20);
    assert_eq!(last_page["offset"], 16);
    assert_eq!(last_page["anchor"], 19);
    assert_eq!(last_page["items"][0]["index"], 16);
    assert_eq!(last_page["items"][3]["line"], 19);
    let beyond = json_response(read("&offset=20&anchor=20".into()).await.unwrap()).await;
    assert_eq!(beyond["anchor"], serde_json::Value::Null);
    assert_eq!(beyond["items"], serde_json::json!([]));
    for (filter, regex, total, first, anchor) in [
        ("NB", false, 1, 0, None),
        ("ApiC", false, 20, 0, Some(19)),
        ("Static import", false, 19, 1, Some(18)),
        (r"^wire/NativeBridge\.c$", true, 1, 0, None),
        (r"^WIRE/module\.ts:19$", true, 1, 19, Some(0)),
        ("^absent$", true, 0, 0, None),
    ] {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("filter", filter)
            .append_pair("regex", if regex { "true" } else { "false" })
            .append_pair("anchor", "19")
            .finish();
        let page = json_response(read(format!("&{query}")).await.unwrap()).await;
        assert_eq!(page["total"], total, "{filter}");
        assert_eq!(page["anchor"], serde_json::json!(anchor));
        if total > 0 {
            assert_eq!(page["items"][0]["index"], first, "{filter}");
        }
    }
    for query in [
        "&filter=%5B&regex=true".into(),
        format!("&filter={}", "a".repeat(4097)),
    ] {
        assert_eq!(read(query).await.unwrap().status(), StatusCode::BAD_REQUEST);
    }
}

fn evidence_endpoint(snapshot: &str, matrix: &serde_json::Value, cell: usize) -> String {
    let key = matrix["evidence_key"].as_str().unwrap();
    format!("/api/dependency-matrix/evidence?snapshot={snapshot}&key={key}&cell={cell}")
}

async fn json_response(response: axum::response::Response) -> serde_json::Value {
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    serde_json::from_slice(&body).unwrap()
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

#[derive(Default)]
struct AllDefinitions {
    requests: AtomicUsize,
    context: AtomicUsize,
    context_checks: AtomicUsize,
    invalid_context_check: AtomicUsize,
    pause: Option<LookupPause>,
    target: Option<&'static str>,
    position: Option<Position>,
    stable_configuration: bool,
    prepared_scans: Option<AtomicUsize>,
}

impl AllDefinitions {
    fn target(&self) -> &str {
        self.target.unwrap_or("target.ts")
    }

    fn answer(&self) -> Result<RepositoryAnswer, String> {
        if self.requests.fetch_add(1, Ordering::Relaxed) == 1
            && let Some(pause) = &self.pause
        {
            pause
                .entered
                .lock()
                .unwrap()
                .take()
                .unwrap()
                .send(())
                .unwrap();
            pause
                .release
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
        }
        Ok(Answer {
            locations: vec![Location {
                capture: None,
                path: self.target().into(),
                position: self.position.unwrap_or(Position {
                    line: 0,
                    character: 0,
                }),
            }],
            outside: 0,
            context: self.context.load(Ordering::Relaxed).to_string(),
        }
        .into())
    }
}

struct LookupPause {
    entered: Mutex<Option<oneshot::Sender<()>>>,
    release: Mutex<mpsc::Receiver<()>>,
}

struct PreparedAnswers<'a>(&'a AllDefinitions, Arc<Snapshot>);

impl RepositoryScan for PreparedAnswers<'_> {
    fn definition(
        &self,
        _: &str,
        _: usize,
        _: &dyn Fn(RepositoryPhase),
    ) -> Result<RepositoryAnswer, String> {
        self.0.answer()
    }

    fn verify(&self, context: Option<&str>, _: Option<bool>) -> bool {
        context.is_none_or(|context| self.0.repository_context(&self.1).as_deref() == Some(context))
    }
}

impl Provider for AllDefinitions {
    fn matrix_configuration(&self) -> String {
        if self.stable_configuration {
            "configured".into()
        } else {
            self.context.load(Ordering::Relaxed).to_string()
        }
    }

    fn repository_provider(&self, document: &Document) -> Option<&dyn Provider> {
        (document.path() != self.target()).then_some(self)
    }

    fn repository_context(&self, _: &Snapshot) -> Option<String> {
        let check = self.context_checks.fetch_add(1, Ordering::Relaxed) + 1;
        (check != self.invalid_context_check.load(Ordering::Relaxed))
            .then(|| self.context.load(Ordering::Relaxed).to_string())
    }

    fn prepare_repository_scan(
        &self,
        snapshot: Arc<Snapshot>,
    ) -> Result<Option<Box<dyn RepositoryScan + '_>>, String> {
        Ok(self.prepared_scans.as_ref().map(|scans| {
            scans.fetch_add(1, Ordering::Relaxed);
            Box::new(PreparedAnswers(self, snapshot)) as Box<dyn RepositoryScan>
        }))
    }

    fn repository_definition(
        &self,
        _: Arc<Snapshot>,
        _: &str,
        _: usize,
    ) -> Result<RepositoryAnswer, String> {
        if self.prepared_scans.is_some() {
            return Err("Expected a prepared repository lookup".into());
        }
        self.answer()
    }

    fn resolve(&self, _: Arc<Snapshot>, _: &CallLookup) -> Result<Answer, String> {
        Err("Expected repository definition lookup".into())
    }
}

#[tokio::test]
async fn prepared_enrichment_rechecks_project_context_before_publication() {
    for invalid_check in [0, 2, 3] {
        let provider = Arc::new(AllDefinitions {
            stable_configuration: true,
            prepared_scans: Some(AtomicUsize::new(0)),
            invalid_context_check: AtomicUsize::new(invalid_check),
            ..Default::default()
        });
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let (route, snapshot) = matrix_router(
            root.path(),
            cache.path(),
            &[
                ("main.ts", "target(); target();"),
                ("target.ts", "export function target() {}"),
            ],
            provider.clone(),
        );
        let response = route
            .oneshot(
                Request::get(format!(
                    "/api/dependency-matrix?snapshot={snapshot}&stream=true"
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let end = std::str::from_utf8(&bytes).unwrap().lines().last().unwrap();
        let result: serde_json::Value = serde_json::from_str(end).unwrap();
        assert_eq!(
            provider
                .prepared_scans
                .as_ref()
                .unwrap()
                .load(Ordering::Relaxed),
            1
        );
        assert_eq!(provider.requests.load(Ordering::Relaxed), 2);
        if invalid_check == 0 {
            assert_eq!(result["matrix"]["cells"][0]["count"], 2);
        } else {
            assert_eq!(result["status"], 409);
        }
    }
}

#[tokio::test]
async fn completed_pages_reopen_without_repeating_live_lookups() {
    let _inspector = INSPECTOR.lock().await;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let provider = Arc::new(AllDefinitions::default());
    let fetch = |caller: &str, query: &str, enabled: bool| {
        let (app, snapshot) = matrix_application(
            root.path(),
            &cache.path().join("analysis"),
            &[
                ("app.ts", caller),
                ("app.js", "import './target.ts';"),
                ("app.rs", "fn run() { value(); }"),
                ("app.py", "from target import value\n"),
                ("app.rb", "require_relative 'target'"),
                ("app.c", "int run() { return value(); }"),
                ("app.cpp", "int run() { return value(); }"),
                ("App.java", "class App { Target field; }"),
                ("App.cs", "class App { Target field; }"),
                ("Cargo.toml", "[dependencies\n"),
                ("target.ts", "export const value = 1;"),
                ("empty/leaf.ts", "export const leaf = 1;"),
            ],
        );
        app.set_matrix_cache_file(cache.path().join("matrix.json"))
            .unwrap();
        let provider: Arc<dyn Provider> = provider.clone();
        let query = query.to_owned();
        async move {
            let route = router(app);
            let route = if enabled {
                route.layer(Extension(provider))
            } else {
                route
            };
            let response = route
                .clone()
                .oneshot(
                    Request::get(format!(
                        "/api/dependency-matrix?snapshot={snapshot}&{query}"
                    ))
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let body = response.into_body().collect().await.unwrap().to_bytes();
            let text = std::str::from_utf8(&body).unwrap();
            let data: serde_json::Value =
                serde_json::from_str(text.lines().last().unwrap()).unwrap();
            let matrix = if query.contains("stream=true") {
                data["matrix"].clone()
            } else {
                data
            };
            if let Some(sample) = matrix["cells"][0]["evidence"][0].as_object() {
                let page = json_response(
                    route
                        .clone()
                        .oneshot(
                            Request::get(evidence_endpoint(&snapshot, &matrix, 0))
                                .body(Body::empty())
                                .unwrap(),
                        )
                        .await
                        .unwrap(),
                )
                .await;
                for (field, value) in sample {
                    assert_eq!(page["items"][0][field], *value, "{field}");
                }
            }
            if !query.contains("scope=empty") {
                let key = matrix["coverage_key"].as_str().unwrap();
                let response = route.oneshot(Request::get(format!(
                    "/api/dependency-matrix/coverage?snapshot={snapshot}&key={key}&reason=malformed_manifest"
                )).body(Body::empty()).unwrap()).await.unwrap();
                let page = json_response(response).await;
                assert_eq!(page["total"], 1);
                assert_eq!(page["items"][0]["source"], "Cargo.toml");
            }
            matrix
        }
    };
    let caller = "import './target.ts';";
    let cold = fetch(caller, "stream=true", true).await;
    let lookups = cold["lookup_counts"]["checked"].as_u64().unwrap() as usize;
    let sources: std::collections::BTreeSet<_> = cold["cells"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|cell| cell["evidence"].as_array().unwrap())
        .filter(|evidence| evidence.get("semantic_context").is_some())
        .filter_map(|evidence| evidence["source"].as_str())
        .collect();
    assert_eq!(
        sources,
        [
            "App.cs", "App.java", "app.c", "app.cpp", "app.js", "app.py", "app.rb", "app.rs",
            "app.ts"
        ]
        .into()
    );
    let reopened = fetch(caller, "source_only=true&resume=true", true).await;
    assert_eq!(reopened["saved_scan"], true);
    assert_eq!(reopened["cells"], cold["cells"]);
    assert_eq!(reopened["coverage"], cold["coverage"]);
    assert_eq!(reopened["coverage_groups"], cold["coverage_groups"]);
    assert_eq!(provider.requests.load(Ordering::Relaxed), lookups);
    for offset in [1, 5000] {
        let reopened = fetch(
            caller,
            &format!("source_only=true&resume=true&offset={offset}"),
            true,
        )
        .await;
        assert_eq!(reopened["saved_scan"], true, "offset {offset}");
        assert_eq!(reopened["offset"], 0);
        assert_eq!(reopened["cells"], cold["cells"]);
    }

    for (text, query, enabled) in [
        (caller, "source_only=true&resume=true", false),
        (
            "import './target.ts';\n// saved edit",
            "source_only=true&resume=true",
            true,
        ),
        (caller, "source_only=true&resume=true&refresh=true", true),
    ] {
        let source = fetch(text, query, enabled).await;
        assert!(source.get("saved_scan").is_none());
        assert!(source.get("lookup_counts").is_none());
    }
    let refreshed = fetch(caller, "stream=true&refresh=true", true).await;
    assert_eq!(refreshed["lookup_counts"]["reused"], 0);
    assert_eq!(provider.requests.load(Ordering::Relaxed), lookups * 2);
    provider.context.fetch_add(1, Ordering::Relaxed);
    let reconfigured = fetch(caller, "source_only=true&resume=true", true).await;
    assert!(reconfigured.get("saved_scan").is_none());

    let completed = fetch(caller, "stream=true&scope=empty", true).await;
    assert_eq!(completed["lookup_counts"]["checked"], 0);
    assert_eq!(completed["lookup_counts"]["selected"], 0);
    let reopened = fetch(caller, "source_only=true&resume=true&scope=empty", true).await;
    assert_eq!(reopened["saved_scan"], true);
    assert_eq!(reopened["coverage"], completed["coverage"]);
}

#[tokio::test]
async fn saved_root_lookups_supply_an_unvisited_mixed_language_directory_and_share_records() {
    let _inspector = INSPECTOR.lock().await;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let checkpoint = cache.path().join("matrix.json");
    let provider = Arc::new(AllDefinitions {
        target: Some("app/lib/target.ts"),
        ..Default::default()
    });
    let files = [
        ("app/src/main.ts", "import '../lib/target.ts';"),
        ("app/src/main.rs", "fn run() { value(); }"),
        ("app/src/Cargo.toml", "[invalid"),
        ("app/lib/target.ts", "export const value = 1;"),
    ];
    let request = |scope, query| {
        let (app, snapshot) = matrix_application(root.path(), &cache.path().join("source"), &files);
        app.set_matrix_cache_file(checkpoint.clone()).unwrap();
        let route = router(app).layer(Extension(provider.clone() as Arc<dyn Provider>));
        let request = Request::get(format!(
            "/api/dependency-matrix?snapshot={snapshot}&scope={scope}&{query}"
        ))
        .body(Body::empty())
        .unwrap();
        async move {
            let response = route.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let end = std::str::from_utf8(&bytes).unwrap().lines().last().unwrap();
            let response: serde_json::Value = serde_json::from_str(end).unwrap();
            (
                response.get("matrix").unwrap_or(&response).clone(),
                route,
                snapshot,
            )
        }
    };
    let (root_matrix, _, _) = request(".", "stream=true").await;
    assert_eq!(root_matrix["lookup_counts"]["selected"], 2);
    let (child, _, _) = request("app", "stream=true&resume=true").await;
    assert_eq!(child["saved_scan"], true);
    assert_eq!(child["lookup_counts"]["reused"], 2);
    assert_eq!(provider.requests.load(Ordering::Relaxed), 2);
    assert_eq!(child["cells"][0]["count"], 2);
    assert_ne!(child["axes"], root_matrix["axes"]);

    let data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&checkpoint).unwrap()).unwrap();
    let pages = &data["data"]["pages"];
    assert_eq!(pages["entries"].as_array().unwrap().len(), 2);
    assert_eq!(pages["pool"]["evidence"].as_array().unwrap().len(), 2);
    assert_eq!(pages["pool"]["coverage"].as_array().unwrap().len(), 1);

    let (reopened, route, snapshot) = request("app", "source_only=true&resume=true").await;
    assert_eq!(reopened, child);
    let evidence = json_response(
        route
            .clone()
            .oneshot(
                Request::get(evidence_endpoint(&snapshot, &child, 0))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(evidence["total"], 2);
    let key = child["coverage_key"].as_str().unwrap();
    let reason = format!(
        "/api/dependency-matrix/coverage?snapshot={snapshot}&key={key}&reason=malformed_manifest"
    );
    let coverage = json_response(
        route
            .oneshot(Request::get(reason).body(Body::empty()).unwrap())
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(coverage["items"][0]["source"], "app/src/Cargo.toml");

    let (refreshed, _, _) = request("app", "stream=true&refresh=true").await;
    assert!(refreshed.get("saved_scan").is_none());
    assert_eq!(refreshed["lookup_counts"]["reused"], 0);
    assert_eq!(provider.requests.load(Ordering::Relaxed), 4);
}

#[tokio::test]
async fn a_page_uses_live_lookups_when_saved_answers_disagree_on_the_provider_context() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let provider = Arc::new(AllDefinitions {
        stable_configuration: true,
        ..Default::default()
    });
    let files = [
        ("a/main.ts", "value();"),
        ("b/main.js", "value();"),
        ("target.ts", "export const value = 1;"),
    ];
    let scan = |scope, context| {
        let (app, snapshot) = matrix_application(root.path(), &cache.path().join("source"), &files);
        app.set_matrix_cache_file(cache.path().join("matrix.json"))
            .unwrap();
        provider.context.store(context, Ordering::Relaxed);
        let route = router(app).layer(Extension(provider.clone() as Arc<dyn Provider>));
        async move {
            let response = route
                .oneshot(
                    Request::get(format!(
                "/api/dependency-matrix?snapshot={snapshot}&scope={scope}&stream=true&resume=true"
                    ))
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap();
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let end = std::str::from_utf8(&bytes).unwrap().lines().last().unwrap();
            let result: serde_json::Value = serde_json::from_str(end).unwrap();
            assert!(result.get("matrix").is_some(), "{result}");
            result["matrix"].clone()
        }
    };
    scan("a", 1).await;
    scan("b", 2).await;
    let whole = scan(".", 3).await;
    assert!(whole.get("saved_scan").is_none());
    assert_eq!(whole["lookup_counts"]["reused"], 0);
    assert_eq!(provider.requests.load(Ordering::Relaxed), 4);
}

#[tokio::test]
async fn disabled_matrix_caches_keep_mixed_language_results_available() {
    let _inspector = INSPECTOR.lock().await;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let path = cache.path().join("matrix.json");
    let (app, snapshot) = matrix_application(
        root.path(),
        &cache.path().join("analysis"),
        &[
            ("app/main.ts", "import '../target.ts';"),
            ("app/main.rs", "fn run() { value(); }"),
            ("target.ts", "export const value = 1;"),
            ("Cargo.toml", "[invalid"),
        ],
    );
    let limits: MatrixCacheLimits = toml::from_str(
        "[disk]\nfile-mib = 0\n[answers]\nmib = 0\n[evidence]\npages = 0\n[coverage]\nmib = 0",
    )
    .unwrap();
    app.set_matrix_cache_limits(limits).unwrap();
    app.set_matrix_cache_file(path.clone()).unwrap();
    let provider = Arc::new(AllDefinitions::default());
    let route = router(app).layer(Extension(provider.clone() as Arc<dyn Provider>));
    let scan = || async {
        let response = route
            .clone()
            .oneshot(
                Request::get(format!(
                    "/api/dependency-matrix?snapshot={snapshot}&stream=true"
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let end = std::str::from_utf8(&body).unwrap().lines().last().unwrap();
        serde_json::from_str::<serde_json::Value>(end).unwrap()["matrix"].clone()
    };

    let first = scan().await;
    let count = provider.requests.load(Ordering::Relaxed);
    assert_eq!(count, 2);
    let second = scan().await;
    assert_eq!(provider.requests.load(Ordering::Relaxed), count * 2);
    assert_eq!(second, first);
    assert!(!path.exists());

    let coverage = first["coverage_key"].as_str().unwrap();
    for uri in [
        evidence_endpoint(&snapshot, &first, 0),
        format!(
            "/api/dependency-matrix/coverage?snapshot={snapshot}&key={coverage}&reason=malformed_manifest"
        ),
    ] {
        let response = route
            .clone()
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
    }
}

#[tokio::test]
async fn streamed_enrichment_visits_every_selected_position_beyond_the_preview_caps() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let imports = "import './target.ts';\n".repeat(24);
    let files = [
        ("a.ts", imports.as_str()),
        ("b.ts", imports.as_str()),
        ("c.ts", imports.as_str()),
        ("d.ts", imports.as_str()),
        ("e.ts", imports.as_str()),
        ("target.ts", "export const value = 1;"),
    ];
    let (router, snapshot) = matrix_router(
        root.path(),
        cache.path(),
        &files,
        Arc::new(AllDefinitions::default()),
    );
    let preview = router
        .clone()
        .oneshot(matrix_request(&snapshot, "."))
        .await
        .unwrap();
    let preview: serde_json::Value =
        serde_json::from_slice(&preview.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(preview["lookup_counts"]["checked"], 48);
    assert_eq!(preview["lookup_counts"]["selected"], 120);

    let request = Request::get(format!(
        "/api/dependency-matrix?snapshot={snapshot}&stream=true"
    ))
    .body(Body::empty())
    .unwrap();
    let response = router.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let end = std::str::from_utf8(&body).unwrap().lines().last().unwrap();
    let result: serde_json::Value = serde_json::from_str(end).unwrap();
    let matrix = &result["matrix"];
    assert_eq!(matrix["lookup_counts"]["checked"], 120);
    assert_eq!(matrix["lookup_counts"]["selected"], 120);
    assert_eq!(matrix["coverage"]["typescript"]["deferred"], 0);
    let late = matrix["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["row"] == 4 && cell["column"] == 5)
        .unwrap();
    assert_eq!(late["kinds"]["resolved_import"], 24);
}

#[tokio::test]
async fn overlapping_scan_pins_hits_before_early_misses_can_evict_them() {
    let root = tempfile::tempdir().unwrap();
    let storage = tempfile::tempdir().unwrap();
    let calls = "value();\n".repeat(1_500);
    let rust = format!("fn run() {{\n{calls}}}");
    let (app, snapshot) = matrix_application(
        root.path(),
        storage.path(),
        &[
            ("app/src/a.ts", &calls),
            ("app/src/b.js", &calls),
            ("app/src/c.ts", &calls),
            ("app/src/d.rs", &rust),
            ("target.ts", "export const value = 1;"),
        ],
    );
    app.set_matrix_cache_limits(toml::from_str("[answers]\nmib = 1").unwrap())
        .unwrap();
    app.set_matrix_limits(vizzi_core::dependency_matrix::MatrixLimits {
        semantic_positions_per_file: Some(2_048),
        ..Default::default()
    })
    .unwrap();
    let provider = Arc::new(AllDefinitions::default());
    let route = router(app).layer(Extension(provider.clone() as Arc<dyn Provider>));
    let scan = |scope| {
        let route = route.clone();
        let uri = format!("/api/dependency-matrix?snapshot={snapshot}&scope={scope}&stream=true");
        async move {
            let response = route
                .oneshot(Request::get(uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            let body = response.into_body().collect().await.unwrap().to_bytes();
            let end = std::str::from_utf8(&body).unwrap().lines().last().unwrap();
            serde_json::from_str::<serde_json::Value>(end).unwrap()["matrix"]["lookup_counts"]
                .clone()
        }
    };
    let first = scan(".").await;
    let child = scan("app").await;
    assert_eq!(first["selected"], 6_000);
    assert_eq!(child["selected"], 6_000);
    let reused = child["reused"].as_u64().unwrap();
    assert!((1..6_000).contains(&reused), "{child}");
    assert_eq!(
        provider.requests.load(Ordering::Relaxed),
        12_000 - reused as usize
    );
}

#[tokio::test]
async fn overlapping_enrichments_reuse_definitions_until_context_change_or_refresh() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let provider = Arc::new(AllDefinitions::default());
    let (router, snapshot) = matrix_router(
        root.path(),
        cache.path(),
        &[
            ("app/main.ts", "import '../target.ts';"),
            ("target.ts", "export const value = 1;"),
        ],
        provider.clone(),
    );
    let fetch = |scope: &str, refresh: bool| {
        let request = Request::get(format!(
            "/api/dependency-matrix?snapshot={snapshot}&scope={scope}&stream=true&refresh={refresh}"
        ))
        .body(Body::empty())
        .unwrap();
        let router = router.clone();
        async move {
            let response = router.oneshot(request).await.unwrap();
            let body = response.into_body().collect().await.unwrap().to_bytes();
            let end = std::str::from_utf8(&body).unwrap().lines().last().unwrap();
            serde_json::from_str::<serde_json::Value>(end).unwrap()
        }
    };

    let root_result = fetch(".", false).await;
    let root_matrix = &root_result["matrix"];
    assert_eq!(root_matrix["lookup_counts"]["reused"], 0);
    assert_eq!(root_matrix["cells"][0]["kinds"]["resolved_import"], 1);

    let narrower_result = fetch("app", false).await;
    let narrower = &narrower_result["matrix"];
    assert_eq!(narrower["lookup_counts"]["reused"], 1);
    assert_eq!(narrower["coverage"]["typescript"]["outside"], 1);
    assert_eq!(provider.requests.load(Ordering::Relaxed), 1);

    provider.context.fetch_add(1, Ordering::Relaxed);
    assert_eq!(
        fetch(".", false).await["matrix"]["lookup_counts"]["reused"],
        0
    );
    assert_eq!(provider.requests.load(Ordering::Relaxed), 2);
    assert_eq!(
        fetch(".", true).await["matrix"]["lookup_counts"]["reused"],
        0
    );
    assert_eq!(provider.requests.load(Ordering::Relaxed), 3);

    let checks = provider.context_checks.load(Ordering::Relaxed);
    provider
        .invalid_context_check
        .store(checks + 2, Ordering::Relaxed);
    let drifted = fetch("app", false).await;
    assert_eq!(drifted["status"], 409);
    assert_eq!(provider.requests.load(Ordering::Relaxed), 3);
}

#[tokio::test]
async fn interrupted_enrichment_keeps_completed_answers_for_the_next_directory() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (entered, second_lookup) = oneshot::channel();
    let (release, released) = mpsc::channel();
    let provider = Arc::new(AllDefinitions {
        pause: Some(LookupPause {
            entered: Mutex::new(Some(entered)),
            release: Mutex::new(released),
        }),
        ..AllDefinitions::default()
    });
    let (router, snapshot) = matrix_router(
        root.path(),
        cache.path(),
        &[
            (
                "app/main.ts",
                "import '../target.ts';\nimport '../target.ts';\nimport '../target.ts';",
            ),
            ("target.ts", "export const value = 1;"),
        ],
        provider.clone(),
    );
    let stream_request = |scope| {
        Request::get(format!(
            "/api/dependency-matrix?snapshot={snapshot}&scope={scope}&stream=true"
        ))
        .body(Body::empty())
        .unwrap()
    };
    let initial = router.clone().oneshot(stream_request("."));
    let abandoned = tokio::spawn(async move {
        initial.await.unwrap().into_body().collect().await.unwrap();
    });
    tokio::time::timeout(Duration::from_secs(10), second_lookup)
        .await
        .unwrap()
        .unwrap();
    abandoned.abort();
    assert!(abandoned.await.unwrap_err().is_cancelled());
    release.send(()).unwrap();

    let resumed = router.oneshot(stream_request("app")).await.unwrap();
    let bytes = resumed.into_body().collect().await.unwrap().to_bytes();
    let end = std::str::from_utf8(&bytes).unwrap().lines().last().unwrap();
    let matrix = serde_json::from_str::<serde_json::Value>(end).unwrap();
    assert_eq!(matrix["matrix"]["lookup_counts"]["checked"], 3);
    assert_eq!(matrix["matrix"]["lookup_counts"]["reused"], 2);
    assert_eq!(provider.requests.load(Ordering::Relaxed), 3);
}

#[tokio::test]
async fn dense_stream_publishes_a_checked_preview_then_completes_each_lookup_once() {
    let _inspector = INSPECTOR.lock().await;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let calls = "value();\n".repeat(256);
    let rust = format!("fn run() {{ {calls} }}");
    let paths: Vec<_> = (0..16).map(|i| format!("src/{i}.ts")).collect();
    let mut files: Vec<_> = paths
        .iter()
        .map(|path| (path.as_str(), calls.as_str()))
        .collect();
    files.extend([
        ("lib/lib.rs", rust.as_str()),
        ("target.ts", "export function value() {}"),
    ]);
    let provider = Arc::new(AllDefinitions::default());
    let (route, snapshot) = matrix_router(root.path(), cache.path(), &files, provider.clone());
    let uri = format!("/api/dependency-matrix?snapshot={snapshot}&stream=true");
    let body = route
        .clone()
        .oneshot(Request::get(&uri).body(Body::empty()).unwrap())
        .await
        .unwrap()
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    let events: Vec<serde_json::Value> = std::str::from_utf8(&body)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let preview = events
        .iter()
        .find_map(|event| event.get("preview"))
        .expect("intermediate grid");
    let result = &events.last().unwrap()["matrix"];
    assert_eq!(preview["snapshot"], snapshot);
    assert_eq!(preview["lookup_counts"]["checked"], 2048);
    assert_eq!(preview["lookup_counts"]["selected"], 4352);
    assert_eq!(preview["coverage"]["typescript"]["deferred"], 2304);
    assert_eq!(preview["coverage"]["typescript"]["page_lookup_limited"], 0);
    let pending = preview["coverage_groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["reason"] == "preview_pending")
        .unwrap();
    assert_eq!(pending["count"], 2304);
    assert!(
        result["coverage_groups"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["reason"] != "preview_pending")
    );
    assert_eq!(preview["cells"].as_array().unwrap().len(), 2);
    assert_eq!(result["lookup_counts"]["checked"], 4352);
    assert_eq!(result["coverage"]["typescript"]["deferred"], 0);
    assert_eq!(provider.requests.load(Ordering::Relaxed), 4352);
    for matrix in [preview, result] {
        let uri = evidence_endpoint(&snapshot, matrix, 1);
        let page = route
            .clone()
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(page.status(), StatusCode::OK);
    }
}

#[tokio::test]
async fn stream_expands_source_beyond_initial_file_budget_with_or_without_providers() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let paths: Vec<_> = (0..1024).map(|i| format!("a/{i}.ts")).collect();
    let mut files: Vec<_> = paths.iter().map(|path| (path.as_str(), "")).collect();
    files.extend([("z/last.ts", "import '../target.ts';"), ("target.ts", "")]);
    let (app, snapshot) = matrix_application(root.path(), cache.path(), &files);
    let route = router(app);
    let request = |mode| {
        Request::get(format!(
            "/api/dependency-matrix?snapshot={snapshot}&{mode}=true"
        ))
        .body(Body::empty())
        .unwrap()
    };
    let grid = json_response(route.clone().oneshot(request("source_only")).await.unwrap()).await;
    assert_eq!(grid["source_pending"], true);
    assert_eq!(grid["coverage"]["typescript"]["syntax_scan_limited"], 2);
    let provider = Arc::new(AllDefinitions::default());
    let configured = route
        .clone()
        .layer(Extension(provider.clone() as Arc<dyn Provider>));
    for (route, mode) in [
        (route, "stream"),
        (configured.clone(), "source_only=true&stream"),
        (configured, "stream"),
    ] {
        let body = route
            .oneshot(request(mode))
            .await
            .unwrap()
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes();
        let end = std::str::from_utf8(&body).unwrap().lines().last().unwrap();
        let result: serde_json::Value = serde_json::from_str(end).unwrap();
        let matrix = &result["matrix"];
        assert_ne!(matrix["source_pending"], true);
        if mode.starts_with("source_only") {
            assert!(matrix.get("lookup_counts").is_none());
            assert_eq!(provider.requests.load(Ordering::Relaxed), 0);
        }
        assert_eq!(matrix["coverage"]["typescript"]["syntax_scan_limited"], 0);
        assert_eq!(matrix["coverage"]["typescript"]["semantic_scan_limited"], 0);
        assert_eq!(matrix["cells"][0]["count"], 1);
    }
    assert_eq!(provider.requests.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn default_answer_cache_reuses_a_dense_directory_without_another_preview() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let calls = "value();\n".repeat(256);
    let paths: Vec<_> = (0..96).map(|i| format!("src/child/{i}.ts")).collect();
    let mut files: Vec<_> = paths
        .iter()
        .map(|path| (path.as_str(), calls.as_str()))
        .collect();
    files.push(("target.ts", "export function value() {}"));
    let provider = Arc::new(AllDefinitions::default());
    let (route, snapshot) = matrix_router(root.path(), cache.path(), &files, provider.clone());
    for scope in [".", "src"] {
        let uri = format!("/api/dependency-matrix?snapshot={snapshot}&scope={scope}&stream=true");
        let body = route
            .clone()
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap()
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes();
        let stream = std::str::from_utf8(&body).unwrap();
        let last: serde_json::Value = serde_json::from_str(stream.lines().last().unwrap()).unwrap();
        assert_eq!(last["matrix"]["lookup_counts"]["checked"], 24_576);
        if scope == "src" {
            assert_eq!(last["matrix"]["lookup_counts"]["reused"], 24_576);
            assert!(!stream.contains("\"preview\":"));
        }
    }
    assert_eq!(provider.requests.load(Ordering::Relaxed), 24_576);
}

#[tokio::test]
async fn expanded_dense_evidence_keeps_the_last_occurrence_and_filter_available() {
    let _inspector = INSPECTOR.lock().await;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let imports = "import '../target.ts';\n".repeat(128);
    let paths: Vec<_> = (0..2050).map(|i| format!("src/{i:04}.ts")).collect();
    let mut files: Vec<_> = paths
        .iter()
        .map(|path| (path.as_str(), imports.as_str()))
        .collect();
    files.push(("target.ts", ""));
    let (app, snapshot) = matrix_application(root.path(), cache.path(), &files);
    let route = router(app);
    let uri = format!("/api/dependency-matrix?snapshot={snapshot}&stream=true");
    let body = route
        .clone()
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap()
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    let end = std::str::from_utf8(&body).unwrap().lines().last().unwrap();
    let event: serde_json::Value = serde_json::from_str(end).unwrap();
    let grid = &event["matrix"];
    assert_eq!(grid["cells"][0]["count"], 262_400);
    let evidence = evidence_endpoint(&snapshot, grid, 0);
    for (query, total) in [
        ("offset=262399", 262_400),
        ("filter=2049&regex=true&offset=127", 128),
    ] {
        let request = Request::get(format!("{evidence}&{query}"))
            .body(Body::empty())
            .unwrap();
        let page = json_response(route.clone().oneshot(request).await.unwrap()).await;
        assert_eq!(page["total"], total);
        assert_eq!(page["items"][0]["index"], 262_399);
        assert_eq!(page["items"][0]["line"], 128);
        assert_eq!(page["items"][0]["source"], "src/2049.ts");
    }
}

#[tokio::test]
async fn evidence_over_the_memory_budget_pages_across_blocks_and_preserves_provider_context() {
    let _inspector = INSPECTOR.lock().await;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let calls = "value();\n".repeat(256);
    let rust = format!("fn run() {{ {calls} }}");
    let paths: Vec<_> = (0..72).map(|i| format!("src/{i:02}.ts")).collect();
    let mut files: Vec<_> = paths
        .iter()
        .map(|path| (path.as_str(), calls.as_str()))
        .collect();
    files.extend([
        ("lib/file.rs", rust.as_str()),
        ("target.ts", "export function value() {}"),
    ]);
    let (app, snapshot) = matrix_application(root.path(), cache.path(), &files);
    app.set_matrix_cache_limits(toml::from_str("[evidence]\nmib=1").unwrap())
        .unwrap();
    let route = router(app).layer(Extension(
        Arc::new(AllDefinitions::default()) as Arc<dyn Provider>
    ));
    let uri = format!("/api/dependency-matrix?snapshot={snapshot}&stream=true");
    let body = route
        .clone()
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap()
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    let end = std::str::from_utf8(&body).unwrap().lines().last().unwrap();
    let event: serde_json::Value = serde_json::from_str(end).unwrap();
    let grid = &event["matrix"];
    for (cell, filter, source) in [(0, "file.rs", "lib/file.rs"), (1, "71.ts", "src/71.ts")] {
        let evidence = evidence_endpoint(&snapshot, grid, cell);
        let anchor = if cell == 0 { 128 } else { 71 * 256 + 128 };
        let request = Request::get(format!(
            "{evidence}&filter={filter}&regex=true&offset=125&anchor={anchor}"
        ))
        .body(Body::empty())
        .unwrap();
        let page = json_response(route.clone().oneshot(request).await.unwrap()).await;
        assert_eq!(page["total"], 256);
        assert_eq!(page["anchor"], 128);
        assert_eq!(page["items"][0]["source"], source);
        assert_eq!(page["items"][3]["line"], 129);
        assert_eq!(page["items"][3]["target"], "target.ts");
        assert_eq!(page["items"][3]["semantic_context"], "0");
    }
}

#[tokio::test]
async fn project_stream_counts_each_batch_and_background_work_keeps_visible_evidence() {
    let _inspector = INSPECTOR.lock().await;
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let paths: Vec<_> = (0..300).map(|i| format!("app/{i:04}.ts")).collect();
    let mut files: Vec<_> = paths
        .iter()
        .map(|path| (path.as_str(), "value();"))
        .collect();
    files.extend([("lib/lib.rs", "fn run() { value(); }"), ("target.ts", "")]);
    let (app, snapshot) = matrix_application(root.path(), cache.path(), &files);
    app.set_matrix_cache_limits(toml::from_str("[evidence]\npages=1").unwrap())
        .unwrap();
    let provider = Arc::new(AllDefinitions::default());
    let route = router(app).layer(Extension(provider.clone() as Arc<dyn Provider>));
    let fetch = |path: &str| {
        route.clone().oneshot(
            Request::get(format!("/api/dependency-matrix{path}snapshot={snapshot}"))
                .body(Body::empty())
                .unwrap(),
        )
    };
    let visible = json_response(fetch("?").await.unwrap()).await;
    let evidence = evidence_endpoint(&snapshot, &visible, 0);
    let summary = json_response(fetch("/project?").await.unwrap()).await;
    assert_eq!(summary["snapshot"], snapshot);
    assert_eq!(summary["lookup_counts"]["selected"], 301);
    assert_eq!(summary["lookup_counts"]["checked"], 301);
    assert_eq!(summary["coverage"]["typescript"]["scanned"], 301);
    assert!(summary.get("cells").is_none());
    let response = route
        .clone()
        .oneshot(Request::get(evidence).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = fetch("?stream=true&")
        .await
        .unwrap()
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    let event: serde_json::Value =
        serde_json::from_str(std::str::from_utf8(&body).unwrap().lines().last().unwrap()).unwrap();
    let grid = &event["matrix"];
    assert_eq!(grid["lookup_counts"]["selected"], 301);
    assert_eq!(grid["lookup_counts"]["reused"], 301);
    assert_eq!(grid["cells"][0]["count"], 300);
    assert_eq!(grid["cells"][1]["count"], 1);
}

#[tokio::test]
async fn dense_source_only_pages_automatically_request_the_full_pass() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let imports = "import './target.ts';\n".repeat(145);
    for scan in ["project", "page"] {
        let (app, snapshot) = matrix_application(
            root.path(),
            cache.path(),
            &[("app.ts", &imports), ("target.ts", "")],
        );
        app.set_matrix_limits(serde_json::from_value(serde_json::json!({"scan":scan})).unwrap())
            .unwrap();
        let grid = json_response(
            router(app)
                .oneshot(
                    Request::get(format!(
                        "/api/dependency-matrix?source_only=true&snapshot={snapshot}"
                    ))
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(grid["source_pending"] == true, scan == "project");
    }
}

#[tokio::test]
async fn a_background_source_page_reopens_with_its_complete_evidence() {
    let _inspector = INSPECTOR.lock().await;
    let root = tempfile::tempdir().unwrap();
    let storage = tempfile::tempdir().unwrap();
    let imports = "import './target.ts';\n".repeat(155);
    let (app, snapshot) = matrix_application(
        root.path(),
        storage.path(),
        &[("client.ts", &imports), ("target.ts", "")],
    );
    app.set_matrix_cache_file(storage.path().join("matrix.json"))
        .unwrap();
    let route = router(app);
    let fetch = |path: &str| {
        route.clone().oneshot(
            Request::get(format!("/api/dependency-matrix{path}snapshot={snapshot}"))
                .body(Body::empty())
                .unwrap(),
        )
    };
    let background = json_response(fetch("/project?").await.unwrap()).await;
    assert_eq!(background["coverage"]["typescript"]["scanned"], 2);
    let opened = json_response(fetch("?resume=true&source_only=true&").await.unwrap()).await;
    assert_eq!(opened["saved_scan"], true);
    assert_eq!(opened["cells"][0]["count"], 155);
    let uri = evidence_endpoint(&snapshot, &opened, 0);
    let detail = json_response(
        route
            .oneshot(
                Request::get(format!("{uri}&offset=154"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(detail["items"][0]["line"], 155);
}

#[tokio::test]
async fn project_cache_rejects_a_change_in_source_backing() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("client.ts"),
        "import './target.ts';\n".repeat(150),
    )
    .unwrap();
    std::fs::write(root.path().join("target.ts"), "export const x = 1;").unwrap();
    std::fs::write(root.path().join("big.py"), " ".repeat(300_000)).unwrap();
    let start = |spooled: bool| {
        let mut directory = Directory::open(root.path()).unwrap();
        if spooled {
            let spool = vizzi::source_spool::SourceSpool::new(cache.path(), 1024 * 1024).unwrap();
            directory = directory.with_spool(Arc::new(spool)).unwrap();
        }
        let engine = Engine::new(directory, Cache::new(cache.path().into()), 1).unwrap();
        let app = Arc::new(Application::new("matrix".into()).unwrap());
        app.publish(
            app.request(),
            engine.refresh(None, &|| false).unwrap().unwrap(),
        );
        app.set_matrix_cache_file(cache.path().join("matrix.json"))
            .unwrap();
        let id = app.snapshot().unwrap().id().as_str().to_owned();
        (router(app), id)
    };
    let (backed, snapshot) = start(true);
    let request = |path: &str| {
        Request::get(format!("/api/dependency-matrix{path}snapshot={snapshot}"))
            .body(Body::empty())
            .unwrap()
    };
    let warmed = json_response(backed.oneshot(request("/project?")).await.unwrap()).await;
    assert_eq!(warmed["coverage"]["typescript"]["scanned"], 2);
    let (resident, current) = start(false);
    assert_eq!(current, snapshot);
    let initial = json_response(
        resident
            .clone()
            .oneshot(request("?source_only=true&resume=true&"))
            .await
            .unwrap(),
    )
    .await;
    assert!(initial.get("saved_scan").is_none());
    assert_eq!(initial["cells"][0]["count"], 128);
    let full = json_response(resident.oneshot(request("/project?")).await.unwrap()).await;
    assert_eq!(full["coverage"]["typescript"]["scanned"], 2);
    let (backed, current) = start(true);
    assert_eq!(current, snapshot);
    let grid = json_response(
        backed
            .clone()
            .oneshot(request("?source_only=true&resume=true&"))
            .await
            .unwrap(),
    )
    .await;
    // The first backed page is still compatible after the resident scan.
    assert_eq!(grid["saved_scan"], true);
    assert_eq!(grid["coverage"]["typescript"]["skipped"], 0);
    assert_eq!(grid["cells"][0]["count"], 150);
    assert_eq!(grid["coverage"]["python"]["largest_skipped_code_kib"], 293);
    std::fs::write(root.path().join("client.ts"), "changed on disk").unwrap();
    let uri = evidence_endpoint(&snapshot, &grid, 0);
    let page = json_response(
        backed
            .oneshot(
                Request::get(format!("{uri}&offset=127"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(page["items"][0]["written"], "'./target.ts'");
}

#[tokio::test]
async fn project_cache_promotes_a_warmed_page_only_after_the_reader_opens_it() {
    let root = tempfile::tempdir().unwrap();
    let storage = tempfile::tempdir().unwrap();
    let paths: Vec<_> = (0..65).map(|i| format!("dir{i:02}/client.ts")).collect();
    let files: Vec<_> = paths
        .iter()
        .map(|path| (path.as_str(), "export const a = 1;"))
        .collect();
    let (app, snapshot) = matrix_application(root.path(), storage.path(), &files);
    app.set_matrix_cache_limits(toml::from_str("[disk]\npages=2").unwrap())
        .unwrap();
    app.set_matrix_cache_file(storage.path().join("matrix.json"))
        .unwrap();
    let route = router(app);
    let fetch = |path: &str, offset| {
        route.clone().oneshot(
            Request::get(format!(
                "/api/dependency-matrix{path}snapshot={snapshot}&offset={offset}"
            ))
            .body(Body::empty())
            .unwrap(),
        )
    };
    let open = "?source_only=true&resume=true&";
    for offset in [0, 32] {
        let background = json_response(fetch("/project?", offset).await.unwrap()).await;
        assert_eq!(background["offset"], offset);
    }
    assert_eq!(
        json_response(fetch(open, 32).await.unwrap()).await["saved_scan"],
        true
    );
    let _ = json_response(fetch("/project?", 0).await.unwrap()).await;
    let result = fetch("?stream=true&", 64)
        .await
        .unwrap()
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    let last = std::str::from_utf8(&result)
        .unwrap()
        .lines()
        .last()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(last).unwrap()["matrix"]["offset"],
        64
    );
    assert_eq!(
        json_response(fetch(open, 32).await.unwrap()).await["saved_scan"],
        true
    );
    assert!(
        json_response(fetch(open, 0).await.unwrap())
            .await
            .get("saved_scan")
            .is_none()
    );
}

#[tokio::test]
async fn spooled_matrix_matches_resident_source_and_provider_evidence() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let files = [
        ("app.ts", "import './target.ts'; value();"),
        ("target.ts", "export function value() {}"),
        ("main.rs", "mod helpers;"),
        ("helpers.rs", ""),
        ("Cargo.toml", "[dependencies]\nlocal={path='pkg'}"),
        ("pkg/Cargo.toml", "[package]\nname='local'"),
        ("go.mod", "module example.org/pkg\n"),
        (
            "cmd/main.go",
            "package main\nimport \"example.org/pkg/util\"\n",
        ),
        ("util/x.go", "package util\n"),
        ("client.rb", "require_relative 'missing'"),
    ];
    let (resident, snapshot) = matrix_application(root.path(), cache.path(), &files);
    let spool = vizzi::source_spool::SourceSpool::new(cache.path(), 1024 * 1024).unwrap();
    let dir = Directory::open(root.path())
        .unwrap()
        .with_spool(Arc::new(spool))
        .unwrap();
    let engine = Engine::new(dir, Cache::new(cache.path().into()), 1).unwrap();
    let backed = Arc::new(Application::new("backed".into()).unwrap());
    backed.publish(
        backed.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    for semantic in [false, true] {
        let mut expected = None;
        for app in [&resident, &backed] {
            let mut route = router(app.clone());
            if semantic {
                route = route.layer(Extension(
                    Arc::new(AllDefinitions::default()) as Arc<dyn Provider>
                ));
            }
            let grid =
                json_response(route.oneshot(matrix_request(&snapshot, ".")).await.unwrap()).await;
            if let Some(ref initial) = expected {
                assert_eq!(&grid, initial);
            } else {
                assert!(!grid["cells"].as_array().unwrap().is_empty());
                expected = Some(grid);
            }
        }
    }
}

#[tokio::test]
async fn session_settings_preview_and_scan_share_file_eligibility_without_changing_launch_defaults()
{
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let large = format!("import './target.ts';\n{}", " ".repeat(257 * 1024));
    let ruby = format!("require_relative 'target'\n{}", " ".repeat(270 * 1024));
    std::fs::write(root.path().join("invalid.ts"), vec![0xff; 278000]).unwrap();
    let (app, snapshot) = matrix_application(
        root.path(),
        cache.path(),
        &[
            ("client.ts", &large),
            ("client.rb", &ruby),
            ("target.ts", ""),
            ("target.rb", ""),
            ("skip.java", &" ".repeat(270 * 1024)),
            ("README.md", &" ".repeat(270 * 1024)),
        ],
    );
    let route = router(app);
    let fetch = |query: &str| {
        route.clone().oneshot(
            Request::get(format!("/api/dependency-matrix{query}snapshot={snapshot}"))
                .body(Body::empty())
                .unwrap(),
        )
    };
    let preview = json_response(fetch("/preview?from=256&to=272&").await.unwrap()).await;
    assert_eq!(preview["count"], 2);
    assert_eq!(preview["files"][0]["path"], "client.rb");
    assert_eq!(preview["files"][1]["kib"], 258);
    let params = "?source_only=true&limits=%7B%22max-file-kib%22%3A272%7D&";
    let grid = json_response(fetch(params).await.unwrap()).await;
    assert_eq!(grid["cells"].as_array().unwrap().len(), 2);
    let baseline = json_response(fetch("?source_only=true&").await.unwrap()).await;
    assert_eq!(baseline["cells"].as_array().unwrap().len(), 0);
    let summary = json_response(
        fetch("/project?limits=%7B%22max-file-kib%22%3A272%7D&")
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(summary["coverage"]["ruby"]["scanned"], 2);
    assert_eq!(
        fetch("?limits=%7B%22max-file-kib%22%3A0%7D&")
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        fetch("/preview?from=256&to=32769&").await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn session_position_limits_do_not_poison_other_views_or_repeat_identical_lookups() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let provider = Arc::new(AllDefinitions::default());
    let (route, snapshot) = matrix_router(
        root.path(),
        cache.path(),
        &[
            ("client.ts", "value(); value();"),
            ("lib.rs", "fn f(){value(); value();}"),
            ("target.ts", ""),
        ],
        provider.clone(),
    );
    for (limit, selected, reused) in [(1, 2, 0), (0, 0, 0), (2, 4, 2), (1, 2, 2)] {
        let uri = format!(
            "/api/dependency-matrix?snapshot={snapshot}&stream=true&limits=%7B%22semantic-positions-per-file%22%3A{limit}%7D"
        );
        let bytes = route
            .clone()
            .oneshot(Request::get(uri).body(Body::empty()).unwrap())
            .await
            .unwrap()
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes();
        let event: serde_json::Value =
            serde_json::from_str(std::str::from_utf8(&bytes).unwrap().lines().last().unwrap())
                .unwrap();
        assert_eq!(event["matrix"]["lookup_counts"]["selected"], selected);
        assert_eq!(event["matrix"]["lookup_counts"]["reused"], reused);
    }
    assert_eq!(provider.requests.load(Ordering::Relaxed), 4);
}

#[tokio::test]
async fn spooled_and_resident_definitions_validate_utf16_after_a_lone_carriage_return() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("client.ts"), "value();").unwrap();
    std::fs::write(root.path().join("target.ts"), "x\rlongname\nz").unwrap();
    for backed in [false, true] {
        let mut dir = Directory::open(root.path()).unwrap();
        if backed {
            let spool = vizzi::source_spool::SourceSpool::new(cache.path(), 1024 * 1024).unwrap();
            dir = dir.with_spool(Arc::new(spool)).unwrap();
        }
        let engine = Engine::new(dir, Cache::new(cache.path().into()), 1).unwrap();
        let app = Arc::new(Application::new("cr".into()).unwrap());
        app.publish(
            app.request(),
            engine.refresh(None, &|| false).unwrap().unwrap(),
        );
        let snapshot = app.snapshot().unwrap();
        for (character, expected) in [(4, 1), (9, 0)] {
            let provider = AllDefinitions {
                position: Some(Position { line: 1, character }),
                ..Default::default()
            };
            let route =
                router(app.clone()).layer(Extension(Arc::new(provider) as Arc<dyn Provider>));
            let grid = json_response(
                route
                    .oneshot(matrix_request(snapshot.id().as_str(), "."))
                    .await
                    .unwrap(),
            )
            .await;
            assert_eq!(grid["cells"].as_array().unwrap().len(), expected);
        }
    }
}

#[tokio::test]
async fn filtering_spooled_evidence_reuses_blocks_across_occurrences_and_files() {
    let _inspector = INSPECTOR.lock().await;
    let root = tempfile::tempdir().unwrap();
    let storage = tempfile::tempdir().unwrap();
    let spool =
        Arc::new(vizzi::source_spool::SourceSpool::new(storage.path(), 1024 * 1024).unwrap());
    let sources = root.path().join("src");
    std::fs::create_dir(&sources).unwrap();
    let imports = "import './x.ts';\n".repeat(4000);
    std::fs::write(sources.join("a.ts"), &imports).unwrap();
    let second = "import './y.ts';\n";
    std::fs::write(sources.join("b.ts"), second).unwrap();
    for file in ["x.ts", "y.ts"] {
        std::fs::write(sources.join(file), "").unwrap();
    }
    let dir = Directory::open(root.path())
        .unwrap()
        .with_spool(spool.clone())
        .unwrap();
    let engine = Engine::new(dir, Cache::new(storage.path().into()), 1).unwrap();
    let app = Arc::new(Application::new("spooled".into()).unwrap());
    app.publish(
        app.request(),
        engine.refresh(None, &|| false).unwrap().unwrap(),
    );
    let snapshot = app.snapshot().unwrap().id().as_str().to_owned();
    let route = router(app);
    let response = route
        .clone()
        .oneshot(
            Request::get(format!(
                "/api/dependency-matrix?snapshot={snapshot}&stream=true"
            ))
            .body(Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let finished: serde_json::Value =
        serde_json::from_str(std::str::from_utf8(&bytes).unwrap().lines().last().unwrap()).unwrap();
    assert_eq!(finished["matrix"]["cells"][0]["count"], 4001);
    let uri = evidence_endpoint(&snapshot, &finished["matrix"], 0);
    let before = spool.stats().read_bytes;
    let result = json_response(
        route
            .oneshot(
                Request::get(format!("{uri}&filter=y.ts"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(result["total"], 1);
    assert_eq!(result["items"][0]["written"], "'./y.ts'");
    let read = spool.stats().read_bytes - before;
    assert_eq!(
        read,
        imports.len() + second.len(),
        "both files should be read once"
    );
}

#[tokio::test]
async fn unsupported_encoding_does_not_discard_complete_source_pages() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("invalid.ts"), [0xff]).unwrap();
    let imports = "import './target.ts';\n".repeat(145);
    for warm in [true, false] {
        let (app, id) = matrix_application(
            root.path(),
            cache.path(),
            &[("client.ts", &imports), ("target.ts", "")],
        );
        app.set_matrix_cache_file(cache.path().join("matrix.json"))
            .unwrap();
        let path = if warm {
            "/project?"
        } else {
            "?source_only=true&resume=true&"
        };
        let grid = json_response(
            router(app)
                .oneshot(
                    Request::get(format!("/api/dependency-matrix{path}snapshot={id}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(grid["coverage"]["typescript"]["skipped"], 1);
        if !warm {
            assert_eq!(grid["saved_scan"], true);
            assert_eq!(grid["cells"][0]["count"], 145);
            assert!(
                grid["coverage_groups"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|group| group["reason"] == "unsupported_encoding")
            );
        }
    }
}

#[derive(Debug)]
struct Unreadable;

impl vizzi_core::model::SourceReader for Unreadable {
    fn read_at(&self, _: usize, _: &mut [u8]) -> Result<(), vizzi_core::model::SourceReadError> {
        Err(vizzi_core::model::SourceReadError::ShortRead)
    }
}

#[tokio::test]
async fn failed_source_reads_outside_the_page_cannot_be_checkpointed() {
    use vizzi_core::{
        model::{CapturePolicyId, CapturedSource, WorkspaceId},
        policy::{Classification, Provenance},
    };
    for damaged in ["target.ts", "app/Cargo.toml"] {
        let cache = tempfile::tempdir().unwrap();
        let provider = Arc::new(AllDefinitions::default());
        for broken in [true, false] {
            let workspace = WorkspaceId::derive(&[b"transient source"]);
            let spool = vizzi::source_spool::SourceSpool::new(cache.path(), 1024 * 1024).unwrap();
            let docs = [
                ("target.ts", "typescript", "export const value = 1;"),
                (
                    "app/Cargo.toml",
                    "cargo",
                    "[dependencies]\nlocal = { path = '../pkg' }",
                ),
                ("pkg/Cargo.toml", "cargo", "[package]\nname='local'"),
                (
                    "app/src/lib.rs",
                    "rust",
                    "use std::fmt::Debug; use local::Wanted;",
                ),
                ("app/src/code.ts", "typescript", "import '../../target.ts';"),
            ]
            .into_iter()
            .map(|(path, language, source)| {
                let input = CapturedSource::capture(source.as_bytes().to_vec(), None);
                let input = if path != damaged {
                    input
                } else if broken {
                    input.with_backing(Arc::new(Unreadable))
                } else {
                    spool.persist(input).unwrap()
                };
                Arc::new(
                    Document::capture_source(
                        workspace.clone(),
                        path.into(),
                        input,
                        vec![],
                        Classification::Assigned {
                            language: language.into(),
                            provenance: Provenance::Extension {
                                extension: "fixture".into(),
                            },
                        },
                    )
                    .unwrap(),
                )
            })
            .collect();
            let capture = Arc::new(
                Snapshot::new(workspace, docs, CapturePolicyId::derive(&[b"policy"])).unwrap(),
            );
            let id = capture.id().clone();
            let app = Arc::new(Application::new("backing".into()).unwrap());
            app.publish(
                app.request(),
                vizzi::engine::Refresh {
                    snapshot: capture,
                    directories: None,
                    measurements: Default::default(),
                },
            );
            app.set_matrix_limits(vizzi_core::dependency_matrix::MatrixLimits {
                semantic_positions_per_file: Some(1),
                ..Default::default()
            })
            .unwrap();
            app.set_matrix_cache_file(cache.path().join("matrix.json"))
                .unwrap();
            let route = router(app).layer(Extension(provider.clone() as Arc<dyn Provider>));
            let fetch = |options: &str| {
                route.clone().oneshot(
                    Request::get(format!(
                        "/api/dependency-matrix?snapshot={}&scope=app/src&{options}",
                        id.as_str()
                    ))
                    .body(Body::empty())
                    .unwrap(),
                )
            };
            if !broken {
                let opened =
                    json_response(fetch("source_only=true&resume=true").await.unwrap()).await;
                assert!(
                    opened.get("saved_scan").is_none(),
                    "{damaged} caused a saved incomplete page"
                );
            }
            let bytes = fetch("stream=true")
                .await
                .unwrap()
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes();
            let end: serde_json::Value =
                serde_json::from_str(std::str::from_utf8(&bytes).unwrap().lines().last().unwrap())
                    .unwrap();
            let groups = end["matrix"]["coverage_groups"].as_array().unwrap();
            assert_eq!(
                groups
                    .iter()
                    .any(|group| group["reason"] == "source_unavailable"),
                broken,
                "{damaged}: {groups:?}"
            );
            assert!(
                !groups
                    .iter()
                    .any(|group| group["reason"] == "provider_unavailable")
            );
        }
    }
}
