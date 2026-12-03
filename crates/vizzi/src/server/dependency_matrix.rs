use super::{ApiError, Application};
use crate::definitions::{self, Provider};
use axum::{
    extract::{Extension, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use vizzi_core::{
    dependency_matrix::{DeferredReason, ExternalColumn, SemanticResolver, SemanticTarget},
    model::{ContentId, Document, Snapshot},
};

const REQUESTS_PER_LANGUAGE: usize = 48;
const REQUESTS_PER_PAGE: usize = 96;
const LOOKUP_TIME: Duration = Duration::from_secs(4);

static LEXICAL_WORK: Semaphore = Semaphore::const_new(1);
static SEMANTIC_WORK: Semaphore = Semaphore::const_new(1);

#[derive(Deserialize)]
pub(super) struct MatrixQuery {
    snapshot: String,
    scope: Option<String>,
    offset: Option<usize>,
}

pub(super) async fn load(
    State(app): State<Arc<Application>>,
    Query(query): Query<MatrixQuery>,
    provider: Option<Extension<Arc<dyn Provider>>>,
) -> Result<Response, ApiError> {
    let scope = query.scope.unwrap_or_else(|| ".".into());
    let offset = query.offset.unwrap_or_default();
    let snapshot = pinned(&app, &query.snapshot)?;
    let provider = match provider {
        Some(Extension(provider))
            if vizzi_core::dependency_matrix::has_semantic_sources(
                &snapshot,
                &scope,
                offset,
                |doc| provider.repository_provider(doc).is_some(),
            )
            .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))? =>
        {
            require_current(&app, &snapshot)?;
            Some(provider)
        }
        _ => None,
    };
    drop(snapshot);

    let gate = if provider.is_some() {
        &SEMANTIC_WORK
    } else {
        &LEXICAL_WORK
    };
    let permit = gate.acquire().await.map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Dependency matrix work is unavailable".into(),
        )
    })?;
    let snapshot = pinned(&app, &query.snapshot)?;
    if provider.is_some() {
        require_current(&app, &snapshot)?;
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let _cancel = CancelOnDrop(cancelled.clone());
    let bytes = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let is_cancelled = || cancelled.load(Ordering::Acquire);
        let mut resolver = provider.map(|provider| MatrixResolver {
            app: app.clone(),
            provider,
            snapshot: snapshot.clone(),
            cancelled: cancelled.clone(),
            lookups: BTreeMap::new(),
            contexts: BTreeMap::new(),
            origins: BTreeMap::new(),
            manifests: BTreeMap::new(),
            requests: 0,
            context_changed: false,
        });
        let Some(matrix) = app
            .dependency_matrix()
            .project_cancellable(
                &snapshot,
                &scope,
                offset,
                resolver
                    .as_mut()
                    .map(|resolver| resolver as &mut dyn SemanticResolver),
                &is_cancelled,
            )
            .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?
        else {
            return Ok(None);
        };
        let detail = if let Some(resolver) = resolver {
            if resolver.context_changed || !resolver.manifests_match() {
                return Err((
                    StatusCode::CONFLICT,
                    "Semantic analysis changed during the matrix query. Refresh to retry.".into(),
                ));
            }
            require_current(&resolver.app, &snapshot)?;
            resolver
                .lookups
                .into_iter()
                .filter_map(|(language, lookup)| lookup.failure.map(|failure| (language, failure)))
                .collect()
        } else {
            BTreeMap::new()
        };
        if is_cancelled() {
            return Ok(None);
        }
        #[derive(serde::Serialize)]
        struct ResponseData<'a> {
            #[serde(flatten)]
            matrix: vizzi_core::dependency_matrix::Matrix<'a>,
            semantic_errors: BTreeMap<String, String>,
        }
        serde_json::to_vec(&ResponseData {
            matrix,
            semantic_errors: detail,
        })
        .map(Some)
        .map_err(|_| {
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
    let Some(bytes) = bytes else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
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

fn pinned(app: &Application, snapshot: &str) -> Result<Arc<Snapshot>, ApiError> {
    app.pinned(snapshot).ok_or((
        StatusCode::CONFLICT,
        "This capture expired. Refresh the matrix to use current source.".into(),
    ))
}

fn require_current(app: &Application, snapshot: &Snapshot) -> Result<(), ApiError> {
    if is_current(app, snapshot) {
        Ok(())
    } else {
        Err((
            StatusCode::CONFLICT,
            "This scope uses language-server evidence. Refresh the matrix to analyze current source.".into(),
        ))
    }
}

fn is_current(app: &Application, snapshot: &Snapshot) -> bool {
    app.snapshot()
        .is_some_and(|current| current.id() == snapshot.id())
}

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

#[derive(Default)]
struct LanguageLookups {
    failure: Option<String>,
    requests: usize,
    warm_lookup_time: Duration,
}

struct MatrixResolver {
    app: Arc<Application>,
    provider: Arc<dyn Provider>,
    snapshot: Arc<Snapshot>,
    cancelled: Arc<AtomicBool>,
    lookups: BTreeMap<String, LanguageLookups>,
    contexts: BTreeMap<usize, String>,
    origins: BTreeMap<String, ExternalColumn>,
    manifests: BTreeMap<PathBuf, ContentId>,
    requests: usize,
    context_changed: bool,
}

impl MatrixResolver {
    fn manifests_match(&self) -> bool {
        self.manifests.iter().all(|(path, expected)| {
            crate::ecmascript_dependencies::manifest_id(path)
                .is_ok_and(|actual| &actual == expected)
        })
    }

    fn interpret(&mut self, answer: definitions::RepositoryAnswer) -> SemanticTarget {
        let mut external = answer.definitions.outside > 0;
        let mut path = None;
        for location in answer.definitions.locations {
            let Some(doc) = self
                .snapshot
                .file_by_path(&location.path)
                .filter(|_| location.capture.is_none())
            else {
                external = true;
                continue;
            };
            let line = location.position.line as usize;
            if line >= doc.captured().line_count()
                || doc
                    .resident_source()
                    .is_some_and(|text| definitions::byte_offset(text, location.position).is_err())
            {
                return SemanticTarget::Unavailable;
            }
            if path
                .as_ref()
                .is_some_and(|current| current != &location.path)
            {
                return SemanticTarget::Ambiguous;
            }
            path = Some(location.path);
        }
        let mut named = None;
        for dependency in answer.dependencies {
            let target = dependency.target;
            let expected = self
                .origins
                .entry(target.column.id.clone())
                .or_insert_with(|| target.column.clone());
            if expected != &target.column {
                self.context_changed = true;
                return SemanticTarget::Unavailable;
            }
            if let Some((root, manifest)) = dependency.manifest {
                let expected = self
                    .manifests
                    .entry(root)
                    .or_insert_with(|| manifest.clone());
                if expected != &manifest {
                    self.context_changed = true;
                    return SemanticTarget::Unavailable;
                }
            }
            if named.as_ref().is_some_and(|known| known != &target) {
                return SemanticTarget::Ambiguous;
            }
            named = Some(target);
        }
        let context = answer.definitions.context;
        match (path, named, external) {
            (Some(_), Some(_), _) | (_, Some(_), true) | (Some(_), None, true) => {
                SemanticTarget::Ambiguous
            }
            (Some(path), None, false) => SemanticTarget::Captured { path, context },
            (None, Some(target), false) => SemanticTarget::NamedExternal { target, context },
            (None, None, true) => SemanticTarget::External,
            (None, None, false) => SemanticTarget::Unmatched,
        }
    }
}

impl SemanticResolver for MatrixResolver {
    fn supports(&self, document: &Document) -> bool {
        self.provider.repository_provider(document).is_some()
    }

    fn resolve(&mut self, document: &Document, byte: usize) -> SemanticTarget {
        let Some(language) = document.classification().assigned_language() else {
            return SemanticTarget::Unavailable;
        };
        if self.cancelled.load(Ordering::Acquire) || self.context_changed {
            return SemanticTarget::Deferred(DeferredReason::Interrupted);
        }
        if self.requests >= REQUESTS_PER_PAGE {
            return SemanticTarget::Deferred(DeferredReason::PageRequests);
        }
        if !is_current(&self.app, &self.snapshot) {
            return SemanticTarget::Deferred(DeferredReason::Interrupted);
        }
        let Some(provider) = self.provider.repository_provider(document) else {
            return SemanticTarget::Unavailable;
        };
        let lookup = self.lookups.entry(language.into()).or_default();
        if lookup.failure.is_some() {
            return SemanticTarget::Deferred(DeferredReason::ProviderFailure);
        }
        if lookup.requests >= REQUESTS_PER_LANGUAGE {
            return SemanticTarget::Deferred(DeferredReason::LanguageRequests);
        }
        if lookup.warm_lookup_time >= LOOKUP_TIME {
            return SemanticTarget::Deferred(DeferredReason::LanguageTime);
        }
        lookup.requests += 1;
        self.requests += 1;
        let started = Instant::now();
        let answer = provider.repository_definition(self.snapshot.clone(), document.path(), byte);
        if lookup.requests > 1 {
            lookup.warm_lookup_time += started.elapsed();
        }
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => {
                lookup.failure = Some(error.chars().take(400).collect());
                return SemanticTarget::Unavailable;
            }
        };
        let provider_address = std::ptr::from_ref(provider).cast::<()>().addr();
        let expected = self
            .contexts
            .entry(provider_address)
            .or_insert_with(|| answer.definitions.context.clone());
        if expected != &answer.definitions.context {
            self.context_changed = true;
            return SemanticTarget::Unavailable;
        }
        self.interpret(answer)
    }
}
