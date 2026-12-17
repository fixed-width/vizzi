//! Explicit, revision-checked matrix edits to the launch file.
use super::{FILE_BYTES, Options};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
};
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

type Error = (StatusCode, String);
const CONFLICT: &str = "The configuration changed or is unavailable. Relaunch Vizzi to pick up changes. Your session settings are still available.";

struct Target {
    path: PathBuf,
    expected: Option<blake3::Hash>,
    revision: String,
}

fn revision() -> Result<String, getrandom::Error> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)?;
    Ok(blake3::Hash::from_bytes(bytes).to_hex().to_string())
}

impl Target {
    fn read(&self) -> Result<(String, Option<fs::Permissions>), Error> {
        let conflict = || (StatusCode::CONFLICT, CONFLICT.into());
        let parent = self.path.parent().ok_or_else(conflict)?;
        if fs::canonicalize(parent).ok().as_deref() != Some(parent) {
            return Err(conflict());
        }
        let metadata = match fs::symlink_metadata(&self.path) {
            Ok(metadata) if metadata.is_file() && self.expected.is_some() => metadata,
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound && self.expected.is_none() =>
            {
                return Ok((String::new(), None));
            }
            _ => return Err(conflict()),
        };
        let mut text = String::new();
        fs::File::open(&self.path)
            .and_then(|file| file.take(FILE_BYTES + 1).read_to_string(&mut text))
            .map_err(|_| conflict())?;
        if Some(blake3::hash(text.as_bytes())) != self.expected || metadata.permissions().readonly()
        {
            return Err(conflict());
        }
        Ok((text, Some(metadata.permissions())))
    }

    fn save(&mut self, input: Save) -> Result<(), Error> {
        if self.revision != input.revision {
            return Err((StatusCode::CONFLICT, CONFLICT.into()));
        }
        let (before, permissions) = self.read()?;
        let text =
            edited(&before, input.limits).map_err(|error| (StatusCode::BAD_REQUEST, error))?;
        let new_revision = revision().map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Cannot create a revision".into(),
            )
        })?;
        let failure = |_: std::io::Error| {
            (
                StatusCode::CONFLICT,
                "Could not write the configuration. Check file and directory permissions."
                    .to_owned(),
            )
        };
        let parent = self
            .path
            .parent()
            .ok_or_else(|| (StatusCode::CONFLICT, CONFLICT.to_owned()))?;
        let mut file = tempfile::NamedTempFile::new_in(parent).map_err(failure)?;
        file.write_all(text.as_bytes()).map_err(failure)?;
        if let Some(permissions) = permissions {
            file.as_file()
                .set_permissions(permissions)
                .map_err(failure)?;
        }
        file.as_file().sync_all().map_err(failure)?;
        // Every Vizzi process must own the same adjacent name before
        // checking the revision and publishing its staged replacement.
        let _guard = write_guard(&self.path)?;
        self.read()?;
        if self.expected.is_some() {
            file.persist(&self.path)
        } else {
            file.persist_noclobber(&self.path)
        }
        .map_err(|error| failure(error.error))?;
        self.expected = Some(blake3::hash(text.as_bytes()));
        self.revision = new_revision;
        Ok(())
    }
}

fn write_guard(path: &std::path::Path) -> Result<tempfile::NamedTempFile, Error> {
    let mut name = path
        .file_name()
        .ok_or_else(|| (StatusCode::CONFLICT, CONFLICT.to_owned()))?
        .to_owned();
    name.push(".vizzi-save.lock");
    tempfile::Builder::new()
        .prefix(&name)
        .rand_bytes(0)
        .tempfile_in(path.parent().expect("file name has a parent"))
        .map_err(|_| {
            (
                StatusCode::CONFLICT,
                "Could not lock the configuration for saving. Check for another writer and retry."
                    .to_owned(),
            )
        })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    revision: String,
    limits: MatrixLimits,
}

struct Endpoint {
    port: u16,
    target: Mutex<Option<Target>>,
}

impl Endpoint {
    fn check(&self, headers: &HeaderMap, write: bool) -> Result<(), Error> {
        let host = headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        let origin = headers.get(header::ORIGIN);
        if (host != format!("127.0.0.1:{}", self.port)
            && host != format!("localhost:{}", self.port))
            || (write || origin.is_some())
                && origin.and_then(|value| value.to_str().ok())
                    != Some(format!("http://{host}").as_str())
        {
            return Err((
                StatusCode::FORBIDDEN,
                "Open the local Vizzi workspace to save settings.".into(),
            ));
        }
        Ok(())
    }

    fn respond(&self, save: Option<Save>) -> Result<Response, Error> {
        let mut lock = self
            .target
            .lock()
            .map_err(|_| (StatusCode::CONFLICT, CONFLICT.to_owned()))?;
        let target = lock.as_mut().ok_or_else(|| {
            (
                StatusCode::CONFLICT,
                "Select a trusted configuration at launch to enable saving.".to_owned(),
            )
        })?;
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

pub(crate) fn router(
    root: PathBuf,
    selected: Option<(PathBuf, blake3::Hash)>,
    port: u16,
) -> Result<Router, getrandom::Error> {
    let (path, expected) = match selected {
        Some((path, hash)) => (path, Some(hash)),
        None => (root.join("vizzi.toml"), None),
    };
    let destination = path.parent().and_then(|parent| {
        let name = path.file_name()?;
        Some(fs::canonicalize(parent).ok()?.join(name))
    });
    let revision = revision()?;
    let target = destination.and_then(|path| {
        let allowed = match fs::symlink_metadata(&path) {
            Ok(metadata) => expected.is_some() && metadata.is_file(),
            Err(error) => expected.is_none() && error.kind() == std::io::ErrorKind::NotFound,
        };
        allowed.then_some(Target {
            path,
            expected,
            revision,
        })
    });
    let endpoint = Arc::new(Endpoint {
        port,
        target: Mutex::new(target),
    });
    Ok(Router::new()
        .route("/api/dependency-matrix/config", get(config).post(save))
        .layer(DefaultBodyLimit::max(4096))
        .with_state(endpoint))
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let routes = router(root.path().to_owned(), None, 7474).unwrap();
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
        let other = router(root.path().to_owned(), None, 7474).unwrap();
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
