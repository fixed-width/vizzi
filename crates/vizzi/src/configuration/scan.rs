//! Explicit, revision-checked matrix edits to the launch file.
use super::{
    FILE_BYTES, Options,
    file::{CONFLICT, Endpoint, Error, Target},
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use std::sync::Arc;
use toml_edit::{DocumentMut, Item, Table, TableLike, Value};
use vizzi_core::dependency_matrix::{MatrixLimits, ScanMode};

fn edited(source: &str, limits: MatrixLimits) -> Result<String, String> {
    let limits = limits.validate()?;
    let parse = |text: &str| {
        toml::from_str::<Options>(text)
            .map(|options| options.matrix.settings())
            .map_err(|_| "Could not validate the edited configuration")
    };
    let previous = parse(source)?;
    if previous == limits && !source.is_empty() {
        return Ok(source.to_owned());
    }
    let mut doc = source
        .parse::<DocumentMut>()
        .map_err(|_| "Could not edit the selected configuration")?;
    let mut implicit = Table::new();
    implicit.set_implicit(true);
    let parent = doc
        .as_table_mut()
        .entry("limits")
        .or_insert(Item::Table(implicit));
    let inline = parent.is_inline_table();
    let table = parent
        .as_table_like_mut()
        .ok_or("Expected a limits table")?
        .entry("dependency-matrix")
        .or_insert(if inline {
            toml_edit::value(toml_edit::InlineTable::new())
        } else {
            toml_edit::table()
        })
        .as_table_like_mut()
        .ok_or("Expected a dependency matrix table")?;
    if previous.scan != limits.scan || source.is_empty() {
        set(
            table,
            "scan",
            Value::from(match limits.scan {
                ScanMode::Project => "project",
                ScanMode::Page => "page",
            }),
        );
    }
    if previous.max_file_kib != limits.max_file_kib {
        set(
            table,
            "max-file-kib",
            Value::from(limits.max_file_kib as i64),
        );
    }
    if previous.external_columns != limits.external_columns {
        set(
            table,
            "external-columns",
            Value::from(limits.external_columns as i64),
        );
    }
    let mut notes = String::new();
    if previous.semantic_positions_per_file != limits.semantic_positions_per_file {
        let key = "semantic-positions-per-file";
        if let Some(count) = limits.semantic_positions_per_file {
            set(table, key, Value::from(count as i64));
        } else if let Some((name, item)) = table.get_key_value(key) {
            // Keep comments attached to the removed override as standalone lines.
            for part in [
                name.leaf_decor().prefix(),
                item.as_value().and_then(|v| v.decor().suffix()),
            ]
            .into_iter()
            .flatten()
            {
                if let Some(comment) = part.as_str().filter(|s| s.contains('#')) {
                    notes.push_str(comment);
                    if !notes.ends_with('\n') {
                        notes.push('\n');
                    }
                }
            }
            table.remove(key);
            // A dotted child may remain structurally present while emitting
            // no values into its enclosing inline table.
            for path in [&["limits", "dependency-matrix"][..], &["limits"][..]] {
                let table = path
                    .iter()
                    .try_fold(doc.as_item_mut(), |item, key| item.get_mut(*key));
                if let Some(inline) = table.and_then(Item::as_inline_table_mut)
                    && inline.get_values().is_empty()
                {
                    inline.set_trailing_comma(false);
                }
            }
        }
    }
    let mut result = doc.to_string();
    if !notes.is_empty() {
        if !result.ends_with('\n') {
            result.push('\n');
        }
        result.push_str(&notes);
    }
    if source.contains("\r\n") {
        result = result.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    if result.len() as u64 > FILE_BYTES || parse(&result)? != limits {
        return Err(
            "The new settings could not be saved without changing the file structure.".into(),
        );
    }
    Ok(result)
}

fn set(table: &mut dyn TableLike, key: &str, mut value: Value) {
    if let Some(old) = table.get_mut(key).and_then(Item::as_value_mut) {
        *value.decor_mut() = old.decor().clone();
        *old = value;
    } else {
        table.insert(key, Item::Value(value));
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    revision: String,
    limits: MatrixLimits,
}

impl Target {
    fn save(&mut self, input: Save) -> Result<(), Error> {
        self.update(&input.revision, |source| edited(source, input.limits))
    }
}

impl Endpoint {
    fn respond(&self, save: Option<Save>) -> Result<Response, Error> {
        self.access(|target| {
            if let Some(input) = save {
                target.save(input)?;
            } else {
                target.read()?;
            }
            let info = serde_json::json!({
                "path": target.path.to_string_lossy(),
                "revision": target.revision,
                "create": target.expected.is_none(),
            });
            Ok(([(header::CACHE_CONTROL, "no-store")], Json(info)).into_response())
        })
    }
}

async fn config(
    State(endpoint): State<Arc<Endpoint>>,
    headers: HeaderMap,
) -> Result<Response, Error> {
    endpoint.check(&headers, false)?;
    tokio::task::spawn_blocking(move || endpoint.respond(None))
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, CONFLICT.to_owned()))?
}

async fn save(
    State(endpoint): State<Arc<Endpoint>>,
    headers: HeaderMap,
    Json(input): Json<Save>,
) -> Result<Response, Error> {
    endpoint.check(&headers, true)?;
    tokio::task::spawn_blocking(move || endpoint.respond(Some(input)))
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, CONFLICT.to_owned()))?
}

pub(crate) fn router(endpoint: Arc<Endpoint>) -> Router {
    Router::new()
        .route("/api/dependency-matrix/config", get(config).post(save))
        .layer(DefaultBodyLimit::max(4096))
        .with_state(endpoint)
}

#[cfg(test)]
mod tests {
    use super::super::file::write_guard;
    use super::*;
    use std::fs;
    #[test]
    fn edit_preserves_dotted_and_inline_settings_and_comments() {
        for original in [
            "# project\n[limits.dependency-matrix]\nmax-file-kib = 256 # keep size\n# priority\nsemantic-positions-per-file = 12 # CPU\n[limits.dependency-matrix.cache.disk]\npages = 5\n",
            "# project\nlimits.dependency-matrix.max-file-kib = 256 # keep size\nlimits.dependency-matrix.cache.disk.pages = 5\n",
            "# project\nlimits = { dependency-matrix = {max-file-kib = 256,cache.disk.pages = 5} } # keep size\n",
            "# project\n[limits]\nworkers = 2 # keep size\n[limits.dependency-matrix.cache.disk]\npages = 5\n",
        ] {
            let settings = MatrixLimits {
                max_file_kib: 512,
                external_columns: 27,
                ..Default::default()
            };
            let updated = edited(original, settings).unwrap();
            let doc: toml::Table = toml::from_str(&updated).unwrap();
            let matrix = &doc["limits"]["dependency-matrix"];
            assert_eq!(matrix["max-file-kib"].as_integer(), Some(512), "{updated}");
            assert_eq!(matrix["external-columns"].as_integer(), Some(27));
            assert_eq!(matrix["cache"]["disk"]["pages"].as_integer(), Some(5));
            assert!(matrix.get("semantic-positions-per-file").is_none());
            for comment in ["# project", "# keep size", "# priority", "# CPU"] {
                if original.contains(comment) {
                    assert!(updated.contains(comment), "{updated}");
                }
            }
            assert_eq!(edited(&updated, settings).unwrap(), updated);
        }
    }

    #[tokio::test]
    async fn config_http_rejects_foreign_origins_stale_revisions_and_unselected_files() {
        use axum::{body::Body, http::Request};
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("vizzi.toml");
        let routes = router(Endpoint::new(root.path().to_owned(), None, 7474).unwrap());
        let uri = "/api/dependency-matrix/config";
        let get = || {
            Request::get(uri)
                .header("host", "127.0.0.1:7474")
                .body(Body::empty())
                .unwrap()
        };
        let response = routes.clone().oneshot(get()).await.unwrap();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let initial: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let save = |origin: &str, max_file_kib| {
            let body = serde_json::json!({
                "revision": initial["revision"],
                "limits": {"max-file-kib":max_file_kib}
            });
            Request::post(uri)
                .header("host", "127.0.0.1:7474")
                .header("origin", origin)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let origin = "http://127.0.0.1:7474";
        let mut missing = save(origin, 320);
        missing.headers_mut().remove(header::ORIGIN);
        assert_eq!(
            routes.clone().oneshot(missing).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
        for (host, status) in [
            ("localhost:7474", StatusCode::OK),
            ("example.org:7474", StatusCode::FORBIDDEN),
        ] {
            let mut request = get();
            request
                .headers_mut()
                .insert(header::HOST, host.parse().unwrap());
            assert_eq!(
                routes.clone().oneshot(request).await.unwrap().status(),
                status
            );
        }
        for other in ["http://127.0.0.1:8021", "https://example.org", "null"] {
            assert_eq!(
                routes
                    .clone()
                    .oneshot(save(other, 320))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::FORBIDDEN
            );
        }
        assert_eq!(
            routes
                .clone()
                .oneshot(save(origin, 32769))
                .await
                .unwrap()
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert!(!path.exists());
        assert_eq!(
            routes
                .clone()
                .oneshot(save(origin, 320))
                .await
                .unwrap()
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            routes.oneshot(save(origin, 256)).await.unwrap().status(),
            StatusCode::CONFLICT
        );
        let other = router(Endpoint::new(root.path().to_owned(), None, 7474).unwrap());
        assert_eq!(
            other.oneshot(get()).await.unwrap().status(),
            StatusCode::CONFLICT
        );
        assert_eq!(Options::from_file(&path).unwrap().matrix.max_file_kib, 320);
    }

    #[cfg(unix)]
    #[test]
    fn refuse_symlink_and_replaced_config_directory() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let file = root.path().canonicalize().unwrap().join("vizzi.toml");
        let other_file = other.path().join("vizzi.toml");
        let text = "# original\n";
        fs::write(&other_file, text).unwrap();
        std::os::unix::fs::symlink(&other_file, &file).unwrap();
        let mut target = Target {
            path: file,
            expected: Some(blake3::hash(text.as_bytes())),
            revision: "one".into(),
        };
        let request = || Save {
            revision: "one".into(),
            limits: MatrixLimits {
                max_file_kib: 512,
                ..Default::default()
            },
        };
        assert!(target.save(request()).is_err());
        let dir = root.path().canonicalize().unwrap().join("config");
        fs::create_dir(&dir).unwrap();
        target.path = dir.join("vizzi.toml");
        fs::write(&target.path, text).unwrap();
        fs::rename(&dir, root.path().join("old")).unwrap();
        std::os::unix::fs::symlink(other.path(), &dir).unwrap();
        assert!(target.save(request()).is_err());
        assert_eq!(fs::read_to_string(other_file).unwrap(), text);
    }

    #[test]
    fn independent_savers_exclude_each_other_and_reject_stale_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("vizzi.toml");
        let source = "# shared\n";
        fs::write(&path, source).unwrap();
        let host = || Target {
            path: path.clone(),
            expected: Some(blake3::hash(source.as_bytes())),
            revision: "before".to_owned(),
        };
        let mut first = host();
        let mut second = host();
        let save = |size| Save {
            revision: "before".into(),
            limits: MatrixLimits {
                max_file_kib: size,
                ..Default::default()
            },
        };
        let guard = write_guard(&path).unwrap();
        assert_eq!(second.save(save(320)).unwrap_err().0, StatusCode::CONFLICT);
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
        drop(guard);
        first.save(save(401)).unwrap();
        assert_eq!(second.save(save(320)).unwrap_err().0, StatusCode::CONFLICT);
        assert_eq!(Options::from_file(&path).unwrap().matrix.max_file_kib, 401);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn clearing_the_only_dotted_inline_override_keeps_valid_toml() {
        for input in [
            "limits = { dependency-matrix.semantic-positions-per-file = 10, } # keep\n",
            "limits = { dependency-matrix = { semantic-positions-per-file = 10, }, } # keep\n",
            "limits = { workers = 3, dependency-matrix.semantic-positions-per-file = 10, } # keep\n",
        ] {
            let output = edited(input, MatrixLimits::default()).unwrap();
            assert!(output.contains("# keep"));
            assert!(!output.contains("semantic-positions-per-file"));
            let options: Options = toml::from_str(&output).unwrap();
            assert_eq!(options.matrix.settings(), MatrixLimits::default());
            if input.contains("workers") {
                assert_eq!(options.workers, 3);
            }
        }
    }
}
