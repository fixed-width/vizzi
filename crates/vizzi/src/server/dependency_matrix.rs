use super::{ApiError, Application};
use crate::matrix_evidence::{EvidenceReader, Matching, StoredEvidence};
use crate::{
    definitions::{self, Provider},
    matrix_cache::{CheckpointLookups, LookupBatch, PageKey, RestoredPage, SavedPage},
};
use axum::{
    Json,
    body::Body,
    extract::{Extension, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque, btree_map::Entry},
    convert::Infallible,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, mpsc, watch};
use vizzi_core::{
    dependency_matrix::{
        CoverageLocation, CoverageReason, DeferredReason, Evidence, ExternalColumn, Kind,
        MatrixLimits, ScanMode, SemanticResolver, SemanticTarget,
    },
    model::{ContentId, Document, DocumentVersion, Snapshot},
    query::SourceMatcher,
};

const PREVIEW_POSITIONS: usize = 2_048;
const REQUESTS_PER_LANGUAGE: usize = 48;
const REQUESTS_PER_PAGE: usize = 96;
const LOOKUP_TIME: Duration = Duration::from_secs(4);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

static PREVIEW_WORK: Semaphore = Semaphore::const_new(1);
static LEXICAL_WORK: Semaphore = Semaphore::const_new(1);
static SEMANTIC_WORK: Semaphore = Semaphore::const_new(1);
static EVIDENCE_WORK: Semaphore = Semaphore::const_new(1);
const EVIDENCE_PAGE_SIZE: usize = 8;
const EVIDENCE_FILTER_BYTES: usize = 4096;
const COVERAGE_PAGE_SIZE: usize = 16;

#[derive(Deserialize)]
pub(super) struct CoverageQuery {
    snapshot: String,
    key: String,
    reason: CoverageReason,
    #[serde(default)]
    offset: usize,
}

#[derive(Serialize)]
struct CoveragePage<'a> {
    total: usize,
    offset: usize,
    previous: Option<usize>,
    next: Option<usize>,
    items: Vec<CoverageLocation<'a>>,
}

#[derive(Serialize)]
struct CoverageGroup {
    reason: CoverageReason,
    label: &'static str,
    count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    indexed: Option<usize>,
}

pub(super) async fn coverage(
    State(app): State<Arc<Application>>,
    Query(query): Query<CoverageQuery>,
) -> Result<Response, ApiError> {
    let snapshot = pinned(&app, &query.snapshot)?;
    let coverage = app
        .matrix_evidence()
        .coverage(&query.key, snapshot.id())
        .ok_or((
            StatusCode::CONFLICT,
            "This coverage page expired. Refresh the matrix to reload it.".into(),
        ))?;
    tokio::task::spawn_blocking(move || {
        let total = coverage.len(query.reason);
        let offset = query.offset.min(total);
        let end = (offset + COVERAGE_PAGE_SIZE).min(total);
        let items = coverage
            .locations(&snapshot, query.reason, offset..end)
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Could not read coverage details.".into(),
                )
            })?;
        Ok(Json(CoveragePage {
            total,
            offset,
            previous: (offset > 0).then(|| offset.saturating_sub(COVERAGE_PAGE_SIZE)),
            next: (end < total).then_some(end),
            items,
        })
        .into_response())
    })
    .await
    .map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Could not read coverage details.".into(),
        )
    })?
}

#[derive(Deserialize)]
pub(super) struct EvidenceQuery {
    snapshot: String,
    key: String,
    cell: usize,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    filter: String,
    #[serde(default)]
    regex: bool,
    anchor: Option<usize>,
}

#[derive(Serialize)]
struct EvidencePage<'a> {
    total: usize,
    offset: usize,
    anchor: Option<usize>,
    items: Vec<EvidenceItem<'a>>,
}

#[derive(Serialize)]
struct EvidenceItem<'a> {
    index: usize,
    #[serde(flatten)]
    evidence: Evidence<'a>,
}

pub(super) async fn evidence(
    State(app): State<Arc<Application>>,
    Query(query): Query<EvidenceQuery>,
) -> Result<Response, ApiError> {
    if query.filter.len() > EVIDENCE_FILTER_BYTES {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("Source evidence filters accept up to {EVIDENCE_FILTER_BYTES} bytes."),
        ));
    }
    let snapshot = pinned(&app, &query.snapshot)?;
    let evidence = app
        .matrix_evidence()
        .get(&query.key, snapshot.id())
        .ok_or((
            StatusCode::CONFLICT,
            "This evidence page expired. Refresh the matrix to reload it.".into(),
        ))?;
    let permit = EVIDENCE_WORK.try_acquire().map_err(|_| {
        (
            StatusCode::TOO_MANY_REQUESTS,
            "Source evidence is busy".into(),
        )
    })?;
    let cancelled = Arc::new(AtomicBool::new(false));
    let _cancel = CancelOnDrop(Arc::clone(&cancelled));
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let count = evidence
            .cell_len(query.cell)
            .ok_or((StatusCode::NOT_FOUND, "Unknown source evidence cell".into()))?;
        let mut reader = evidence.reader(&snapshot, query.cell);
        let matching = if query.filter.is_empty() {
            None
        } else {
            let Some(indexes) = match_evidence(&mut reader, &evidence, &query, count, &cancelled)?
            else {
                return Ok(StatusCode::NO_CONTENT.into_response());
            };
            Some(indexes)
        };
        let total = matching.as_ref().map_or(count, |indexes| indexes.len());
        let offset = query.offset.min(total);
        let end = offset.saturating_add(EVIDENCE_PAGE_SIZE).min(total);
        let anchor = query.anchor.and_then(|index| match &matching {
            Some(indexes) => indexes.binary_search(&index).ok(),
            None => (index < count).then_some(index),
        });
        let mut items = Vec::with_capacity(end - offset);
        for rank in offset..end {
            let index = matching.as_ref().map_or(rank, |indexes| indexes[rank]);
            let Some(item) = reader.get(index).map_err(evidence_read_error)? else {
                return Err((
                    StatusCode::CONFLICT,
                    "Source evidence no longer matches this capture.".into(),
                ));
            };
            items.push(EvidenceItem {
                index,
                evidence: item,
            });
        }
        Ok(Json(EvidencePage {
            total,
            offset,
            anchor,
            items,
        })
        .into_response())
    })
    .await
    .map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Could not read source evidence".into(),
        )
    })?
}

fn evidence_read_error(_: std::io::Error) -> ApiError {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Could not read stored evidence.".into(),
    )
}

fn match_evidence(
    reader: &mut EvidenceReader<'_>,
    evidence: &StoredEvidence,
    query: &EvidenceQuery,
    count: usize,
    cancelled: &AtomicBool,
) -> Result<Option<Arc<[usize]>>, ApiError> {
    if let Ok(recent) = evidence.matching.lock()
        && let Some(recent) = recent.as_ref()
        && (recent.cell, recent.regex, recent.filter.as_str())
            == (query.cell, query.regex, query.filter.as_str())
    {
        return Ok(Some(Arc::clone(&recent.indexes)));
    }
    let mut matcher = SourceMatcher::new(&query.filter, query.regex, false).map_err(|error| {
        let message = error.to_string();
        let detail = message
            .lines()
            .last()
            .unwrap_or(&message)
            .trim_start_matches("error: ");
        (
            StatusCode::BAD_REQUEST,
            format!("Invalid regular expression ({detail})"),
        )
    })?;
    let mut indexes = Vec::new();
    for index in 0..count {
        if cancelled.load(Ordering::Acquire) {
            return Ok(None);
        }
        let Some(item) = reader.get(index).map_err(evidence_read_error)? else {
            return Err((
                StatusCode::CONFLICT,
                "Source evidence no longer matches this capture.".into(),
            ));
        };
        if matcher.matches_path(item.source)
            || matcher.matches_path(&item.target)
            || matcher.matches_text(&item.written)
            || matcher.matches_text(item.kind.label())
            || matcher.matches_text(&format!("{}:{}", item.source, item.line))
        {
            indexes.push(index);
        }
    }
    let indexes: Arc<[usize]> = indexes.into();
    if let Ok(mut recent) = evidence.matching.lock() {
        *recent = Some(Matching {
            cell: query.cell,
            filter: query.filter.clone(),
            regex: query.regex,
            indexes: Arc::clone(&indexes),
        });
    }
    Ok(Some(indexes))
}

#[derive(Deserialize)]
pub(super) struct MatrixQuery {
    limits: Option<String>,
    snapshot: String,
    scope: Option<String>,
    offset: Option<usize>,
    #[serde(default)]
    source_only: bool,
    #[serde(default)]
    stream: bool,
    #[serde(default)]
    refresh: bool,
    #[serde(default)]
    resume: bool,
    #[serde(skip)]
    background: bool,
}

#[derive(Deserialize)]
pub(super) struct ProjectQuery {
    limits: Option<String>,
    snapshot: String,
    offset: Option<usize>,
}

#[derive(Deserialize)]
pub(super) struct PreviewQuery {
    snapshot: String,
    from: usize,
    to: usize,
    #[serde(default)]
    offset: usize,
}

pub(super) async fn preview(
    State(app): State<Arc<Application>>,
    Query(query): Query<PreviewQuery>,
    provider: Option<Extension<Arc<dyn Provider>>>,
) -> Result<Response, ApiError> {
    for max_file_kib in [query.from, query.to] {
        MatrixLimits {
            max_file_kib,
            ..Default::default()
        }
        .validate()
        .map_err(|error| (StatusCode::BAD_REQUEST, error.into()))?;
    }
    let permit = PREVIEW_WORK.acquire().await.map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Preview unavailable".to_owned(),
        )
    })?;
    let snapshot = pinned(&app, &query.snapshot)?;
    require_current(&app, &snapshot)?;
    let cancelled = Arc::new(AtomicBool::new(false));
    let _cancel = CancelOnDrop(cancelled.clone());
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut files = Vec::new();
        let mut count = 0;
        for doc in vizzi_core::dependency_matrix::size_changes(
            &snapshot,
            query.from,
            query.to,
            || cancelled.load(Ordering::Acquire),
            |doc| {
                provider
                    .as_ref()
                    .is_some_and(|p| p.repository_provider(doc).is_some())
            },
        ) {
            if count >= query.offset && files.len() < 32 {
                files
                    .push(serde_json::json!({"path":doc.path(), "kib":doc.bytes().div_ceil(1024)}));
            }
            count += 1;
        }
        require_current(&app, &snapshot)?;
        Ok((
            [(header::CACHE_CONTROL, "no-store")],
            Json(serde_json::json!({
                "snapshot":query.snapshot,"count":count,"files":files,"offset":query.offset,
            })),
        )
            .into_response())
    })
    .await
    .map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Could not preview scan settings".to_owned(),
        )
    })?
}

fn requested_limits(app: &Application, encoded: Option<&str>) -> Result<MatrixLimits, ApiError> {
    let Some(encoded) = encoded else {
        return Ok(app.dependency_matrix().limits());
    };
    serde_json::from_str::<MatrixLimits>(encoded)
        .map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                "Invalid dependency scan settings".to_owned(),
            )
        })?
        .validate()
        .map_err(|error| (StatusCode::BAD_REQUEST, error.to_owned()))
}

/// Warm one root page without allocating a tab grid or evicting the open inspectors.
pub(super) async fn project(
    State(app): State<Arc<Application>>,
    Query(query): Query<ProjectQuery>,
    provider: Option<Extension<Arc<dyn Provider>>>,
) -> Result<Response, ApiError> {
    if requested_limits(&app, query.limits.as_deref())?.scan != ScanMode::Project {
        return Err((
            StatusCode::BAD_REQUEST,
            "Project scanning is disabled.".into(),
        ));
    }
    let page = MatrixQuery {
        limits: query.limits,
        snapshot: query.snapshot,
        scope: None,
        offset: query.offset,
        source_only: false,
        stream: true,
        refresh: false,
        resume: true,
        background: true,
    };
    let Some(bytes) = matrix_bytes(app, page, provider.map(|Extension(p)| p), None, None).await?
    else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    let mut summary: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&bytes)
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Invalid project page".into(),
            )
        })?;
    summary.retain(|key, _| {
        matches!(
            key.as_str(),
            "snapshot"
                | "offset"
                | "total"
                | "page_size"
                | "coverage"
                | "lookup_counts"
                | "semantic_errors"
        )
    });
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(summary)).into_response())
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
    let Some(bytes) = matrix_bytes(app, query, provider, None, None).await? else {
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
        #[serde(skip_serializing_if = "Option::is_none")]
        batch: Option<(usize, usize)>,
    },
    Resolving {
        checked: usize,
        selected: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        batch: Option<(usize, usize)>,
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
    // Progress can coalesce, but the validated intermediate grid must reach the reader.
    let (preview, grids) = mpsc::channel(1);
    let load = Box::pin(matrix_bytes(
        app,
        query,
        provider,
        Some(sender.clone()),
        Some(preview),
    ));
    let stream =
        futures_util::stream::unfold(Some((load, receiver, sender, grids)), |state| async move {
            let (mut load, mut receiver, sender, mut grids) = state?;
            tokio::select! {
                biased;
                Some(bytes) = grids.recv() => {
                    Some((Ok::<_, Infallible>(bytes), Some((load, receiver, sender, grids))))
                }
                Ok(()) = receiver.changed() => {
                    let mut bytes = serde_json::to_vec(&*receiver.borrow_and_update()).ok()?;
                    bytes.push(b'\n');
                    Some((Ok::<_, Infallible>(bytes), Some((load, receiver, sender, grids))))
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
    preview: Option<mpsc::Sender<Vec<u8>>>,
) -> Result<Option<Vec<u8>>, ApiError> {
    let limits = requested_limits(&app, query.limits.as_deref())?;
    let scope = query.scope.unwrap_or_else(|| ".".into());
    let snapshot = pinned(&app, &query.snapshot)?;
    let offset = vizzi_core::dependency_matrix::page_offset(
        &snapshot,
        &scope,
        query.offset.unwrap_or_default(),
    )
    .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?;
    let semantic_available = if let Some(provider) = provider.as_ref() {
        vizzi_core::dependency_matrix::has_semantic_sources(&snapshot, &scope, offset, |doc| {
            provider.repository_provider(doc).is_some()
        })
        .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?
    } else {
        false
    };
    let prepare = if semantic_available
        && query.source_only
        && !query.stream
        && is_current(&app, &snapshot)
    {
        provider.clone()
    } else {
        None
    };
    let provider = provider.filter(|_| semantic_available && !query.source_only);
    if provider.is_some() || query.background {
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
    if provider.is_some() || query.background {
        require_current(&app, &snapshot)?;
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    let _cancel = CancelOnDrop(cancelled.clone());
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let is_cancelled = || cancelled.load(Ordering::Acquire);
        let projector = &app.dependency_matrix().with_limits(limits);
        let cache = app.matrix_cache();
        let current_configuration = || {
            prepare
                .as_ref()
                .or(provider.as_ref())
                .map(|provider| provider.matrix_configuration())
        };
        let configuration = current_configuration();
        let source_page = !semantic_available && projector.limits().scan == ScanMode::Project;
        let page_key = std::cell::LazyCell::new(|| {
            PageKey::new(
                scope.clone(),
                offset,
                configuration
                    .as_ref()
                    .map(|value| format!("provider/{value}"))
                    .unwrap_or_default(),
                projector.limits(),
            )
            .with_sources(&snapshot)
        });
        if let Some(cache) = cache {
            cache.prepare(projector);
            if (query.source_only || query.background)
                && query.resume
                && !query.refresh
                && (source_page || configuration.is_some())
                && is_current(&app, &snapshot)
                && let Some(RestoredPage {
                    matrix: bytes,
                    evidence: Some((key, index)),
                    coverage: Some((coverage_key, coverage_index)),
                }) = cache.restored_page(snapshot.id(), &page_key)
                && is_current(&app, &snapshot)
                && current_configuration() == configuration
            {
                if query.background {
                    return Ok(Some(bytes));
                }
                cache.promote(snapshot.id(), &page_key);
                app.matrix_evidence().retain_coverage(
                    coverage_key,
                    snapshot.id().clone(),
                    coverage_index,
                );
                app.matrix_evidence()
                    .retain(key, snapshot.id().clone(), index);
                return Ok(Some(bytes));
            }
        }
        if query.refresh && provider.is_some() {
            app.matrix_answers().clear();
        }
        report(&progress, Progress::Scanning);
        let saved_lookups = if query.stream && !query.refresh {
            cache
                .zip(configuration.as_deref())
                .and_then(|(cache, configuration)| cache.lookups(configuration))
        } else {
            None
        };
        let mut resolver = provider.as_deref().map(|provider| MatrixResolver {
            app: app.clone(),
            provider,
            snapshot: snapshot.clone(),
            cancelled: cancelled.clone(),
            lookups: BTreeMap::new(),
            contexts: BTreeMap::new(),
            cached_contexts: BTreeMap::new(),
            repository_scans: BTreeMap::new(),
            retained_answers: BTreeMap::new(),
            saved_lookups,
            observed: cache
                .filter(|cache| query.stream && cache.saves_pages())
                .map(|cache| LookupBatch::new(cache.lookup_budget())),
            resume: query.resume,
            replay: false,
            external: ExternalObservations::default(),
            requests: 0,
            reused: 0,
            selected: 0,
            bounded_lookups: !query.stream,
            pass: LookupPass::Single,
            batch: None,
            allow_preview: preview.is_some(),
            last_progress: None,
            progress,
            context_changed: false,
            last_target: None,
        });
        loop {
            let semantics = resolver.as_mut().map(|r| r as &mut dyn SemanticResolver);
            let projected = if let Some(provider) = &prepare {
                projector.project_source_cancellable(
                    &snapshot,
                    &scope,
                    offset,
                    &|doc| provider.repository_provider(doc).is_some(),
                    &is_cancelled,
                )
            } else if query.stream {
                projector.project_expanded_cancellable(
                    &snapshot,
                    &scope,
                    offset,
                    semantics,
                    &is_cancelled,
                )
            } else {
                projector.project_cancellable(&snapshot, &scope, offset, semantics, &is_cancelled)
            };
            let Some(matrix) =
                projected.map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?
            else {
                if let Some(cache) = cache {
                    cache.checkpoint(projector, snapshot.id(), None, || Ok::<(), ApiError>(()))?;
                }
                return Ok(None);
            };
            let interim = resolver
                .as_ref()
                .is_some_and(|resolver| matches!(resolver.pass, LookupPass::Preview(_)));
            if is_cancelled() {
                return Ok(None);
            }
            let EncodedMatrix {
                bytes,
                evidence_key,
                coverage_key,
                complete,
            } = encode_matrix(
                &matrix,
                resolver.as_ref(),
                semantic_available,
                query.source_only
                    && !query.stream
                    && matrix.coverage.values().any(|c| {
                        c.syntax_scan_limited > 0
                            || (projector.limits().scan == ScanMode::Project
                                && c.syntax_reference_limited > 0)
                    }),
            )?;
            let save = query.stream
                && !interim
                && !matrix
                    .coverage_index
                    .coverage_groups()
                    .any(|(reason, _)| reason == CoverageReason::SourceUnavailable)
                && (complete || (source_page && is_current(&app, &snapshot)));
            if is_cancelled() {
                return Ok(None);
            }
            let observed = resolver
                .as_mut()
                .filter(|_| save)
                .and_then(|resolver| resolver.observed.take());
            let validate = || {
                if query.background {
                    require_current(&app, &snapshot)?;
                }
                if let Some(resolver) = &resolver {
                    if configuration.as_deref()
                        != Some(resolver.provider.matrix_configuration().as_str())
                    {
                        return Err(semantic_conflict());
                    }
                    resolver.require_fresh(true)?;
                }
                Ok(())
            };
            if let Some(cache) = cache.filter(|_| !interim) {
                let page = if save && cache.saves_pages() {
                    serde_json::value::RawValue::from_string(
                        String::from_utf8_lossy(&bytes).into_owned(),
                    )
                    .ok()
                    .map(|data| SavedPage {
                        background: query.background,
                        key: page_key.clone(),
                        matrix: data,
                        evidence: Some(&matrix.evidence_index),
                        coverage: Some(&matrix.coverage_index),
                        lookups: observed
                            .filter(|batch| !batch.is_empty())
                            .zip(configuration.as_ref())
                            .map(|(batch, configuration)| batch.finish(configuration.clone())),
                    })
                } else {
                    None
                };
                cache.checkpoint(projector, snapshot.id(), page, validate)?;
            } else {
                validate()?;
            }
            if is_cancelled() {
                return Ok(None);
            }
            if query.background {
                return Ok(Some(bytes));
            }
            app.matrix_evidence().retain_coverage(
                coverage_key,
                snapshot.id().clone(),
                matrix.coverage_index,
            );
            app.matrix_evidence().retain(
                evidence_key,
                snapshot.id().clone(),
                matrix.evidence_index,
            );
            if let Some(resolver) = resolver.as_mut()
                && let LookupPass::Preview(answers) = &mut resolver.pass
                && let Some(sender) = &preview
            {
                resolver.pass = LookupPass::Complete(std::mem::take(answers));
                let mut event = Vec::with_capacity(bytes.len() + 13);
                event.extend_from_slice(b"{\"preview\":");
                event.extend_from_slice(&bytes);
                event.extend_from_slice(b"}\n");
                if sender.try_send(event).is_err() {
                    return Ok(None);
                }
                continue;
            }
            return Ok(Some(bytes));
        }
    })
    .await
    .map_err(|_| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Could not prepare the dependency matrix".into(),
        )
    })?
}

struct EncodedMatrix {
    bytes: Vec<u8>,
    evidence_key: ContentId,
    coverage_key: ContentId,
    complete: bool,
}

fn encode_matrix(
    matrix: &vizzi_core::dependency_matrix::Matrix<'_>,
    resolver: Option<&MatrixResolver<'_>>,
    semantic_available: bool,
    source_pending: bool,
) -> Result<EncodedMatrix, ApiError> {
    let (detail, lookup_counts) = if let Some(resolver) = resolver {
        resolver.require_fresh(false)?;
        let failures: BTreeMap<_, _> = resolver
            .lookups
            .iter()
            .filter_map(|(language, lookup)| {
                lookup
                    .failure
                    .as_ref()
                    .map(|failure| (language.clone(), failure.clone()))
            })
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
    #[derive(serde::Serialize)]
    struct ResponseData<'a, 'matrix> {
        #[serde(flatten)]
        matrix: &'matrix vizzi_core::dependency_matrix::Matrix<'a>,
        evidence_key: &'matrix ContentId,
        coverage_key: &'matrix ContentId,
        coverage_groups: Vec<CoverageGroup>,
        kind_labels: BTreeMap<Kind, &'static str>,
        semantic_errors: BTreeMap<String, String>,
        semantic_available: bool,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        source_pending: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        lookup_counts: Option<LookupCounts>,
        #[serde(skip_serializing_if = "Option::is_none")]
        saved_scan: Option<bool>,
    }
    let complete = detail.is_empty()
        && lookup_counts
            .as_ref()
            .is_some_and(|counts| counts.checked == counts.selected);
    let mut evidence_hash = blake3::Hasher::new();
    serde_json::to_writer(&mut evidence_hash, &matrix.evidence_index).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not encode source evidence".into(),
        )
    })?;
    let evidence_key = ContentId::derive(&[
        matrix.snapshot.as_str().as_bytes(),
        evidence_hash.finalize().as_bytes(),
    ]);
    let mut coverage_hash = blake3::Hasher::new();
    serde_json::to_writer(&mut coverage_hash, &matrix.coverage_index).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not encode coverage details".into(),
        )
    })?;
    let coverage_key = ContentId::derive(&[
        matrix.snapshot.as_str().as_bytes(),
        coverage_hash.finalize().as_bytes(),
    ]);
    let kind_labels = matrix
        .cells
        .iter()
        .flat_map(|cell| cell.kinds.keys().map(|&kind| (kind, kind.label())))
        .collect();
    let bytes = serde_json::to_vec(&ResponseData {
        matrix,
        evidence_key: &evidence_key,
        coverage_key: &coverage_key,
        coverage_groups: matrix
            .coverage_index
            .coverage_groups()
            .map(|(reason, count)| {
                let retained = matrix.coverage_index.coverage_len(reason);
                CoverageGroup {
                    reason,
                    label: reason.label(),
                    count,
                    indexed: (retained < count).then_some(retained),
                }
            })
            .collect(),
        kind_labels,
        semantic_errors: detail,
        semantic_available,
        source_pending,
        lookup_counts,
        saved_scan: resolver.filter(|resolver| resolver.replay).map(|_| true),
    })
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not encode the dependency matrix".into(),
        )
    })?;

    Ok(EncodedMatrix {
        bytes,
        evidence_key,
        coverage_key,
        complete,
    })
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
    reused_previous_capture: bool,
    after_lookup: bool,
}

type CheckedPositions = VecDeque<(DocumentVersion, usize, SemanticTarget)>;

// The second projection uses the same provider sessions and consumes each
// checked position exactly once, even for providers without a reusable cache.
enum LookupPass {
    Single,
    Preview(CheckedPositions),
    Complete(CheckedPositions),
}

struct MatrixResolver<'provider> {
    app: Arc<Application>,
    provider: &'provider dyn Provider,
    snapshot: Arc<Snapshot>,
    cancelled: Arc<AtomicBool>,
    lookups: BTreeMap<String, LanguageLookups>,
    contexts: BTreeMap<usize, String>,
    cached_contexts: BTreeMap<usize, CachedContext>,
    repository_scans: BTreeMap<usize, Option<Box<dyn definitions::RepositoryScan + 'provider>>>,
    retained_answers: definitions::RetainedAnswers,
    saved_lookups: Option<CheckpointLookups>,
    observed: Option<LookupBatch>,
    resume: bool,
    replay: bool,
    external: ExternalObservations,
    requests: usize,
    reused: usize,
    selected: usize,
    bounded_lookups: bool,
    pass: LookupPass,
    batch: Option<(usize, usize)>,
    allow_preview: bool,
    last_progress: Option<Instant>,
    progress: Option<ProgressSender>,
    context_changed: bool,
    last_target: Option<(DocumentVersion, String)>,
}

#[derive(Default)]
struct ExternalObservations {
    origins: BTreeMap<String, ExternalColumn>,
    manifests: BTreeMap<PathBuf, ContentId>,
}

impl ExternalObservations {
    fn record(&mut self, dependency: &definitions::RepositoryDependency) -> bool {
        let column = &dependency.target.column;
        let expected = self
            .origins
            .entry(column.id.clone())
            .or_insert_with(|| column.clone());
        expected == column
            && dependency.manifest.as_ref().is_none_or(|(root, manifest)| {
                self.manifests
                    .entry(root.clone())
                    .or_insert_with(|| manifest.clone())
                    == manifest
            })
    }
}

impl MatrixResolver<'_> {
    fn repository_destinations_are_in_project(
        snapshot: &Snapshot,
        router: &dyn Provider,
        project: &dyn Provider,
        answer: &definitions::RepositoryAnswer,
    ) -> bool {
        let definitions = &answer.definitions;
        definitions.outside == 0
            && answer.dependencies.is_empty()
            && !definitions.locations.is_empty()
            && definitions.locations.iter().all(|location| {
                location.capture.is_none()
                    && snapshot
                        .file_by_path(&location.path)
                        .and_then(|doc| router.repository_provider(doc))
                        .is_some_and(|target| std::ptr::addr_eq(project, target))
            })
    }

    fn require_fresh(&self, verify_reused_sources: bool) -> Result<(), ApiError> {
        if self.context_changed
            || (!self.replay && !self.manifests_match())
            || !self.repository_contexts_match(verify_reused_sources)
        {
            return Err(semantic_conflict());
        }
        require_current(&self.app, &self.snapshot)
    }

    fn manifests_match(&self) -> bool {
        self.external.manifests.iter().all(|(path, expected)| {
            crate::ecmascript_dependencies::manifest_id(path)
                .is_ok_and(|actual| &actual == expected)
        })
    }

    fn repository_contexts_match(&self, verify_reused_sources: bool) -> bool {
        let prepared_match = self.repository_scans.iter().all(|(backend, scan)| {
            scan.as_ref().is_none_or(|scan| {
                let previous_capture = verify_reused_sources.then(|| {
                    self.cached_contexts
                        .get(backend)
                        .is_some_and(|entry| entry.reused_previous_capture)
                });
                scan.verify(
                    self.contexts.get(backend).map(String::as_str),
                    previous_capture,
                )
            })
        });
        prepared_match
            && self.cached_contexts.iter().all(|(backend, entry)| {
                if !entry.reused
                    || self
                        .repository_scans
                        .get(backend)
                        .is_some_and(Option::is_some)
                {
                    return true;
                }
                self.snapshot
                    .file_by_path(&entry.document)
                    .and_then(|doc| self.provider.repository_provider(doc))
                    .and_then(|provider| {
                        if verify_reused_sources {
                            provider.verify_repository_reuse(
                                &self.snapshot,
                                entry.reused_previous_capture,
                            )
                        } else {
                            provider.repository_context(&self.snapshot)
                        }
                    })
                    == entry.context
            })
    }

    fn record_answer(
        &mut self,
        backend: usize,
        document: &Document,
        byte: usize,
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
        // A Go import query starts inside the quoted path. gopls returns a
        // location for every compiled file of the imported package.
        let go_import = if document.classification().assigned_language() == Some("go") && byte > 0 {
            let Ok(prefix) = document.captured().reader().read(byte - 1..byte, 1) else {
                return SemanticTarget::SourceUnavailable;
            };
            matches!(prefix.as_ref(), b"\"" | b"`")
        } else {
            false
        };
        self.interpret(answer, go_import)
    }

    fn record_lookup(
        &mut self,
        backend: usize,
        document: &Document,
        byte: usize,
        answer: &Arc<definitions::RepositoryAnswer>,
    ) -> SemanticTarget {
        let result = self.record_answer(backend, document, byte, answer);
        if let Some(observed) = &mut self.observed
            && !self.context_changed
            && !matches!(
                result,
                SemanticTarget::Unavailable | SemanticTarget::SourceUnavailable
            )
        {
            observed.record(document.path(), byte, answer.clone());
        }
        result
    }

    fn interpret(
        &mut self,
        answer: &definitions::RepositoryAnswer,
        go_import: bool,
    ) -> SemanticTarget {
        fn directory(path: &str) -> &str {
            path.rsplit_once('/').map_or("", |(directory, _)| directory)
        }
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
            // LSP counts bare CR as a line break too. Validate against the
            // actual captured text and keep at most one backed target hot.
            let text = if let Some(text) = doc.resident_source() {
                text
            } else {
                if self
                    .last_target
                    .as_ref()
                    .is_none_or(|(version, _)| version != doc.version())
                {
                    self.last_target = None;
                    let input = match doc
                        .captured()
                        .read_text(vizzi_core::model::BULK_SOURCE_LIMIT)
                    {
                        Ok(Some(text)) => text,
                        Ok(None) => return SemanticTarget::Unavailable,
                        Err(_) => return SemanticTarget::SourceUnavailable,
                    };
                    self.last_target = Some((doc.version().clone(), input.into_owned()));
                }
                self.last_target.as_ref().expect("target loaded").1.as_str()
            };
            if definitions::byte_offset(text, location.position).is_err() {
                return SemanticTarget::Unavailable;
            }
            if path.is_some_and(|current| {
                current != location.path
                    && !(go_import && directory(current) == directory(&location.path))
            }) {
                return SemanticTarget::Ambiguous;
            }
            path = Some(path.map_or(location.path.as_str(), |current| {
                current.min(&location.path)
            }));
        }
        let mut named: Option<&vizzi_core::dependency_matrix::ExternalTarget> = None;
        for dependency in &answer.dependencies {
            let target = &dependency.target;
            if !self.external.record(dependency) {
                self.context_changed = true;
                return SemanticTarget::Unavailable;
            }
            if named.is_some_and(|known| {
                known != target
                    && !(go_import
                        && known.column == target.column
                        && directory(&known.path) == directory(&target.path))
            }) {
                return SemanticTarget::Ambiguous;
            }
            named = Some(
                named
                    .filter(|known| known.path <= target.path)
                    .unwrap_or(target),
            );
        }
        let context = &answer.definitions.context;
        match (path, named, external) {
            (Some(_), Some(_), _) | (_, Some(_), true) | (Some(_), None, true) => {
                SemanticTarget::Ambiguous
            }
            (Some(path), None, false) => SemanticTarget::Captured {
                path: path.to_owned(),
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

fn semantic_conflict() -> ApiError {
    (
        StatusCode::CONFLICT,
        "Semantic analysis changed during the matrix query. Refresh to retry.".into(),
    )
}

impl SemanticResolver for MatrixResolver<'_> {
    fn supports(&self, document: &Document) -> bool {
        self.provider.repository_provider(document).is_some()
    }

    fn begin_batch(&mut self, processed: usize, total: usize) {
        self.batch = Some((processed, total));
        // A subset of the page cannot establish a complete saved replay.
        // Recheck individual hits against the live provider across batches.
        self.resume = false;
        if processed == 0 {
            self.selected = 0;
        }
    }

    fn prepare(&mut self, positions: &mut dyn Iterator<Item = (&Document, usize)>) {
        if self.bounded_lookups
            || matches!(self.pass, LookupPass::Preview(_))
            || (matches!(self.pass, LookupPass::Complete(_)) && self.batch.is_none())
        {
            return;
        }
        if self.resume
            && let Some(saved) = &self.saved_lookups
            && &saved.snapshot == self.snapshot.id()
        {
            let mut contexts = BTreeMap::new();
            let mut external = ExternalObservations::default();
            let selection: Vec<_> = positions.collect();
            let mut complete = !selection.is_empty();
            let conflicting = selection.iter().any(|(document, byte)| {
                let (Some(provider), Some(answer)) = (
                    self.provider.repository_provider(document),
                    saved.answers.get(document.path(), *byte),
                ) else {
                    complete = false;
                    return false;
                };
                let backend = std::ptr::from_ref(provider).cast::<()>().addr();
                let context = answer.definitions.context.as_str();
                *contexts.entry(backend).or_insert(context) != context
                    || answer
                        .dependencies
                        .iter()
                        .any(|dependency| !external.record(dependency))
            });
            if conflicting {
                self.saved_lookups = None;
            } else if complete {
                self.replay = true;
                self.observed = None;
            } else {
                self.retained_answers =
                    self.app.matrix_answers().retain(&mut selection.into_iter());
            }
        } else {
            self.retained_answers = self.app.matrix_answers().retain(positions);
        }
        if self.allow_preview
            && !self.replay
            && self.requests == 0
            && matches!(self.pass, LookupPass::Single)
            && self.selected.saturating_sub(self.retained_answers.len()) > 2 * PREVIEW_POSITIONS
        {
            self.pass = LookupPass::Preview(VecDeque::new());
        }
    }

    fn positions_selected(&mut self, count: usize) {
        if self.batch.is_some() {
            self.selected += count;
        } else {
            if matches!(self.pass, LookupPass::Complete(_)) && count != self.selected {
                self.context_changed = true;
            }
            self.selected = count;
        }
        report(
            &self.progress,
            Progress::Resolving {
                checked: self.requests,
                selected: self.selected,
                batch: self.batch,
            },
        );
    }

    fn resolve(&mut self, document: &Document, byte: usize) -> SemanticTarget {
        match &mut self.pass {
            LookupPass::Preview(prefix) if prefix.len() >= PREVIEW_POSITIONS => {
                return SemanticTarget::Deferred(DeferredReason::PreviewPending);
            }
            LookupPass::Complete(prefix) => {
                if let Some((version, position, target)) = prefix.pop_front() {
                    if document.version() != &version || byte != position {
                        self.context_changed = true;
                        return SemanticTarget::Deferred(DeferredReason::Interrupted);
                    }
                    return target;
                }
            }
            _ => {}
        }
        let target = self.lookup(document, byte);
        if let LookupPass::Preview(prefix) = &mut self.pass {
            prefix.push_back((document.version().clone(), byte, target.clone()));
        }
        target
    }
}

impl MatrixResolver<'_> {
    fn lookup(&mut self, document: &Document, byte: usize) -> SemanticTarget {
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
        if self.replay {
            let Some(answer) = self
                .saved_lookups
                .as_ref()
                .and_then(|saved| saved.answers.get(document.path(), byte))
                .cloned()
            else {
                self.context_changed = true;
                return SemanticTarget::Unavailable;
            };
            self.requests += 1;
            self.reused += 1;
            return self.record_answer(backend, document, byte, &answer);
        }
        let retained = self
            .retained_answers
            .get(&(document.version().clone(), byte))
            .map(|retained| (retained.snapshot.as_ref(), &retained.answer));
        let saved = self.saved_lookups.as_ref().and_then(|saved| {
            saved
                .answers
                .get(document.path(), byte)
                .map(|answer| (&saved.snapshot, answer))
        });
        let candidates = [retained, saved].map(|candidate| {
            let (capture, answer) = candidate?;
            let previous_capture = capture != self.snapshot.id();
            (!previous_capture
                || (provider.reuses_repository_context_across_captures()
                    && Self::repository_destinations_are_in_project(
                        &self.snapshot,
                        self.provider,
                        provider,
                        answer,
                    )))
            .then_some((previous_capture, answer))
        });
        if candidates.iter().any(Option::is_some) {
            let cached = self
                .cached_contexts
                .entry(backend)
                .or_insert_with(|| CachedContext {
                    document: document.path().into(),
                    context: provider.repository_context(&self.snapshot),
                    reused: false,
                    reused_previous_capture: false,
                    after_lookup: false,
                });
            let answer = candidates
                .into_iter()
                .flatten()
                .find(|(_, answer)| cached.context.as_deref() == Some(&answer.definitions.context))
                .map(|(previous_capture, answer)| (previous_capture, answer.clone()));
            if let Some((previous_capture, answer)) = answer {
                cached.reused = true;
                cached.reused_previous_capture |= previous_capture;
                self.requests += 1;
                self.reused += 1;
                return self.record_lookup(backend, document, byte, &answer);
            }
        }
        if self.cancelled.load(Ordering::Acquire) {
            return SemanticTarget::Deferred(DeferredReason::Interrupted);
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
        let progress = |phase| {
            if self.progress.is_none() {
                return;
            }
            let language = language.to_owned();
            report(
                &self.progress,
                match phase {
                    definitions::RepositoryPhase::Starting => Progress::Starting { language },
                    definitions::RepositoryPhase::Waiting if report_waiting => Progress::Waiting {
                        language,
                        first: lookup.requests == 1,
                        checked: self.requests - 1,
                        selected: self.selected,
                        batch: self.batch,
                    },
                    definitions::RepositoryPhase::Waiting => return,
                },
            );
        };
        let prepared = if self.bounded_lookups {
            Ok(None)
        } else {
            match self.repository_scans.entry(backend) {
                Entry::Occupied(entry) => Ok(entry.into_mut().as_deref()),
                Entry::Vacant(entry) => provider
                    .prepare_repository_scan(self.snapshot.clone())
                    .map(|scan| entry.insert(scan).as_deref()),
            }
        };
        let answer = prepared.and_then(|scan| match scan {
            Some(scan) => scan.definition(document.path(), byte, &progress),
            None => provider.repository_definition_with_progress(
                self.snapshot.clone(),
                document.path(),
                byte,
                &progress,
            ),
        });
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
                    reused_previous_capture: false,
                    after_lookup: false,
                });
            if !cached.reused && !cached.after_lookup {
                cached.context = provider.repository_context(&self.snapshot);
                cached.after_lookup = true;
            }
            cached.context.as_deref() == Some(&answer.definitions.context)
        };
        let answer = Arc::new(answer);
        let result = self.record_lookup(backend, document, byte, &answer);
        if retain
            && !self.context_changed
            && !matches!(
                result,
                SemanticTarget::Unavailable | SemanticTarget::SourceUnavailable
            )
        {
            self.app
                .matrix_answers()
                .insert(&self.snapshot, document, byte, answer);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cache::Cache,
        definitions::{RepositoryAnswer, RepositoryDependency},
        engine::Engine,
        source::Directory,
    };
    use axum::http::Request;
    use http_body_util::BodyExt;
    use std::fs;
    use tower::ServiceExt;

    #[derive(Default)]
    struct Definitions(Option<PathBuf>);

    impl Provider for Definitions {
        fn repository_provider(&self, _: &Document) -> Option<&dyn Provider> {
            Some(self)
        }

        fn repository_definition(
            &self,
            _: Arc<Snapshot>,
            _: &str,
            _: usize,
        ) -> Result<RepositoryAnswer, String> {
            let mut answer: RepositoryAnswer = definitions::Answer {
                locations: Vec::new(),
                outside: 0,
                context: "test".into(),
            }
            .into();
            if let Some(package) = &self.0 {
                answer.dependencies.push(RepositoryDependency {
                    target: vizzi_core::dependency_matrix::ExternalTarget {
                        column: ExternalColumn {
                            id: "fixture".into(),
                            label: package.file_name().unwrap().to_string_lossy().into(),
                            version: None,
                            language: "typescript".into(),
                        },
                        path: "index.d.ts".into(),
                    },
                    manifest: Some((
                        package.clone(),
                        crate::ecmascript_dependencies::manifest_id(package)?,
                    )),
                });
            }
            Ok(answer)
        }

        fn resolve(
            &self,
            _: Arc<Snapshot>,
            _: &vizzi_core::structure::CallLookup,
        ) -> Result<definitions::Answer, String> {
            Err("Expected a repository lookup".into())
        }
    }

    #[tokio::test]
    async fn coverage_spill_failure_keeps_live_and_restored_grids_available() {
        use crate::{application::MatrixCacheLimits, matrix_settings::CacheBytes};

        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("app.ts"),
            "import './missing.ts';\n".repeat(120),
        )
        .unwrap();
        fs::write(root.path().join("lib.rs"), "mod missing;").unwrap();
        let engine = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(cache.path().join("analysis")),
            1,
        )
        .unwrap();

        for (query, restored) in [
            ("stream=true", false),
            ("source_only=true&resume=true", true),
        ] {
            let app = Arc::new(Application::new("matrix".into()).unwrap());
            let mut limits = MatrixCacheLimits::default();
            limits.coverage.mib = CacheBytes(256);
            app.set_matrix_cache_limits(limits).unwrap();
            app.set_matrix_cache_file(cache.path().join("matrix.json"))
                .unwrap();
            app.matrix_evidence()
                .spill_directory
                .set(cache.path().join("missing"))
                .unwrap();
            app.publish(
                app.request(),
                engine.refresh(None, &|| false).unwrap().unwrap(),
            );
            let snapshot = app.snapshot().unwrap();
            let provider: Arc<dyn Provider> = Arc::new(Definitions::default());
            let response = crate::server::router(app.clone())
                .layer(Extension(provider))
                .oneshot(
                    Request::get(format!(
                        "/api/dependency-matrix?snapshot={}&{query}",
                        snapshot.id().as_str()
                    ))
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let body = response.into_body().collect().await.unwrap().to_bytes();
            let result: serde_json::Value =
                serde_json::from_str(std::str::from_utf8(&body).unwrap().lines().last().unwrap())
                    .unwrap();
            let grid = result.get("matrix").unwrap_or(&result);
            assert_eq!(grid["coverage"]["typescript"]["unmatched"], 120, "{result}");
            assert_eq!(grid["saved_scan"].as_bool().unwrap_or_default(), restored);
            let key = grid["coverage_key"].as_str().unwrap();
            assert!(app.matrix_evidence().coverage(key, snapshot.id()).is_none());
        }
    }

    #[tokio::test]
    async fn an_edit_published_during_a_checkpoint_rejects_the_old_enrichment() {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let caller = root.path().join("app.ts");
        fs::write(&caller, "import './target.ts';").unwrap();
        fs::write(root.path().join("target.ts"), "export const value = 1;").unwrap();
        let engine = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(cache.path().join("analysis")),
            1,
        )
        .unwrap();
        let app = Arc::new(Application::new("matrix".into()).unwrap());
        app.set_matrix_cache_file(cache.path().join("matrix.json"))
            .unwrap();
        app.publish(
            app.request(),
            engine.refresh(None, &|| false).unwrap().unwrap(),
        );
        let first = app.snapshot().unwrap();
        fs::write(&caller, "import './target.ts';\n// saved edit").unwrap();
        let second = engine.refresh(Some(&first), &|| false).unwrap().unwrap();
        let weak = Arc::downgrade(&app);
        app.matrix_cache().unwrap().after_next_stage(move || {
            let app = weak.upgrade().unwrap();
            app.publish(app.request(), second);
        });
        let provider: Arc<dyn Provider> = Arc::new(Definitions::default());
        let response = super::super::router(app)
            .layer(Extension(provider))
            .oneshot(
                Request::get(format!(
                    "/api/dependency-matrix?snapshot={}&stream=true",
                    first.id().as_str()
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let event = std::str::from_utf8(&body).unwrap().lines().last().unwrap();
        let event: serde_json::Value = serde_json::from_str(event).unwrap();
        assert_eq!(event["status"], 409, "{event}");
    }

    #[tokio::test]
    async fn incompatible_saved_external_observations_fall_back_to_live_lookups() {
        for changed_manifest in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let storage = tempfile::tempdir().unwrap();
            let package = storage.path().join("package");
            let current = if changed_manifest {
                package.clone()
            } else {
                storage.path().join("other-package")
            };
            for path in [&package, &current] {
                fs::create_dir_all(path).unwrap();
                fs::write(
                    path.join("package.json"),
                    r#"{"name":"fixture","version":"1.0.0"}"#,
                )
                .unwrap();
            }
            for file in ["a/app.ts", "b/app.js"] {
                let path = root.path().join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "import 'fixture';").unwrap();
            }
            let engine = Engine::new(
                Directory::open(root.path()).unwrap(),
                Cache::new(storage.path().join("analysis")),
                1,
            )
            .unwrap();
            let fetch = |scope, package: &std::path::Path| {
                let app = Arc::new(Application::new("matrix".into()).unwrap());
                app.set_matrix_cache_file(storage.path().join("matrix.json"))
                    .unwrap();
                app.publish(
                    app.request(),
                    engine.refresh(None, &|| false).unwrap().unwrap(),
                );
                let snapshot = app.snapshot().unwrap();
                let provider: Arc<dyn Provider> = Arc::new(Definitions(Some(package.to_owned())));
                let route = crate::server::router(app).layer(Extension(provider));
                let request = Request::get(format!(
                    "/api/dependency-matrix?snapshot={}&scope={scope}&stream=true&resume=true",
                    snapshot.id().as_str()
                ))
                .body(Body::empty())
                .unwrap();
                async move {
                    let response = route.oneshot(request).await.unwrap();
                    let body = response.into_body().collect().await.unwrap().to_bytes();
                    let result: serde_json::Value = serde_json::from_str(
                        std::str::from_utf8(&body).unwrap().lines().last().unwrap(),
                    )
                    .unwrap();
                    assert!(result.get("matrix").is_some(), "{result}");
                    result["matrix"].clone()
                }
            };
            fetch("a", &package).await;
            if changed_manifest {
                fs::write(
                    package.join("package.json"),
                    r#"{"name":"fixture","version":"2.0.0"}"#,
                )
                .unwrap();
            }
            fetch("b", &current).await;
            let matrix = fetch(".", &current).await;
            assert_eq!(matrix["lookup_counts"]["checked"], 2);
            assert_eq!(matrix["lookup_counts"]["reused"], 0);
            assert_eq!(
                matrix["external_columns"][0]["label"],
                current.file_name().unwrap().to_string_lossy().as_ref()
            );
        }
    }

    #[tokio::test]
    async fn a_manifest_changed_during_a_checkpoint_leaves_no_rejected_page_to_resume() {
        let root = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        let package = tempfile::tempdir().unwrap();
        let manifest = package.path().join("package.json");
        fs::write(&manifest, r#"{"name":"fixture","version":"1.0.0"}"#).unwrap();
        fs::write(root.path().join("app.ts"), "import 'fixture';").unwrap();
        let engine = Engine::new(
            Directory::open(root.path()).unwrap(),
            Cache::new(storage.path().join("analysis")),
            1,
        )
        .unwrap();
        let provider: Arc<dyn Provider> = Arc::new(Definitions(Some(package.path().to_owned())));
        let open = || {
            let app = Arc::new(Application::new("matrix".into()).unwrap());
            app.set_matrix_cache_file(storage.path().join("matrix.json"))
                .unwrap();
            app.publish(
                app.request(),
                engine.refresh(None, &|| false).unwrap().unwrap(),
            );
            app
        };
        let app = open();
        let snapshot = app.snapshot().unwrap();
        let fetch = |app, params| {
            let router = super::super::router(app).layer(Extension(provider.clone()));
            let request = Request::get(format!(
                "/api/dependency-matrix?snapshot={}&{params}",
                snapshot.id().as_str()
            ))
            .body(Body::empty())
            .unwrap();
            async move {
                let response = router.oneshot(request).await.unwrap();
                let body = response.into_body().collect().await.unwrap().to_bytes();
                let response: serde_json::Value = serde_json::from_str(
                    std::str::from_utf8(&body).unwrap().lines().last().unwrap(),
                )
                .unwrap();
                response
            }
        };
        app.matrix_cache().unwrap().after_next_stage(move || {
            fs::write(&manifest, r#"{"name":"fixture","version":"2.0.0"}"#).unwrap();
        });
        assert_eq!(fetch(app.clone(), "stream=true").await["status"], 409);
        for app in [app, open()] {
            let resumed = fetch(app, "source_only=true&resume=true").await;
            assert!(resumed.get("saved_scan").is_none(), "{resumed}");
        }
    }
}
