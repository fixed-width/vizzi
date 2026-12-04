//! Thin investigation and verified-editor HTTP adapter.
use crate::companion::{Companion, CompanionError, EditInvestigation, OpenSource, PinEvidence};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use std::sync::Arc;
use vizzi_core::investigation::EvidenceOrigin;
static DEPENDENCY_READS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
static WORK: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
static EDITORS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
#[derive(Debug)]
struct Error(CompanionError);
impl From<CompanionError> for Error {
    fn from(e: CompanionError) -> Self {
        Self(e)
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match self.0 {
            CompanionError::Invalid(_) => StatusCode::BAD_REQUEST,
            CompanionError::Conflict(_) => StatusCode::CONFLICT,
            CompanionError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            CompanionError::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
            CompanionError::Editor(_) => StatusCode::BAD_GATEWAY,
        };
        let message = crate::review_application::clip(&self.0.to_string(), 512).0;
        (status, Json(serde_json::json!({"message":message}))).into_response()
    }
}
pub(super) fn router(
    app: Arc<Companion>,
    search: Arc<crate::question_search::QuestionSearch>,
    structure: Arc<crate::structural::StructureHost>,
    history: Arc<crate::function_history::FunctionHistory>,
) -> Router {
    let history_start = history.clone();
    let history_step = history.clone();
    let history_select = history.clone();
    let history_confirm = history.clone();
    let history_lineage = history.clone();
    let comparison_start = history.clone();
    let comparison_windows = history.clone();
    let captured_calls = history.clone();
    let refresh = structure.clone();
    let file_functions = structure.clone();
    let definitions = structure.clone();
    let java_project = structure.clone();
    let java_import = structure.clone();
    let csharp_status = structure.clone();
    let csharp_permission = structure.clone();
    let references = structure.clone();
    let capabilities = structure.clone();
    let dependency_windows = structure.clone();
    let dependency_locations = structure.clone();
    let dependency_verification = structure.clone();
    let dependency_editor = app.clone();
    let editor_calls = structure.clone();
    Router::new()
        .route("/api/captured-functions",post(move |Json(request):Json<crate::function_history::CapturedRequest>|{let history=captured_calls.clone();async move{work(move||history.captured_query(&request)).await}}))
        .route("/api/function-comparisons",post(move |Json(request):Json<crate::function_history::CompareRequest>|{let history=comparison_start.clone();async move{work(move||history.compare(&request)).await}}))
        .route("/api/function-comparisons/window",get(move |Query(binding):Query<crate::function_history::ComparisonWindow>,Query(query):Query<vizzi_core::projection::WindowQuery>|{let history=comparison_windows.clone();async move{work(move||history.comparison_window(&binding,&query)).await}}))
        .route("/api/function-history",post(move |Json(request):Json<crate::function_history::Request>|{let history=history_start.clone();async move{work(move||history.start(&request)).await}}))
        .route("/api/function-history/step",post(move |Json(request):Json<crate::function_history::Step>|{let history=history_step.clone();async move{work(move||history.step(&request)).await}}))
        .route("/api/function-history/select",post(move |Json(request):Json<crate::function_history::SelectRevision>|{let history=history_select.clone();async move{work(move||history.select_revision(&request)).await}}))
        .route("/api/function-history/confirm",post(move |Json(request):Json<crate::function_history::ConfirmRevision>|{let history=history_confirm.clone();async move{work(move||history.confirm_revision(&request)).await}}))
        .route("/api/function-history/lineage",post(move |Json(request):Json<crate::function_history::LineageRequest>|{let history=history_lineage.clone();async move{work(move||history.lineage(&request)).await}}))
        .route("/api/function-history/window",get(move |Query(binding):Query<HistoryWindow>,Query(query):Query<vizzi_core::projection::WindowQuery>|{let history=history.clone();async move{work(move||history.window(&binding.token,&binding.snapshot,&binding.file,&binding.version,&query)).await}}))
        .route("/api/editor/call",post(move|Json(request):Json<crate::structural::editor::Request>|{let structure=editor_calls.clone();async move{work(move||structure.editor_call(&request)).await}}).layer(DefaultBodyLimit::max(16*1024*1024)))
        .route("/api/dependency/window",get(move |Query(binding):Query<DependencyWindow>,Query(query):Query<vizzi_core::projection::WindowQuery>|{let app=dependency_windows.clone();async move{dependency_read(move||app.dependency_window(&binding.snapshot,&binding.file,&binding.version,&query)).await}}))
        .route("/api/dependency/editor",post(move |Json(request):Json<OpenSource>|{let structure=dependency_locations.clone();let app=dependency_editor.clone();async move{editor_handoff(move||app.open_verified_location(&structure.dependency_editor_location(&request)?)).await}}))
        .route("/api/dependency/verify-archive",post(move |Json(request):Json<ArchiveVerification>|{let structure=dependency_verification.clone();async move{
            dependency_read(move||structure.verify_editor_archive(&request.capture)).await.map(|_|StatusCode::NO_CONTENT)
        }}))
        .route("/api/investigation", get(view).post(edit))
        .route("/api/discovery", get(discover))
        .route("/api/structure", get(move || {let capabilities=capabilities.clone();async move {Json(serde_json::json!({"trial":true,"resolution":"candidate_only","call_languages":capabilities.call_languages(),"definition_provider":capabilities.definitions_available(),"java_project_import":capabilities.supports_java_project_import()}))}}).post(move |Json(request):Json<crate::structural::Request>| {let structure=structure.clone();async move {work(move ||structure.query(&request)).await}}))
        .route("/api/file-functions", post(move |Json(request):Json<crate::structural::FileFunctionsRequest>| {
            let structure=file_functions.clone();
            async move {work(move || structure.file_functions(&request)).await}
        }))
        .route("/api/java-project", get(move || {let java_project=java_project.clone();async move {Json(java_project.java_project())}})
            .post(move |headers:HeaderMap,Json(request):Json<JavaProjectImport>| {let java_import=java_import.clone();async move{
                if !same_loopback_origin(&headers) {
                    return Err(Error(CompanionError::Invalid("Java project import requires a same-origin workspace action".into())));
                }
                work(move ||java_import.import_java_project(&request.snapshot)).await
            }}))
        .route("/api/csharp-project", get(move || {let structure=csharp_status.clone();async move {
            Json(structure.csharp_project_loading().and_then(|project|project.decision()))
        }}).post(move |headers:HeaderMap,Json(request):Json<CSharpPermission>| {let structure=csharp_permission.clone();async move {
            if !same_loopback_origin(&headers) {
                return Err(Error(CompanionError::Invalid("C# project loading permission requires a same-origin workspace action".into())));
            }
            work(move || structure.csharp_project_loading()
                .ok_or_else(|| CompanionError::Invalid("No C# project loading decision is needed".into()))?
                .save(request.allow).map_err(CompanionError::Storage)).await
        }}).layer(DefaultBodyLimit::max(1024)))
        .route("/api/visual/refresh", post({let structure=refresh.clone();move |Json(request):Json<crate::structural::live::Request>|{let structure=structure.clone();async move{work(move ||structure.refresh(&request)).await}}}).layer(DefaultBodyLimit::max(192*1024)))
        .route("/api/call-definition", post(move |Json(request):Json<crate::structural::DefinitionRequest>| {let definitions=definitions.clone();async move {work(move ||definitions.definition(&request)).await}}))
        .route("/api/references",post(move |Json(request):Json<crate::structural::references::ReferenceRequest>|{let references=references.clone();async move{work(move||references.references(&request)).await}}))
        .route(
            "/api/search",
            get(|| async {
                Json(serde_json::json!({"trial":true,"question_bytes":2048,"result_limit":8}))
            })
            .post(
                move |Json(request): Json<crate::question_search::SearchRequest>| {
                    let search = search.clone();
                    async move { work(move || search.search(&request)).await }
                },
            ),
        )
        .route("/api/search/evidence", post(pin_current))
        .route("/api/investigation/lookup", get(lookup))
        .route("/api/investigation/evidence", post(pin))
        .route("/api/investigation/evidence/{id}/source", get(saved_source))
        .route("/api/investigation/evidence/{id}/return", get(return_destination))
        .route("/api/investigation/evidence/{id}/open", post(open))
        .route("/api/editor/open", post(open_source))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(axum::middleware::map_response(
            |mut response: Response| async move {
                response.headers_mut().insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("no-store"),
                );
                response.headers_mut().insert(
                    header::X_CONTENT_TYPE_OPTIONS,
                    header::HeaderValue::from_static("nosniff"),
                );
                response
            },
        ))
        .with_state(app)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JavaProjectImport {
    snapshot: String,
}

fn same_loopback_origin(headers: &HeaderMap) -> bool {
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let expected = format!("http://{host}");
    let Ok(url) = url::Url::parse(&expected) else {
        return false;
    };
    matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
        && headers
            .get(header::ORIGIN)
            .is_some_and(|origin| origin == expected.as_str())
}

#[cfg(test)]
#[test]
fn java_import_origin_requires_the_same_loopback_host_and_port() {
    let valid = |host, origin| {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, axum::http::HeaderValue::from_static(host));
        if let Some(origin) = origin {
            headers.insert(header::ORIGIN, axum::http::HeaderValue::from_static(origin));
        }
        same_loopback_origin(&headers)
    };
    assert!(valid("127.0.0.1:7474", Some("http://127.0.0.1:7474")));
    assert!(valid("localhost:4000", Some("http://localhost:4000")));
    assert!(!valid("localhost:4000", None));
    assert!(!valid("localhost:4000", Some("http://localhost:4040")));
    assert!(!valid(
        "example.invalid:4000",
        Some("http://example.invalid:4000")
    ));
}
#[derive(Deserialize)]
struct DependencyWindow {
    snapshot: String,
    file: String,
    version: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CSharpPermission {
    allow: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchiveVerification {
    capture: String,
}
#[derive(Deserialize)]
struct HistoryWindow {
    token: String,
    snapshot: String,
    file: String,
    version: String,
}
async fn work<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, CompanionError> + Send + 'static,
) -> Result<Json<T>, Error> {
    let permit = WORK.try_acquire().map_err(|_| {
        Error(CompanionError::Unavailable(
            "Investigation operation is busy; retry".into(),
        ))
    })?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        job().map(Json).map_err(Error)
    })
    .await
    .map_err(|e| Error(CompanionError::Unavailable(e.to_string())))?
}
async fn view(State(app): State<Arc<Companion>>) -> Json<crate::companion::CompanionView> {
    Json(app.view())
}
async fn discover(
    State(app): State<Arc<Companion>>,
    Query(query): Query<vizzi_core::discovery::DiscoveryQuery>,
) -> Result<Json<vizzi_core::discovery::Discovery>, Error> {
    work(move || app.discover(&query)).await
}
#[derive(Deserialize)]
struct Lookup {
    path: String,
}
async fn lookup(
    State(app): State<Arc<Companion>>,
    Query(query): Query<Lookup>,
) -> Result<Json<crate::companion::SourceMatch>, Error> {
    work(move || app.lookup(&query.path)).await
}
async fn edit(
    State(app): State<Arc<Companion>>,
    Json(edit): Json<EditInvestigation>,
) -> Result<Json<crate::companion::CompanionView>, Error> {
    work(move || {
        app.edit(edit)?;
        Ok(app.view())
    })
    .await
}
async fn pin(
    State(app): State<Arc<Companion>>,
    Json(request): Json<PinEvidence>,
) -> Result<Json<serde_json::Value>, Error> {
    work(move || {
        let id = app.pin(request)?;
        Ok(serde_json::json!({"id":id,"view":app.view()}))
    })
    .await
}
async fn pin_current(
    State(app): State<Arc<Companion>>,
    Json(request): Json<PinEvidence>,
) -> Result<Json<serde_json::Value>, Error> {
    work(move || {
        let id = app.pin_current(request)?;
        Ok(serde_json::json!({"id":id,"view":app.view()}))
    })
    .await
}
async fn saved_source(
    State(app): State<Arc<Companion>>,
    Path(id): Path<u32>,
) -> Result<Json<Vec<crate::companion::SavedSourceLine>>, Error> {
    work(move || app.saved_source(id)).await
}
async fn return_destination(
    State(app): State<Arc<Companion>>,
    Path(id): Path<u32>,
) -> Result<Json<serde_json::Value>, Error> {
    let (origin, target) = app.return_target(id)?;
    let mut fragment = url::form_urlencoded::Serializer::new(String::new());
    fragment
        .append_pair("snapshot", &target.snapshot)
        .append_pair("version", &target.version)
        .append_pair("line", &target.line.to_string());
    let page = match origin {
        EvidenceOrigin::SourceBrowser => {
            fragment.append_pair("editor-file", &target.file);
            "/explore"
        }
        EvidenceOrigin::CallWorkspace { declaration } => {
            fragment
                .append_pair("file", &target.file)
                .append_pair("saved-bubble", declaration.as_str());
            "/workspace"
        }
    };
    Ok(Json(
        serde_json::json!({"href": format!("{page}#{}", fragment.finish())}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}
async fn open(
    State(app): State<Arc<Companion>>,
    Path(id): Path<u32>,
    Json(_): Json<Empty>,
) -> Result<Json<serde_json::Value>, Error> {
    editor_handoff(move || app.open(id)).await
}
async fn open_source(
    State(app): State<Arc<Companion>>,
    Json(request): Json<OpenSource>,
) -> Result<Json<serde_json::Value>, Error> {
    editor_handoff(move || app.open_source(&request)).await
}
async fn editor_handoff(
    job: impl FnOnce() -> Result<(), CompanionError> + Send + 'static,
) -> Result<Json<serde_json::Value>, Error> {
    let permit = EDITORS.try_acquire().map_err(|_| {
        Error(CompanionError::Unavailable(
            "An editor handoff is already running".into(),
        ))
    })?;
    work(move || {
        let _permit = permit;
        job()?;
        Ok(serde_json::json!({"requested":true}))
    })
    .await
}

async fn dependency_read<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, CompanionError> + Send + 'static,
) -> Result<Json<T>, Error> {
    let permit = DEPENDENCY_READS
        .acquire()
        .await
        .map_err(|_| Error(CompanionError::Unavailable("Source reader closed".into())))?;
    let result = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        job()
    })
    .await
    .map_err(|e| Error(CompanionError::Unavailable(e.to_string())))?;
    result.map(Json).map_err(Error)
}
