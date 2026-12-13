use super::{ApiError, Application, source_work};
use axum::{
    Json,
    extract::{DefaultBodyLimit, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{MethodRouter, get},
};
use serde::Deserialize;
use std::sync::Arc;
use vizzi_core::{
    architecture::{self, Error, Scope, implementation, paging, relationships},
    service_map,
};

#[derive(Deserialize)]
struct Selection {
    snapshot: String,
    provider: Option<String>,
    #[serde(alias = "file")]
    scope: Option<String>,
    overlay: Option<String>,
    projection: Option<Projection>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Projection {
    Adaptive,
    Compact,
}

#[derive(Deserialize)]
pub(super) struct Capture {
    snapshot: String,
}

fn answer(
    result: Result<Response, Error>,
) -> Result<Result<Response, ApiError>, vizzi_core::model::SourceReadError> {
    Ok(match result {
        Ok(response) => Ok(response),
        Err(Error::Read(error)) => return Err(error),
        Err(Error::Missing(reason)) => Err((StatusCode::NOT_FOUND, reason.into())),
        Err(Error::Invalid(reason) | Error::Data(reason)) => {
            Err((StatusCode::BAD_REQUEST, reason.into()))
        }
    })
}

fn pin(app: &Application, id: &str) -> Result<Arc<vizzi_core::model::Snapshot>, ApiError> {
    app.pinned(id).ok_or((
        StatusCode::CONFLICT,
        "Capture expired. Refresh Architecture.".into(),
    ))
}

// The header is shared by all views. Coalesce simultaneous probes without
// keeping graphs or captures alive or holding a publication lock during reads.
#[derive(Default)]
pub(super) struct Availability(tokio::sync::Mutex<Option<(String, bool)>>);

pub(super) async fn availability(
    State(app): State<Arc<Application>>,
    axum::Extension(cache): axum::Extension<Arc<Availability>>,
    Query(capture): Query<Capture>,
) -> Result<Response, ApiError> {
    let mut cached = cache.0.lock().await;
    let snapshot = pin(&app, &capture.snapshot)?;
    let available = if let Some((id, found)) = cached.as_ref()
        && id == &capture.snapshot
    {
        *found
    } else {
        let result = source_work(move || match architecture::available(&snapshot) {
            Err(Error::Read(e)) => Err(e),
            result => Ok(result),
        })
        .await?;
        let found = result.map_err(|_| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "Architecture discovery unavailable".into(),
            )
        })?;
        *cached = Some((capture.snapshot.clone(), found));
        found
    };
    Ok(
        Json(serde_json::json!({"snapshot":capture.snapshot,"available":available}))
            .into_response(),
    )
}

pub(super) async fn systems(
    State(app): State<Arc<Application>>,
    Query(capture): Query<Capture>,
    Query(inventory): Query<paging::Inventory>,
) -> Result<Response, ApiError> {
    let snapshot = pin(&app, &capture.snapshot)?;
    source_work(move || {
        answer(
            paging::systems(&snapshot, architecture::providers(), &inventory)
                .map(|data| Json(data).into_response()),
        )
    })
    .await?
}

#[derive(Deserialize)]
pub(super) struct Relationships {
    snapshot: String,
    #[serde(flatten)]
    search: relationships::Request,
}

pub(super) async fn relationships(
    State(app): State<Arc<Application>>,
    axum::Extension(catalog): axum::Extension<Arc<relationships::Catalog>>,
    Json(request): Json<Relationships>,
) -> Result<Response, ApiError> {
    let snapshot = pin(&app, &request.snapshot)?;
    source_work(move || {
        answer(
            catalog
                .read(&snapshot, &request.search)
                .map(|data| Json(data).into_response()),
        )
    })
    .await?
}

#[derive(Deserialize)]
pub(super) struct Page {
    snapshot: String,
    provider: String,
    scope: String,
    overlay: Option<String>,
    #[serde(default)]
    bindings: String,
    detail: paging::Detail,
}

pub(super) async fn page(
    State(app): State<Arc<Application>>,
    Json(page): Json<Page>,
) -> Result<Response, ApiError> {
    let snapshot = pin(&app, &page.snapshot)?;
    if page.bindings.len() > service_map::MAX_VARIABLE_BYTES {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            "Variables file exceeds 256 KiB.".into(),
        ));
    }
    source_work(move || {
        let query = architecture::Query {
            provider: Some(&page.provider),
            scope: Some(&page.scope),
            overlay: page.overlay.as_deref(),
            bindings: &page.bindings,
        };
        answer(
            paging::read(&snapshot, architecture::providers(), query, &page.detail)
                .map(|data| Json(data).into_response()),
        )
    })
    .await?
}

#[derive(Deserialize)]
pub(super) struct Sources {
    snapshot: String,
    #[serde(flatten)]
    query: implementation::Query,
}

#[derive(Deserialize)]
pub(super) struct Components {
    snapshot: String,
    #[serde(flatten)]
    query: implementation::components::Query,
}

pub(super) async fn components(
    State(app): State<Arc<Application>>,
    axum::Extension(catalog): axum::Extension<Arc<implementation::components::Catalog>>,
    Json(request): Json<Components>,
) -> Result<Json<implementation::components::Reply>, ApiError> {
    let snapshot = app.pinned(&request.snapshot).ok_or((
        StatusCode::CONFLICT,
        "Capture expired. Close the implementation and refresh Architecture.".into(),
    ))?;
    source_work(move || Ok(catalog.read(&snapshot, &request.query)))
        .await?
        .map(Json)
        .map_err(|message| (StatusCode::BAD_REQUEST, message.into()))
}

pub(super) async fn sources(
    State(app): State<Arc<Application>>,
    Json(request): Json<Sources>,
) -> Result<Json<implementation::Page>, ApiError> {
    let snapshot = app.pinned(&request.snapshot).ok_or((
        StatusCode::CONFLICT,
        "Capture expired. Close the implementation and refresh Architecture.".into(),
    ))?;
    source_work(move || Ok(implementation::select(&snapshot, &request.query)))
        .await?
        .map(Json)
        .map_err(|message| (StatusCode::BAD_REQUEST, message.into()))
}

pub(super) fn routes() -> MethodRouter<Arc<Application>> {
    get(
        |State(app): State<Arc<Application>>, Query(selection): Query<Selection>| {
            load(app, selection, String::new())
        },
    )
    .post(
        |State(app): State<Arc<Application>>,
         Query(selection): Query<Selection>,
         bindings: String| load(app, selection, bindings),
    )
    .layer(DefaultBodyLimit::max(service_map::MAX_VARIABLE_BYTES))
}

async fn load(
    app: Arc<Application>,
    selection: Selection,
    bindings: String,
) -> Result<Response, ApiError> {
    let snapshot = pin(&app, &selection.snapshot)?;
    source_work(move || {
        let query = architecture::Query {
            provider: match selection.provider.as_deref() {
                None => Some("compose"),
                Some("auto") => None,
                other => other,
            },
            scope: selection.scope.as_deref(),
            overlay: selection.overlay.as_deref(),
            bindings: &bindings,
        };
        let registry = architecture::providers();
        if selection.provider.is_some()
            && let Some(mode) = selection.projection
        {
            return answer(
                paging::open(
                    &snapshot,
                    registry,
                    query,
                    matches!(mode, Projection::Compact),
                )
                .map(|data| Json(data).into_response()),
            );
        }
        answer(
            architecture::discover(&snapshot, registry, query).map(|view| {
                if selection.provider.is_none() {
                    legacy(view)
                } else {
                    Json(view).into_response()
                }
            }),
        )
    })
    .await?
}

// Requests without a provider predate the discovery interface. Keep the original
// wire shape here so new providers never need to model Compose file ownership.
fn legacy(view: architecture::View<'_>) -> Response {
    use serde_json::json;
    let descriptor = |scope: &Scope<'_>| {
        let doc = scope.documents[0];
        json!({"path":doc.path(),"file":doc.id(),"version":doc.version()})
    };
    let added = |path: &str| {
        view.overlay
            .as_ref()
            .is_some_and(|scope| scope.label == path)
    };
    let map = view.map.map(|graph| {
        let mut map = service_map::ServiceMap {
            omissions: graph.omissions,
            unresolved: graph.unresolved,
            ..Default::default()
        };
        for (id, node) in graph.nodes {
            if added(&node.source.path) {
                map.overlay_services.insert(id.clone());
            }
            if let Some(root) = node.root {
                map.source_roots.insert(id.clone(), root);
            }
            map.services.insert(id, node.source.line);
        }
        map.links = graph
            .links
            .into_iter()
            .filter(|link| {
                // A legacy coordinate can identify only the base or overlay.
                let supported = added(&link.source.path)
                    || view
                        .selected
                        .as_ref()
                        .is_some_and(|s| s.label == link.source.path);
                if !supported {
                    map.omissions += 1;
                }
                supported
            })
            .map(|link| service_map::Link {
                from: link.from,
                to: link.to,
                setting: link.lookup.map(|l| l.setting),
                overlay: added(&link.source.path),
                line: link.source.line,
                variable_lines: link.variable_lines,
                used_default: link.used_default,
            })
            .collect();
        map
    });
    Json(json!({"snapshot":view.snapshot,"files":view.scopes.iter().map(descriptor).collect::<Vec<_>>(),
        "selected":view.selected.as_ref().map(descriptor),"overlay":view.overlay.as_ref().map(descriptor),
        "map":map,"error":view.error
    })).into_response()
}

#[derive(Deserialize)]
pub(super) struct Search {
    snapshot: String,
    from_root: String,
    to_root: String,
    host: String,
    setting: String,
}

pub(super) async fn code(
    State(app): State<Arc<Application>>,
    Query(search): Query<Search>,
) -> Result<Json<service_map::operations::Results>, ApiError> {
    let snapshot = app.pinned(&search.snapshot).ok_or((
        StatusCode::CONFLICT,
        "Capture expired. Refresh the service map.".into(),
    ))?;
    for folder in [&search.from_root, &search.to_root] {
        if folder != "."
            && (folder.len() > 4096
                || folder.contains('\\')
                || folder
                    .split('/')
                    .any(|part| matches!(part, "" | "." | "..")))
        {
            return Err((
                StatusCode::BAD_REQUEST,
                "Use a workspace-relative folder or . for the workspace root.".into(),
            ));
        }
    }
    for value in [&search.host, &search.setting] {
        if value.is_empty()
            || value.len() > 256
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err((
                StatusCode::BAD_REQUEST,
                "Expected a service name and environment key.".into(),
            ));
        }
    }
    source_work(move || {
        service_map::operations::find(
            &snapshot,
            &search.from_root,
            &search.to_root,
            &search.host,
            &search.setting,
        )
        .map(Json)
    })
    .await
}
