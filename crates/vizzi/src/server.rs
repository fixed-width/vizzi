//! HTTP and diagnostic transports over the same read-only application handlers.

use crate::application::Application;
use axum::{
    Json, Router,
    body::Body,
    extract::{Query, State},
    http::{StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::get,
};
use serde::Deserialize;
use std::sync::{Arc, OnceLock};
use vizzi_core::query::{MatchPage, RepositoryPage, RepositoryQuery, SourceView, View, ViewQuery};
use vizzi_core::{
    model::SnapshotId,
    projection::{Window, WindowQuery},
};

type ApiError = (StatusCode, String);
mod companion;
mod dependency_matrix;
mod handoff;
mod review;
mod service_map;

/// Serves deferred HTTP exploration and review through one native host.
pub fn router_with_host(
    host: Arc<crate::host::Host>,
    reviews: Arc<crate::review_application::ReviewApplication>,
) -> Router {
    let activation = Router::new()
        .route("/api/workspace/start", axum::routing::post(start_workspace))
        .layer(axum::extract::DefaultBodyLimit::max(1024))
        .with_state(host.clone());
    router_with_reviews(host.application(), reviews).merge(activation)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartWorkspace {}
async fn start_workspace(
    State(host): State<Arc<crate::host::Host>>,
    Json(_): Json<StartWorkspace>,
) -> impl IntoResponse {
    host.activate();
    (
        StatusCode::ACCEPTED,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        Json(host.application().status()),
    )
}

/// Adds investigation and editor operations to the host-aware local transport.
pub fn router_with_companion(
    host: Arc<crate::host::Host>,
    reviews: Arc<crate::review_application::ReviewApplication>,
    investigation: Arc<crate::companion::Companion>,
) -> Router {
    router_with_definitions(host, reviews, investigation, None)
}
/// Adds an explicitly configured definition provider to the companion host.
pub fn router_with_definitions(
    host: Arc<crate::host::Host>,
    reviews: Arc<crate::review_application::ReviewApplication>,
    investigation: Arc<crate::companion::Companion>,
    definitions: Option<Arc<dyn crate::definitions::Provider>>,
) -> Router {
    let search = Arc::new(crate::question_search::QuestionSearch::new(host.clone()));
    let structure = Arc::new(match definitions.clone() {
        Some(provider) => {
            crate::structural::StructureHost::with_definitions(host.clone(), provider)
        }
        None => crate::structural::StructureHost::new(host.clone()),
    });
    let handoffs = handoff::router(host.clone(), structure.clone());
    let history = Arc::new(crate::function_history::FunctionHistory::with_structure(
        host.clone(),
        structure.clone(),
    ));
    let router = router_with_host(host, reviews)
        .merge(companion::router(investigation, search, structure, history))
        .merge(handoffs);
    match definitions {
        Some(provider) => router.layer(axum::Extension(provider)),
        None => router,
    }
}

/// Adds comparison operations to the live workspace router without sharing status schemas.
pub fn router_with_reviews(
    application: Arc<Application>,
    reviews: Arc<crate::review_application::ReviewApplication>,
) -> Router {
    router(application).merge(review::router(reviews))
}

/// Builds the local browser host, also usable through in-process requests.
pub fn router(application: Arc<Application>) -> Router {
    Router::new()
        .route("/api/status", get(status)).route("/api/view", get(view)).route("/api/source", get(source))
        .route("/api/matches", get(matches))
        .route("/api/repository", get(repository))
        .route("/api/events", get(events)).route("/api/window",get(window))
        .route("/api/inspection", get(inspection))
        .route("/", get(source_browser))
        .route("/explore", get(visual_workspace))
        .route("/workspace", get(visual_workspace))
        .route("/explore.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/explore.js")) }))
        .route("/api/dependency-matrix", get(dependency_matrix::load))
        .route("/api/dependency-matrix/preview", get(dependency_matrix::preview))
        .route("/api/dependency-matrix/project", get(dependency_matrix::project))
        .route("/api/service-map", service_map::routes())
        .route("/api/service-map/code", get(service_map::code))
        .route("/api/architecture/relationships", axum::routing::post(service_map::relationships)
            .layer::<_,std::convert::Infallible>(axum::Extension(Arc::new(vizzi_core::architecture::relationships::Catalog::default())))
            .layer(axum::extract::DefaultBodyLimit::max(5 * 1024 * 1024)))
        .route("/api/architecture/availability", get(service_map::availability)
            .layer::<_,std::convert::Infallible>(axum::Extension(Arc::new(service_map::Availability::default()))))
        .route("/api/architecture/systems", get(service_map::systems))
        .route("/api/architecture/page", axum::routing::post(service_map::page).layer(axum::extract::DefaultBodyLimit::max(5 * 1024 * 1024)))
        .route("/api/architecture/sources", axum::routing::post(service_map::sources).layer(axum::extract::DefaultBodyLimit::max(128 * 1024)))
        // Details repeat the plan, address peers and roots alongside the requested page or trace.
        .route("/api/architecture/components", axum::routing::post(service_map::components)
            .layer::<_,std::convert::Infallible>(axum::Extension(Arc::new(vizzi_core::architecture::implementation::components::Catalog::default())))
            .layer(axum::extract::DefaultBodyLimit::max(512 * 1024)))
        .route("/architecture", get(architecture_page))
        .route("/dependencies/services", get(architecture_page))
        .route("/service-map.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-map.js")) }))
        .route("/service-map-controls.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-map-controls.js")) }))
        .route("/service-relationships.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-relationships.js")) }))
        .route("/service-link-store.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-link-store.js")) }))
        .route("/service-implementation.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-implementation.js")) }))
        .route("/service-entries.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-entries.js")) }))
        .route("/service-source.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-source.js")) }))
        .route("/service-components.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-components.js")) }))
        .route("/service-responsibilities.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-responsibilities.js")) }))
        .route("/service-boundaries.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-boundaries.js")) }))
        .route("/service-trace.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-trace.js")) }))
        .route("/operation-trail.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/operation-trail.js")) }))
        .route("/architecture-links.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/architecture-links.js")) }))
        .route("/service-components.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/service-components.css")) }))
        .route("/service-overview.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-overview.js")) }))
        .route("/service-summary.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-summary.js")) }))
        .route("/service-systems.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-systems.js")) }))
        .route("/service-associations.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-associations.js")) }))
        .route("/service-groups.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-groups.js")) }))
        .route("/service-summary-view.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-summary-view.js")) }))
        .route("/service-operations.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-operations.js")) }))
        .route("/service-map.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/service-map.css")) }))
        .route("/service-graph.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/service-graph.js")) }))
        .route("/service-graph.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/service-graph.css")) }))
        .route("/api/dependency-matrix/evidence", get(dependency_matrix::evidence))
        .route("/api/dependency-matrix/coverage", get(dependency_matrix::coverage))
        .route("/dependencies", get(matrix_page))
        .route("/dependency-matrix", get(matrix_page))
        .route("/scan-settings.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/scan-settings.js")) }))
        .route("/dependency-project.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/dependency-project.js")) }))
        .route("/dependency-matrix.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/dependency-matrix.js")) }))
        .route("/dependency-matrix.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/dependency-matrix.css")) }))
        .route("/visual.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/visual.css")) }))
        .route("/reflow.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/reflow.js")) }))
        .route("/reflow-text.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/reflow-text.js")) }))
        .route("/reflow-text.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/reflow-text.css")) }))
        .route("/source-layout.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/source-layout.js")) }))
        .route("/source-margin.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/source-margin.js")) }))
        .route("/source-pane.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/source-pane.js")) }))
        .route("/call-actions.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/call-actions.js")) }))
        .route("/call-actions.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/call-actions.css")) }))
        .route("/call-ranges.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/call-ranges.js")) }))
        .route("/definition-warmup.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/definition-warmup.js")) }))
        .route("/csharp-project-loading.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/csharp-project-loading.js")) }))
        .route("/live-updates.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/live-updates.js")) }))
        .route("/read-retry.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/read-retry.js")) }))
        .route("/source-origin.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/source-origin.js")) }))
        .route("/module-identity.js", get(module_identity))
        .route("/module-outlines.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/module-outlines.js")) }))
        .route("/module-contours.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/module-contours.js")) }))
        .route("/module-outlines.worker.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/module-outlines.worker.js")) }))
        .route("/vendor/bubblesets.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/vendor/bubblesets.js")) }))
        .route("/linked-hover.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/linked-hover.js")) }))
        .route("/present", get(|| async { asset("text/html; charset=utf-8", include_str!("../web/delivery.html")) }))
        .route("/workspace-delivery.mjs", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/workspace-delivery.mjs")) }))
        .route("/review-delivery.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/review-delivery.js")) }))
        .route("/call-delivery.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/call-delivery.js")) }))
        .route("/editor-delivery.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/editor-delivery.js")) }))
        .route("/delivery-landing.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/delivery-landing.js")) }))
        .route("/link-highlights.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/link-highlights.js")) }))
        .route("/layout-growth.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/layout-growth.js")) }))
        .route("/task-workspace.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/task-workspace.js")) }))
        .route("/task-shelf.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/task-shelf.js")) }))
        .route("/workspace-tasks.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/workspace-tasks.js")) }))
        .route("/reference-stacks.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/reference-stacks.js")) }))
        .route("/visual-model.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/visual-model.js")) }))
        .route("/visual-workspace.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/visual-workspace.js")) }))
        .route("/browse", get(source_browser))
        .route("/investigate", get(|| async { asset("text/html; charset=utf-8", include_str!("../web/companion.html")) }))
        .route("/companion.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/companion.js")) }))
        .route("/structural-preview.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/structural-preview.js")) }))
        .route("/structure.js",get(||async{asset("text/javascript; charset=utf-8",include_str!("../web/structure.js"))}))
        .route("/companion.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/companion.css")) }))
        .route("/compare", get(compare_page))
        .route("/review", get(compare_page))
        .route("/review-app.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/review-app.js")) }))
        .route("/review-controller.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/review-controller.js")) }))
        .route("/review-windows.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/review-windows.js")) }))
        .route("/review.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/review.css")) }))
        .route("/app.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/app.js")) }))
        .route("/matches.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/matches.js")) }))
        .route("/startup.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/startup.js")) }))
        .route("/controller.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/controller.js")) }))
        .route("/navigation.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/navigation.js")) }))
        .route("/updates.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/updates.js")) }))
        .route("/source-description.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/source-description.js")) }))
        .route("/outline.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/outline.js")) }))
        .route("/windows.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/windows.js")) }))
        .route("/inspector.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/inspector.js")) }))
        .route("/presentation.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/presentation.js")) }))
        .route("/camera.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/camera.js")) }))
        .route("/zoom-controls.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/zoom-controls.js")) }))
        .route("/zoom-controls.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/zoom-controls.css")) }))
        .route("/splitter.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/splitter.js")) }))
        .route("/map-scene.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/map-scene.js")) }))
        .route("/directory-controls.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/directory-controls.js")) }))
        .route("/map-headings.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/map-headings.js")) }))
        .route("/view-status.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/view-status.js")) }))
        .route("/messages.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/messages.js")) }))
        .route("/setup", get(|| async { asset("text/html; charset=utf-8", include_str!("../web/project-setup.html")) }))
        .route("/project-setup.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/project-setup.js")) }))
        .route("/project-setup.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/project-setup.css")) }))
        .route("/app-header.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/app-header.js")) }))
        .route("/app-header.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/app-header.css")) }))
        .route("/appearance.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/appearance.js")) }))
        .route("/theme-init.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../web/theme-init.js")) }))
        .route("/theme.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/theme.css")) }))
        .route("/app.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../web/app.css")) }))
        .layer(axum::middleware::map_response(|mut response: Response| async move {
            response.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
            response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, header::HeaderValue::from_static("default-src 'self'; connect-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; object-src 'none'; frame-ancestors vscode-webview: vscode-file:"));
            response.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, header::HeaderValue::from_static("nosniff"));
            response
        }))
        .with_state(application)
}
async fn source_browser() -> Response {
    asset(
        "text/html; charset=utf-8",
        include_str!("../web/index.html"),
    )
}
async fn visual_workspace() -> Response {
    asset(
        "text/html; charset=utf-8",
        include_str!("../web/visual.html"),
    )
}
async fn architecture_page() -> Response {
    asset(
        "text/html; charset=utf-8",
        include_str!("../web/service-map.html"),
    )
}
async fn compare_page() -> Response {
    asset(
        "text/html; charset=utf-8",
        include_str!("../web/review.html"),
    )
}
async fn status(State(app): State<Arc<Application>>) -> Json<crate::application::Status> {
    Json(app.status())
}
async fn events(State(app): State<Arc<Application>>) -> impl IntoResponse {
    let stream = futures_util::stream::unfold(app.subscribe(), |mut subscription| async move {
        let change = subscription.next().await?;
        let event = Event::default()
            .event("workspace")
            .id(change.id())
            .json_data(&*change);
        Some((event, subscription))
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}
#[derive(Deserialize)]
struct VersionQuery {
    snapshot: Option<String>,
}
static SOURCE_READS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
fn source_error(error: vizzi_core::model::SourceReadError) -> ApiError {
    use vizzi_core::model::SourceReadError;
    let status = match error {
        SourceReadError::Capacity => StatusCode::PAYLOAD_TOO_LARGE,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    };
    (status, error.to_string())
}
async fn source_work<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, vizzi_core::model::SourceReadError> + Send + 'static,
) -> Result<T, ApiError> {
    let permit = SOURCE_READS.try_acquire().map_err(|_| {
        (
            StatusCode::TOO_MANY_REQUESTS,
            "Source read capacity is busy; retry inspection".into(),
        )
    })?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Source read worker failed".into(),
        )
    })?
    .map_err(source_error)
}
async fn view(
    State(app): State<Arc<Application>>,
    Query(version): Query<VersionQuery>,
    Query(query): Query<ViewQuery>,
) -> Result<Json<View>, ApiError> {
    let snapshot = if let Some(id) = version.snapshot {
        app.pinned(&id).ok_or((
            StatusCode::CONFLICT,
            "Snapshot expired or unknown; resynchronise updates".into(),
        ))?
    } else {
        app.snapshot().ok_or((
            StatusCode::SERVICE_UNAVAILABLE,
            "Initial capture is not ready".into(),
        ))?
    };
    Ok(Json(
        source_work(move || app.source_search().view(&snapshot, &query)).await?,
    ))
}

#[derive(Deserialize)]
struct SnapshotPin {
    snapshot: String,
}

#[derive(serde::Serialize)]
struct PinnedMatches {
    schema: u32,
    snapshot: SnapshotId,
    matches: MatchPage,
}

async fn repository(
    State(app): State<Arc<Application>>,
    Query(pin): Query<SnapshotPin>,
    Query(query): Query<RepositoryQuery>,
) -> Result<Json<RepositoryPage>, ApiError> {
    let snapshot = app.pinned(&pin.snapshot).ok_or((
        StatusCode::CONFLICT,
        "Snapshot expired or unknown; resynchronise updates".into(),
    ))?;
    Ok(Json(
        source_work(move || Ok(snapshot.repository_page(&query))).await?,
    ))
}

async fn matches(
    State(app): State<Arc<Application>>,
    Query(pin): Query<SnapshotPin>,
    Query(query): Query<ViewQuery>,
) -> Result<Json<PinnedMatches>, ApiError> {
    let snapshot = app.pinned(&pin.snapshot).ok_or((
        StatusCode::CONFLICT,
        "Snapshot expired or unknown; resynchronise updates".into(),
    ))?;
    Ok(Json(
        source_work(move || {
            Ok(PinnedMatches {
                schema: 1,
                snapshot: snapshot.id().clone(),
                matches: app.source_search().matches(&snapshot, &query),
            })
        })
        .await?,
    ))
}

#[derive(Deserialize)]
struct SourceQuery {
    snapshot: String,
    file: String,
}
#[derive(Deserialize)]
struct WindowPin {
    snapshot: String,
    file: String,
    version: String,
    previous_snapshot: Option<String>,
}
#[derive(serde::Serialize)]
struct PinnedWindow {
    snapshot: SnapshotId,
    #[serde(flatten)]
    window: Window,
}
#[derive(serde::Serialize)]
struct Inspection {
    source: SourceView,
    window: PinnedWindow,
}
async fn inspection(
    State(app): State<Arc<Application>>,
    Query(query): Query<SourceQuery>,
) -> Result<Json<Inspection>, ApiError> {
    let snapshot = app.pinned(&query.snapshot).ok_or((
        StatusCode::CONFLICT,
        "Snapshot expired or unknown; reload inspection".into(),
    ))?;
    let file = snapshot.file(&query.file).cloned().ok_or((
        StatusCode::NOT_FOUND,
        "File is absent from this snapshot".into(),
    ))?;
    let snapshot_id = snapshot.id().clone();
    Ok(Json(
        source_work(move || {
            let query = WindowQuery {
                reflow: Some(true),
                ..WindowQuery::default()
            };
            Ok(Inspection {
                source: file.source_summary(None),
                window: PinnedWindow {
                    snapshot: snapshot_id,
                    window: file.window(&query, None)?,
                },
            })
        })
        .await?,
    ))
}
async fn window(
    State(app): State<Arc<Application>>,
    Query(pin): Query<WindowPin>,
    Query(query): Query<WindowQuery>,
) -> Result<Json<PinnedWindow>, ApiError> {
    let snapshot = app.pinned(&pin.snapshot).ok_or((
        StatusCode::CONFLICT,
        "Snapshot expired or unknown; reload inspection".into(),
    ))?;
    let file = snapshot.file(&pin.file).ok_or((
        StatusCode::NOT_FOUND,
        "File is absent from this snapshot".into(),
    ))?;
    if file.version().as_str() != pin.version {
        return Err((
            StatusCode::CONFLICT,
            "Document version differs; reload inspection".into(),
        ));
    }
    let previous = pin
        .previous_snapshot
        .as_deref()
        .and_then(|id| app.pinned(id));
    let previous_file = previous.as_ref().and_then(|old| old.file(&pin.file));
    let file = file.clone();
    let previous_file = previous_file.cloned();
    let snapshot_id = snapshot.id().clone();
    Ok(Json(
        source_work(move || {
            Ok(PinnedWindow {
                snapshot: snapshot_id,
                window: file.window(&query, previous_file.as_deref())?,
            })
        })
        .await?,
    ))
}
async fn source(
    State(app): State<Arc<Application>>,
    Query(query): Query<SourceQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let snapshot = app.pinned(&query.snapshot).ok_or((
        StatusCode::CONFLICT,
        "Snapshot expired or unknown; reload the view".into(),
    ))?;
    let file = snapshot.file(&query.file).ok_or((
        StatusCode::NOT_FOUND,
        "File is absent from this snapshot".into(),
    ))?;
    let file = file.clone();
    Ok(Json(source_work(move|| {
        let text=file.captured().read_text(vizzi_core::model::BULK_SOURCE_LIMIT)?.map(|text|text.into_owned());
        Ok(serde_json::json!({ "schema": 2, "snapshot": snapshot.id(), "policy": snapshot.policy(), "file": file.id(), "version": file.version(), "path": file.path(), "text": text, "encoding": file.encoding(), "classification": file.classification() }))
    }).await?))
}
async fn module_identity() -> Response {
    static SCRIPT: OnceLock<String> = OnceLock::new();
    let script = SCRIPT.get_or_init(|| {
        let kinds = serde_json::json!(vizzi_core::modules::module_kinds().collect::<Vec<_>>());
        format!(
            "{}\nconfigureModuleKinds({kinds});\n",
            include_str!("../web/module-identity.js")
        )
    });
    asset("text/javascript; charset=utf-8", script)
}

async fn matrix_page(State(app): State<Arc<Application>>) -> Response {
    let Some(launch) = app.subscribe().next().await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let limits = app.matrix_cache_limits().tab;
    let html = include_str!("../web/dependency-matrix.html")
        .replace("__MATRIX_STREAM__", &launch.stream)
        .replace(
            "__MATRIX_LIMITS__",
            &serde_json::to_string(&app.dependency_matrix().limits())
                .expect("scan limits are serializable"),
        )
        .replace("__MATRIX_CACHE_PAGES__", &limits.pages.to_string())
        .replace(
            "__MATRIX_CACHE_CODE_UNITS__",
            &limits.code_units.to_string(),
        );
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        html,
    )
        .into_response()
}

fn asset(content_type: &'static str, text: &'static str) -> Response {
    ([(header::CONTENT_TYPE, content_type)], text).into_response()
}

/// Diagnostic response containing the exact HTTP handler result.
#[derive(serde::Serialize, Deserialize)]
pub struct DiagnosticResponse {
    /// Caller-supplied correlation identity.
    pub id: serde_json::Value,
    /// HTTP status code.
    pub status: u16,
    /// Response content type, when set.
    pub content_type: String,
    /// UTF-8 response body.
    pub body: String,
}
/// Dispatches one diagnostic request through the normal HTTP router.
pub async fn diagnostic(
    router: Router,
    id: serde_json::Value,
    uri: &str,
) -> Result<DiagnosticResponse, Box<dyn std::error::Error>> {
    diagnostic_request(router, id, "GET", uri, None).await
}

/// Dispatches a finite diagnostic mutation/read through the same local HTTP handlers.
pub async fn diagnostic_request(
    router: Router,
    id: serde_json::Value,
    method: &str,
    uri: &str,
    body: Option<serde_json::Value>,
) -> Result<DiagnosticResponse, Box<dyn std::error::Error>> {
    use tower::ServiceExt;
    let body = body
        .map(|body| serde_json::to_vec(&body))
        .transpose()?
        .unwrap_or_default();
    let request = axum::http::Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body))?;
    if matches!(
        request.uri().path(),
        "/api/events" | "/api/comparisons/events"
    ) {
        return Ok(DiagnosticResponse { id, status: 400, content_type: "text/plain".into(), body: "Event streaming requires HTTP or a native subscription; diagnostics return finite bodies".into() });
    }
    let response = router.oneshot(request).await?;
    let status = response.status().as_u16();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|header| header.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let body = String::from_utf8(
        axum::body::to_bytes(response.into_body(), 128 * 1024 * 1024)
            .await?
            .to_vec(),
    )?;
    Ok(DiagnosticResponse {
        id,
        status,
        content_type,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cache::Cache, engine::Engine, source::Directory};

    #[tokio::test]
    async fn pages_allow_editor_frames_and_exclude_web_page_ancestors() {
        use tower::ServiceExt;
        let app = router(Arc::new(Application::new("fixture".into()).unwrap()));
        for path in [
            "/",
            "/browse",
            "/explore",
            "/architecture",
            "/dependencies/services",
            "/dependencies",
            "/setup",
            "/compare",
            "/investigate",
        ] {
            let response = app
                .clone()
                .oneshot(
                    axum::http::Request::builder()
                        .uri(path)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            let policy = response.headers()[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap();
            let ancestors: Vec<_> = policy
                .split(';')
                .map(str::trim)
                .find(|directive| directive.starts_with("frame-ancestors "))
                .unwrap()
                .split_whitespace()
                .skip(1)
                .collect();
            assert_eq!(ancestors, ["vscode-webview:", "vscode-file:"], "{path}");
        }
    }

    #[tokio::test]
    async fn launch_url_serves_the_source_browser_and_direct_modes_remain_available() {
        let app = router(Arc::new(Application::new("fixture".into()).unwrap()));
        for (path, marker) in [
            ("/", "id=\"map\""),
            ("/browse", "id=\"map\""),
            ("/explore", "id=\"workspace-canvas\""),
            ("/architecture", "data-app-view=\"architecture\""),
            ("/dependencies", "id=\"matrix-scroll\""),
            ("/setup", "data-app-view=\"setup\""),
            ("/compare", "id=\"review-workspace\""),
            ("/investigate", "id=\"saved-workspace\""),
            ("/workspace", "id=\"workspace-canvas\""),
            ("/dependencies/services", "data-app-view=\"architecture\""),
            ("/dependency-matrix", "id=\"matrix-scroll\""),
            ("/review", "id=\"review-workspace\""),
        ] {
            let page = diagnostic(app.clone(), serde_json::json!(1), path)
                .await
                .unwrap();
            assert_eq!(page.status, 200, "{path}");
            assert!(page.content_type.starts_with("text/html"), "{path}");
            assert!(page.body.contains(marker), "{path} is missing {marker}");
        }
    }

    #[tokio::test]
    async fn match_pages_share_linked_view_order_and_keep_the_requested_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let path = root.path().join("a.rs");
        let initial: String = (0..26)
            .map(|n| format!("fn item_{n:02}() {{}}\n"))
            .collect();
        std::fs::write(&path, initial).unwrap();
        let engine = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(cache.path().into()),
            1,
        )
        .unwrap();
        let application = Arc::new(Application::new("fixture".into()).unwrap());
        let ticket = application.request();
        application.publish(ticket, engine.refresh(None, &|| false).unwrap().unwrap());
        let old = application.snapshot().unwrap();
        let router = router(application.clone());
        let query = format!(
            "snapshot={}&filter=item&results_offset=24",
            old.id().as_str()
        );
        let linked_uri = format!("/api/view?find=true&projection=summary&{query}");
        let linked = diagnostic(router.clone(), serde_json::Value::Null, &linked_uri)
            .await
            .unwrap();
        let linked: serde_json::Value = serde_json::from_str(&linked.body).unwrap();
        assert_eq!(linked["matches"]["items"][0]["name"], "item_24");

        std::fs::write(path, "fn item_new() {}").unwrap();
        let ticket = application.request();
        application.publish(
            ticket,
            engine.refresh(Some(&old), &|| false).unwrap().unwrap(),
        );
        let current = diagnostic(
            router.clone(),
            serde_json::Value::Null,
            "/api/view?find=true&filter=item",
        )
        .await
        .unwrap();
        let current: serde_json::Value = serde_json::from_str(&current.body).unwrap();
        assert_eq!(current["matches"]["total"], 1);
        let page = diagnostic(
            router.clone(),
            serde_json::Value::Null,
            &format!("/api/matches?{query}"),
        )
        .await
        .unwrap();
        assert_eq!(page.status, 200);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&page.body).unwrap(),
            serde_json::json!({"schema": 1, "snapshot": linked["snapshot"], "matches": linked["matches"]})
        );
        let expired = diagnostic(
            router,
            serde_json::Value::Null,
            "/api/matches?snapshot=expired&filter=item",
        )
        .await
        .unwrap();
        assert_eq!(expired.status, 409);
    }

    #[tokio::test]
    async fn handlers_pin_source_across_edits_and_diagnostics_share_results() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("a.rs"), "fn original() {}").unwrap();
        let engine = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(cache.path().into()),
            1,
        )
        .unwrap();
        let application = Arc::new(Application::new("fixture".into()).unwrap());
        let ticket = application.request();
        application.publish(ticket, engine.refresh(None, &|| false).unwrap().unwrap());
        let router = router(application.clone());
        let response = diagnostic(router.clone(), serde_json::json!(1), "/api/view")
            .await
            .unwrap();
        assert_eq!(response.status, 200);
        assert!(response.content_type.contains("application/json"));
        let view: serde_json::Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(view["source"]["text"], "fn original() {}");
        let pinned_uri = format!(
            "/api/source?snapshot={}&file={}",
            view["snapshot"].as_str().unwrap(),
            view["source"]["id"].as_str().unwrap()
        );
        let inspection_uri = pinned_uri.replacen("/api/source", "/api/inspection", 1);
        std::fs::write(root.path().join("a.rs"), "fn edited() {}").unwrap();
        let ticket = application.request();
        application.publish(
            ticket,
            engine
                .refresh(application.snapshot().as_deref(), &|| false)
                .unwrap()
                .unwrap(),
        );
        let pinned = diagnostic(router.clone(), serde_json::json!(2), &pinned_uri)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&pinned.body).unwrap()["text"],
            "fn original() {}"
        );
        let inspection = diagnostic(router.clone(), serde_json::json!(7), &inspection_uri)
            .await
            .unwrap();
        assert_eq!(inspection.status, 200);
        let inspection: serde_json::Value = serde_json::from_str(&inspection.body).unwrap();
        assert_eq!(inspection["window"]["snapshot"], view["snapshot"]);
        assert_eq!(inspection["window"]["file"], inspection["source"]["id"]);
        assert_eq!(
            inspection["window"]["version"],
            inspection["source"]["version"]
        );
        assert_eq!(inspection["window"]["lines"][0]["text"], "fn original() {}");
        assert_eq!(inspection["window"]["lines"][0]["ending"], "");
        assert_eq!(inspection["window"]["outline"][0]["name"], "original");
        assert_eq!(inspection["source"]["summary"]["declarations"], 1);
        let pinned_view = diagnostic(
            router.clone(),
            serde_json::json!(6),
            &pinned_uri.replacen("/api/source", "/api/view", 1),
        )
        .await
        .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&pinned_view.body).unwrap()["source"]["text"],
            "fn original() {}"
        );
        assert_eq!(
            diagnostic(
                router.clone(),
                serde_json::Value::Null,
                "/api/view?snapshot=expired"
            )
            .await
            .unwrap()
            .status,
            409
        );
        let expired = diagnostic(
            router.clone(),
            serde_json::json!(3),
            "/api/source?snapshot=unknown&file=unknown",
        )
        .await
        .unwrap();
        assert_eq!(expired.status, 409);
        let malformed = diagnostic(router.clone(), serde_json::json!(4), "/api/view?limit=bad")
            .await
            .unwrap();
        assert_eq!(malformed.status, 400);
        assert_eq!(
            diagnostic(router, serde_json::Value::Null, "/absent")
                .await
                .unwrap()
                .status,
            404
        );
    }

    #[tokio::test]
    async fn event_stream_delivers_latest_state_and_finishes_on_shutdown() {
        use futures_util::FutureExt;
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let app = Arc::new(Application::new("events".into()).unwrap());
        let response = router(app.clone())
            .oneshot(
                axum::http::Request::builder()
                    .uri("/api/events")
                    .header("Last-Event-ID", "obsolete:900")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/event-stream"
        );
        let mut body = response.into_body();
        let first = body
            .frame()
            .now_or_never()
            .expect("stream frame should be ready")
            .unwrap()
            .unwrap()
            .into_data()
            .unwrap();
        let first = std::str::from_utf8(&first).unwrap();
        assert!(first.contains("event: workspace"));
        let notification: serde_json::Value = serde_json::from_str(
            first
                .lines()
                .find_map(|line| line.strip_prefix("data: "))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(notification["revision"], "0");
        assert_eq!(notification["status"]["name"], "events");
        assert!(first.contains(&format!(
            "id: {}:0",
            notification["stream"].as_str().unwrap()
        )));
        app.request();
        app.observation("ready".into());
        let next = body
            .frame()
            .now_or_never()
            .expect("stream frame should be ready")
            .unwrap()
            .unwrap()
            .into_data()
            .unwrap();
        let next = std::str::from_utf8(&next).unwrap();
        let next: serde_json::Value = serde_json::from_str(
            next.lines()
                .find_map(|line| line.strip_prefix("data: "))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(next["revision"], "2");
        assert_eq!(next["status"]["pending"], true);
        assert_eq!(next["status"]["observation"], "ready");
        app.close_updates();
        assert!(
            body.frame()
                .now_or_never()
                .expect("stream frame should be ready")
                .is_none()
        );
    }

    #[tokio::test]
    async fn diagnostics_reject_an_unbounded_stream() {
        let app = Arc::new(Application::new("events".into()).unwrap());
        let response = diagnostic(router(app), serde_json::json!(9), "/api/events?ignored=1")
            .await
            .unwrap();
        assert_eq!(response.id, 9);
        assert_eq!(response.status, 400);
        assert!(response.body.contains("stream"));
    }

    #[tokio::test]
    async fn diagnostic_bodies_can_exceed_one_megabyte() {
        let data = "x".repeat(2 * 1024 * 1024);
        let route = Router::new().route(
            "/large",
            get(move || {
                let data = data.clone();
                async move { data }
            }),
        );
        let response = diagnostic(route, serde_json::json!(1), "/large")
            .await
            .unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(response.body.len(), 2 * 1024 * 1024);
    }
}
