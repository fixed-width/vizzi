//! The browser selects only IDs and folders from the current inventory.
use super::{Choices, Endpoint, Error, Project, Report};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Semaphore;

struct Setup {
    project: Project,
    file: Arc<Endpoint>,
    work: Arc<Semaphore>,
    session: Mutex<Session>,
}

#[derive(Default)]
struct Session {
    current: Option<(String, Arc<Report>)>,
    // Remember only changes written by this host. Launch settings stay frozen.
    saved: Choices,
}

fn unavailable() -> Error {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Project setup is unavailable. Try again.".to_string(),
    )
}

struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn response(data: serde_json::Value) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], Json(data)).into_response()
}

async fn inventory(State(setup): State<Arc<Setup>>, headers: HeaderMap) -> Result<Response, Error> {
    setup.file.check(&headers, false)?;
    let permit = setup
        .work
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| unavailable())?;
    let cancelled = Arc::new(AtomicBool::new(false));
    let _cancel = Cancel(cancelled.clone());
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let saved = setup
            .session
            .lock()
            .map_err(|_| unavailable())?
            .saved
            .clone();
        let report = setup
            .project
            .inspect(&setup.file, saved, &|| cancelled.load(Ordering::Acquire))?;
        let encoded = serde_json::to_vec(&report).map_err(|_| unavailable())?;
        let id = blake3::Hasher::new()
            .update(report.revision.as_bytes())
            .update(&encoded)
            .finalize()
            .to_hex()
            .to_string();
        let preview = report.preview(&Choices::default())?;
        let data = json!({"id":id,"launch":setup.project,"report":report,"preview":preview});
        setup.session.lock().map_err(|_| unavailable())?.current = Some((id, Arc::new(report)));
        Ok(response(data))
    })
    .await
    .map_err(|_| unavailable())?
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    id: String,
    choices: Choices,
}

impl Setup {
    fn selection(&self, id: &str) -> Result<Arc<Report>, Error> {
        self.session
            .lock()
            .map_err(|_| unavailable())?
            .current
            .as_ref()
            .filter(|(key, _)| key == id)
            .map(|(_, report)| report.clone())
            .ok_or_else(|| {
                (
                    StatusCode::CONFLICT,
                    "The inventory changed. Rescan before choosing settings.".to_string(),
                )
            })
    }
}

async fn preview(
    State(setup): State<Arc<Setup>>,
    headers: HeaderMap,
    Json(input): Json<Selection>,
) -> Result<Response, Error> {
    setup.file.check(&headers, true)?;
    let report = setup.selection(&input.id)?;
    Ok(response(json!(report.preview(&input.choices)?)))
}

async fn save(
    State(setup): State<Arc<Setup>>,
    headers: HeaderMap,
    Json(input): Json<Selection>,
) -> Result<Response, Error> {
    setup.file.check(&headers, true)?;
    let permit = setup
        .work
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| unavailable())?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let report = setup.selection(&input.id)?;
        report.save(&setup.file, &input.choices, &setup.project)?;
        let mut session = setup.session.lock().map_err(|_| unavailable())?;
        session.current = None;
        session.saved.enable.extend(input.choices.enable);
        session.saved.use_source_spool |= input.choices.use_source_spool;
        session.saved.exclude.extend(input.choices.exclude);
        Ok(response(json!({"saved":true})))
    })
    .await
    .map_err(|_| unavailable())?
}

pub(crate) fn router(project: Project, file: Arc<Endpoint>) -> Router {
    let state = Arc::new(Setup {
        project,
        file,
        work: Arc::new(Semaphore::new(1)),
        session: Mutex::default(),
    });
    Router::new()
        .route("/api/setup", get(inventory))
        .route("/api/setup/preview", post(preview))
        .route("/api/setup/save", post(save))
        .layer(DefaultBodyLimit::max(128 * 1024))
        .with_state(state)
}

// The fixture needs a filesystem that accepts non-UTF-8 directory names.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::configuration::Options;
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use std::{ffi::OsStr, fs, os::unix::ffi::OsStrExt};
    use tower::ServiceExt;

    #[tokio::test]
    async fn inventory_displays_lossy_paths_but_saves_using_native_paths() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent
            .path()
            .canonicalize()
            .unwrap()
            .join(OsStr::from_bytes(b"project-\xff"));
        fs::create_dir(&root).unwrap();
        let options = Options::default();
        let project = Project::new(&options, root.clone(), options.policy().unwrap());
        let router = router(project, Endpoint::new(root.clone(), None, 7474).unwrap());
        let host = "127.0.0.1:7474";
        let request = Request::get("/api/setup")
            .header("host", host)
            .body(Body::empty())
            .unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let data: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let dest = root.join("vizzi.toml");
        assert_eq!(data["launch"]["root"], root.to_string_lossy().as_ref());
        assert_eq!(
            data["report"]["destination"],
            dest.to_string_lossy().as_ref()
        );
        let request = Request::post("/api/setup/save")
            .header("host", host)
            .header("origin", format!("http://{host}"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"id":data["id"],"choices":{}}).to_string(),
            ))
            .unwrap();
        assert_eq!(
            router.oneshot(request).await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(fs::read_to_string(dest).unwrap(), data["preview"]["toml"]);
    }
}
