use super::{ApiError, Application};
use crate::definitions::{self, Provider};
use axum::{
    body::Body,
    extract::{Extension, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    convert::Infallible,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, watch};
use vizzi_core::{
    dependency_matrix::{DeferredReason, ExternalColumn, SemanticResolver, SemanticTarget},
    model::{ContentId, Document, Snapshot},
};

const REQUESTS_PER_LANGUAGE: usize = 48;
const REQUESTS_PER_PAGE: usize = 96;
const LOOKUP_TIME: Duration = Duration::from_secs(4);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

static LEXICAL_WORK: Semaphore = Semaphore::const_new(1);
static SEMANTIC_WORK: Semaphore = Semaphore::const_new(1);

#[derive(Deserialize)]
pub(super) struct MatrixQuery {
    snapshot: String,
    scope: Option<String>,
    offset: Option<usize>,
    #[serde(default)]
    source_only: bool,
    #[serde(default)]
    stream: bool,
    #[serde(default)]
    refresh: bool,
}

pub(super) async fn load(
    State(app): State<Arc<Application>>,
    Query(query): Query<MatrixQuery>,
    provider: Option<Extension<Arc<dyn Provider>>>,
) -> Result<Response, ApiError> {
    let provider = provider.map(|Extension(provider)| provider);
    if query.stream {
        return Ok(stream_matrix(app, query, provider));
    }
    let Some(bytes) = matrix_bytes(app, query, provider, None).await? else {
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

#[derive(Serialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
enum Progress {
    Queued,
    Scanning,
    Starting {
        language: String,
    },
    Waiting {
        language: String,
        first: bool,
        checked: usize,
        selected: usize,
    },
    Resolving {
        checked: usize,
        selected: usize,
    },
}

#[derive(Serialize)]
struct LookupCounts {
    checked: usize,
    selected: usize,
    reused: usize,
}

type ProgressSender = watch::Sender<Progress>;

fn report(sender: &Option<ProgressSender>, update: Progress) {
    if let Some(sender) = sender {
        sender.send_replace(update);
    }
}

fn stream_matrix(
    app: Arc<Application>,
    query: MatrixQuery,
    provider: Option<Arc<dyn Provider>>,
) -> Response {
    let (sender, mut receiver) = watch::channel(Progress::Queued);
    receiver.mark_changed();
    let load = Box::pin(matrix_bytes(app, query, provider, Some(sender.clone())));
    let stream = futures_util::stream::unfold(Some((load, receiver, sender)), |state| async move {
        let (mut load, mut receiver, sender) = state?;
        tokio::select! {
            biased;
            Ok(()) = receiver.changed() => {
                let mut bytes = serde_json::to_vec(&*receiver.borrow_and_update()).ok()?;
                bytes.push(b'\n');
                Some((Ok::<_, Infallible>(bytes), Some((load, receiver, sender))))
            }
            result = &mut load => {
                let mut bytes = match result {
                    Ok(Some(matrix)) => {
                        let mut bytes = Vec::with_capacity(matrix.len() + 12);
                        bytes.extend_from_slice(b"{\"matrix\":");
                        bytes.extend_from_slice(&matrix);
                        bytes.push(b'}');
                        bytes
                    }
                    Ok(None) => return None,
                    Err((status, error)) => serde_json::to_vec(&serde_json::json!({
                        "status": status.as_u16(),
                        "error": error,
                    })).ok()?,
                };
                bytes.push(b'\n');
                Some((Ok(bytes), None))
            }
        }
    });
    (
        [
            (header::CONTENT_TYPE, "application/x-ndjson"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        Body::from_stream(stream),
    )
        .into_response()
}

async fn matrix_bytes(
    app: Arc<Application>,
    query: MatrixQuery,
    provider: Option<Arc<dyn Provider>>,
    progress: Option<ProgressSender>,
) -> Result<Option<Vec<u8>>, ApiError> {
    let scope = query.scope.unwrap_or_else(|| ".".into());
    let offset = query.offset.unwrap_or_default();
    let snapshot = pinned(&app, &query.snapshot)?;
    let semantic_available = if let Some(provider) = provider.as_ref() {
        vizzi_core::dependency_matrix::has_semantic_sources(&snapshot, &scope, offset, |doc| {
            provider.repository_provider(doc).is_some()
        })
        .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?
    } else {
        false
    };
    let prepare = if semantic_available && query.source_only && is_current(&app, &snapshot) {
        provider.clone()
    } else {
        None
    };
    let provider = provider.filter(|_| semantic_available && !query.source_only);
    if provider.is_some() {
        require_current(&app, &snapshot)?;
    }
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
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let is_cancelled = || cancelled.load(Ordering::Acquire);
        if query.refresh && provider.is_some() {
            app.matrix_answers().clear();
        }
        report(&progress, Progress::Scanning);
        let mut resolver = provider.map(|provider| MatrixResolver {
            app: app.clone(),
            provider,
            snapshot: snapshot.clone(),
            cancelled: cancelled.clone(),
            lookups: BTreeMap::new(),
            contexts: BTreeMap::new(),
            cached_contexts: BTreeMap::new(),
            origins: BTreeMap::new(),
            manifests: BTreeMap::new(),
            requests: 0,
            reused: 0,
            selected: 0,
            bounded_lookups: !query.stream,
            last_progress: None,
            progress,
            context_changed: false,
        });
        let projector = app.dependency_matrix();
        let projected = if let Some(provider) = prepare {
            projector.project_source_cancellable(
                &snapshot,
                &scope,
                offset,
                &|doc| provider.repository_provider(doc).is_some(),
                &is_cancelled,
            )
        } else {
            projector.project_cancellable(
                &snapshot,
                &scope,
                offset,
                resolver
                    .as_mut()
                    .map(|resolver| resolver as &mut dyn SemanticResolver),
                &is_cancelled,
            )
        };
        let Some(matrix) =
            projected.map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?
        else {
            return Ok(None);
        };
        let (detail, lookup_counts) = if let Some(resolver) = resolver {
            if resolver.context_changed
                || !resolver.manifests_match()
                || !resolver.cached_contexts_match()
            {
                return Err((
                    StatusCode::CONFLICT,
                    "Semantic analysis changed during the matrix query. Refresh to retry.".into(),
                ));
            }
            require_current(&resolver.app, &snapshot)?;
            let failures = resolver
                .lookups
                .into_iter()
                .filter_map(|(language, lookup)| lookup.failure.map(|failure| (language, failure)))
                .collect();
            (
                failures,
                Some(LookupCounts {
                    checked: resolver.requests,
                    selected: resolver.selected,
                    reused: resolver.reused,
                }),
            )
        } else {
            (BTreeMap::new(), None)
        };
        if is_cancelled() {
            return Ok(None);
        }
        #[derive(serde::Serialize)]
        struct ResponseData<'a> {
            #[serde(flatten)]
            matrix: vizzi_core::dependency_matrix::Matrix<'a>,
            semantic_errors: BTreeMap<String, String>,
            semantic_available: bool,
            #[serde(skip_serializing_if = "Option::is_none")]
            lookup_counts: Option<LookupCounts>,
        }
        serde_json::to_vec(&ResponseData {
            matrix,
            semantic_errors: detail,
            semantic_available,
            lookup_counts,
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
    })?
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

struct CachedContext {
    document: String,
    context: Option<String>,
    reused: bool,
    after_lookup: bool,
}

struct MatrixResolver {
    app: Arc<Application>,
    provider: Arc<dyn Provider>,
    snapshot: Arc<Snapshot>,
    cancelled: Arc<AtomicBool>,
    lookups: BTreeMap<String, LanguageLookups>,
    contexts: BTreeMap<usize, String>,
    cached_contexts: BTreeMap<usize, CachedContext>,
    origins: BTreeMap<String, ExternalColumn>,
    manifests: BTreeMap<PathBuf, ContentId>,
    requests: usize,
    reused: usize,
    selected: usize,
    bounded_lookups: bool,
    last_progress: Option<Instant>,
    progress: Option<ProgressSender>,
    context_changed: bool,
}

impl MatrixResolver {
    fn manifests_match(&self) -> bool {
        self.manifests.iter().all(|(path, expected)| {
            crate::ecmascript_dependencies::manifest_id(path)
                .is_ok_and(|actual| &actual == expected)
        })
    }

    fn cached_contexts_match(&self) -> bool {
        self.cached_contexts
            .values()
            .filter(|entry| entry.reused)
            .all(|entry| {
                self.snapshot
                    .file_by_path(&entry.document)
                    .and_then(|doc| self.provider.repository_provider(doc))
                    .and_then(|provider| provider.repository_context(&self.snapshot))
                    == entry.context
            })
    }

    fn record_answer(
        &mut self,
        backend: usize,
        answer: &definitions::RepositoryAnswer,
    ) -> SemanticTarget {
        let expected = self
            .contexts
            .entry(backend)
            .or_insert_with(|| answer.definitions.context.clone());
        if expected != &answer.definitions.context {
            self.context_changed = true;
            return SemanticTarget::Unavailable;
        }
        self.interpret(answer)
    }

    fn interpret(&mut self, answer: &definitions::RepositoryAnswer) -> SemanticTarget {
        let mut external = answer.definitions.outside > 0;
        let mut path = None;
        for location in &answer.definitions.locations {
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
            path = Some(location.path.clone());
        }
        let mut named = None;
        for dependency in &answer.dependencies {
            let target = &dependency.target;
            let expected = self
                .origins
                .entry(target.column.id.clone())
                .or_insert_with(|| target.column.clone());
            if expected != &target.column {
                self.context_changed = true;
                return SemanticTarget::Unavailable;
            }
            if let Some((root, manifest)) = &dependency.manifest {
                let expected = self
                    .manifests
                    .entry(root.clone())
                    .or_insert_with(|| manifest.clone());
                if expected != manifest {
                    self.context_changed = true;
                    return SemanticTarget::Unavailable;
                }
            }
            if named.is_some_and(|known| known != target) {
                return SemanticTarget::Ambiguous;
            }
            named = Some(target);
        }
        let context = &answer.definitions.context;
        match (path, named, external) {
            (Some(_), Some(_), _) | (_, Some(_), true) | (Some(_), None, true) => {
                SemanticTarget::Ambiguous
            }
            (Some(path), None, false) => SemanticTarget::Captured {
                path,
                context: context.clone(),
            },
            (None, Some(target), false) => SemanticTarget::NamedExternal {
                target: target.clone(),
                context: context.clone(),
            },
            (None, None, true) => SemanticTarget::External,
            (None, None, false) => SemanticTarget::Unmatched,
        }
    }
}

impl SemanticResolver for MatrixResolver {
    fn supports(&self, document: &Document) -> bool {
        self.provider.repository_provider(document).is_some()
    }

    fn positions_selected(&mut self, count: usize) {
        self.selected = count;
        report(
            &self.progress,
            Progress::Resolving {
                checked: 0,
                selected: count,
            },
        );
    }

    fn resolve(&mut self, document: &Document, byte: usize) -> SemanticTarget {
        let Some(language) = document.classification().assigned_language() else {
            return SemanticTarget::Unavailable;
        };
        if self.cancelled.load(Ordering::Acquire) || self.context_changed {
            return SemanticTarget::Deferred(DeferredReason::Interrupted);
        }
        if self.bounded_lookups && self.requests >= REQUESTS_PER_PAGE {
            return SemanticTarget::Deferred(DeferredReason::PageRequests);
        }
        if !is_current(&self.app, &self.snapshot) {
            return SemanticTarget::Deferred(DeferredReason::Interrupted);
        }
        let Some(provider) = self.provider.repository_provider(document) else {
            return SemanticTarget::Unavailable;
        };
        let backend = std::ptr::from_ref(provider).cast::<()>().addr();
        if !self.bounded_lookups
            && let Some(answer) = self
                .app
                .matrix_answers()
                .get(&self.snapshot, document, byte)
        {
            let cached = self
                .cached_contexts
                .entry(backend)
                .or_insert_with(|| CachedContext {
                    document: document.path().into(),
                    context: provider.repository_context(&self.snapshot),
                    reused: false,
                    after_lookup: false,
                });
            if cached.context.as_deref() == Some(&answer.definitions.context) {
                cached.reused = true;
                self.requests += 1;
                self.reused += 1;
                return self.record_answer(backend, &answer);
            }
        }
        let lookup = self.lookups.entry(language.into()).or_default();
        if lookup.failure.is_some() {
            return SemanticTarget::Deferred(DeferredReason::ProviderFailure);
        }
        if self.bounded_lookups && lookup.requests >= REQUESTS_PER_LANGUAGE {
            return SemanticTarget::Deferred(DeferredReason::LanguageRequests);
        }
        if self.bounded_lookups && lookup.warm_lookup_time >= LOOKUP_TIME {
            return SemanticTarget::Deferred(DeferredReason::LanguageTime);
        }
        lookup.requests += 1;
        self.requests += 1;
        let started = Instant::now();
        let report_waiting = lookup.requests == 1
            || self
                .last_progress
                .is_none_or(|last| started.duration_since(last) >= PROGRESS_INTERVAL);
        if report_waiting {
            self.last_progress = Some(started);
        }
        let answer = provider.repository_definition_with_progress(
            self.snapshot.clone(),
            document.path(),
            byte,
            &|phase| {
                if self.progress.is_none() {
                    return;
                }
                let language = language.to_owned();
                report(
                    &self.progress,
                    match phase {
                        definitions::RepositoryPhase::Starting => Progress::Starting { language },
                        definitions::RepositoryPhase::Waiting if report_waiting => {
                            Progress::Waiting {
                                language,
                                first: lookup.requests == 1,
                                checked: self.requests - 1,
                                selected: self.selected,
                            }
                        }
                        definitions::RepositoryPhase::Waiting => return,
                    },
                );
            },
        );
        if self.bounded_lookups && lookup.requests > 1 {
            lookup.warm_lookup_time += started.elapsed();
        }
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => {
                lookup.failure = Some(error.chars().take(400).collect());
                return SemanticTarget::Unavailable;
            }
        };
        let retain = if self.bounded_lookups {
            false
        } else {
            let cached = self
                .cached_contexts
                .entry(backend)
                .or_insert_with(|| CachedContext {
                    document: document.path().into(),
                    context: None,
                    reused: false,
                    after_lookup: false,
                });
            if !cached.reused && !cached.after_lookup {
                cached.context = provider.repository_context(&self.snapshot);
                cached.after_lookup = true;
            }
            cached.context.as_deref() == Some(&answer.definitions.context)
        };
        let answer = Arc::new(answer);
        let result = self.record_answer(backend, &answer);
        if retain && !self.context_changed && !matches!(result, SemanticTarget::Unavailable) {
            self.app
                .matrix_answers()
                .insert(&self.snapshot, document, byte, answer);
        }
        result
    }
}
