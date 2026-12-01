use super::{ApiError, Application};
use axum::{
    extract::{Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use std::sync::Arc;
use tokio::sync::Semaphore;

static MATRIX_WORK: Semaphore = Semaphore::const_new(1);

#[derive(Deserialize)]
pub(super) struct MatrixQuery {
    snapshot: String,
    scope: Option<String>,
    offset: Option<usize>,
}

pub(super) async fn load(
    State(app): State<Arc<Application>>,
    Query(query): Query<MatrixQuery>,
) -> Result<Response, ApiError> {
    let snapshot = app.pinned(&query.snapshot).ok_or((
        StatusCode::CONFLICT,
        "This capture expired. Refresh the matrix to use current source.".into(),
    ))?;
    let permit = MATRIX_WORK.try_acquire().map_err(|_| {
        (
            StatusCode::TOO_MANY_REQUESTS,
            "The dependency matrix is busy. Retry the request.".into(),
        )
    })?;
    let bytes = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let matrix = vizzi_core::dependency_matrix::project(
            &snapshot,
            query.scope.as_deref().unwrap_or("."),
            query.offset.unwrap_or_default(),
        )
        .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?;
        serde_json::to_vec(&matrix).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not encode the dependency matrix".into(),
            )
        })
    })
    .await
    .map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Could not prepare the dependency matrix".into(),
        )
    })??;
    Ok((
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}
