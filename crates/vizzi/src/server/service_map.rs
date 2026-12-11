use super::{ApiError, Application, source_work};
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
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
    map: Option<ServiceMap>,
    error: Option<&'static str>,
}

pub(super) async fn load(
    State(app): State<Arc<Application>>,
    Query(selection): Query<Selection>,
) -> Result<Json<View>, ApiError> {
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
        let selected = match selection.file {
            Some(id) => {
                let Some(doc) = files.iter().copied().find(|doc| doc.id().as_str() == id) else {
                    return Ok(Err((
                        StatusCode::NOT_FOUND,
                        "Compose file absent from this capture".into(),
                    )));
                };
                Some(doc)
            }
            None => files.first().copied(),
        };
        let projection = match selected {
            None => Ok(None),
            Some(doc) if doc.captured().len() > service_map::MAX_BYTES => {
                Err("Compose file exceeds 1 MiB")
            }
            Some(doc) => doc
                .captured()
                .read_text(service_map::MAX_BYTES)?
                .as_deref()
                .ok_or("Compose file is not UTF-8")
                .and_then(service_map::compose)
                .map(Some),
        };
        let (map, error) = match projection {
            Ok(map) => (map, None),
            Err(error) => (None, Some(error)),
        };
        Ok(Ok(Json(View {
            snapshot: snapshot.id().clone(),
            selected: selected.map(Descriptor::from),
            files: files.into_iter().map(Descriptor::from).collect(),
            map,
            error,
        })))
    })
    .await?
}
