use super::{ApiError, Application, source_work};
use axum::{
    Json,
    extract::{DefaultBodyLimit, Query, State},
    http::StatusCode,
    routing::{MethodRouter, get},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use vizzi_core::{
    model::{Document, DocumentVersion, FileId, SnapshotId},
    policy::is_compose,
    service_map::{self, ServiceMap},
};

#[derive(Deserialize)]
pub(super) struct Selection {
    snapshot: String,
    file: Option<String>,
    overlay: Option<String>,
}

#[derive(Serialize)]
struct Descriptor {
    path: String,
    file: FileId,
    version: DocumentVersion,
}

impl From<&Document> for Descriptor {
    fn from(doc: &Document) -> Self {
        Self {
            path: doc.path().to_owned(),
            file: doc.id().clone(),
            version: doc.version().clone(),
        }
    }
}

#[derive(Serialize)]
pub(super) struct View {
    snapshot: SnapshotId,
    files: Vec<Descriptor>,
    selected: Option<Descriptor>,
    overlay: Option<Descriptor>,
    map: Option<ServiceMap>,
    error: Option<&'static str>,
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
) -> Result<Json<View>, ApiError> {
    if selection.file.is_none() && (selection.overlay.is_some() || !bindings.is_empty()) {
        return Err((StatusCode::BAD_REQUEST, "Select a base file first".into()));
    }
    let snapshot = app.pinned(&selection.snapshot).ok_or((
        StatusCode::CONFLICT,
        "Capture expired. Refresh the service map.".into(),
    ))?;
    source_work(move || {
        let mut files: Vec<_> = snapshot
            .documents()
            .iter()
            .filter(|doc| is_compose(doc.path()))
            .map(Arc::as_ref)
            .collect();
        // Prefer the conventional root file over a named override.
        files.sort_by_key(|doc| {
            !matches!(
                doc.path(),
                "compose.yaml" | "compose.yml" | "docker-compose.yaml" | "docker-compose.yml"
            )
        });
        let find = |id: &str| files.iter().copied().find(|doc| doc.id().as_str() == id);
        let selected = selection
            .file
            .as_deref()
            .map_or_else(|| files.first().copied(), find);
        let overlay = selection.overlay.as_deref().and_then(find);
        if (selection.file.is_some() && selected.is_none())
            || (selection.overlay.is_some() && overlay.is_none())
        {
            return Ok(Err((
                StatusCode::NOT_FOUND,
                "Compose file absent from this capture".into(),
            )));
        }
        if selection.file.is_some() && selection.file == selection.overlay {
            return Ok(Err((
                StatusCode::BAD_REQUEST,
                "Choose a different overlay file".into(),
            )));
        }
        let projection = match selected {
            None => Ok(None),
            Some(doc)
                if doc.captured().len() > service_map::MAX_BYTES
                    || overlay.is_some_and(|d| d.captured().len() > service_map::MAX_BYTES) =>
            {
                Err("Compose file exceeds 1 MiB")
            }
            Some(doc) => {
                let base = doc.captured().read_text(service_map::MAX_BYTES)?;
                let extra = overlay
                    .map(|d| d.captured().read_text(service_map::MAX_BYTES))
                    .transpose()?;
                match (base, extra) {
                    (None, _) | (_, Some(None)) => Err("Compose file is not UTF-8"),
                    (Some(base), extra) => service_map::configured_in(
                        &base,
                        extra.flatten().as_deref(),
                        &bindings,
                        Some((&snapshot, doc.path())),
                    )
                    .map(Some),
                }
            }
        };
        let (map, error) = match projection {
            Ok(map) => (map, None),
            Err(error) => (None, Some(error)),
        };
        Ok(Ok(Json(View {
            snapshot: snapshot.id().clone(),
            selected: selected.map(Descriptor::from),
            overlay: overlay.map(Descriptor::from),
            files: files.into_iter().map(Descriptor::from).collect(),
            map,
            error,
        })))
    })
    .await?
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
