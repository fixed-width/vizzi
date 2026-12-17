//! One launch's allowed configuration target, shared by setup and matrix edits.
use super::FILE_BYTES;
use axum::http::{HeaderMap, StatusCode, header};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
};

pub(super) type Error = (StatusCode, String);
pub(super) const CONFLICT: &str = "The configuration changed or is unavailable. Relaunch Vizzi to pick up changes. Your session settings are still available.";

pub(super) struct Target {
    pub(super) path: PathBuf,
    pub(super) expected: Option<blake3::Hash>,
    pub(super) revision: String,
}

fn revision() -> Result<String, getrandom::Error> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes)?;
    Ok(blake3::Hash::from_bytes(bytes).to_hex().to_string())
}

impl Target {
    pub(super) fn read(&self) -> Result<(String, Option<fs::Permissions>), Error> {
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

    pub(super) fn read_revision(
        &self,
        expected_revision: &str,
    ) -> Result<(String, Option<fs::Permissions>), Error> {
        if self.revision != expected_revision {
            return Err((StatusCode::CONFLICT, CONFLICT.into()));
        }
        self.read()
    }

    pub(super) fn update(
        &mut self,
        expected_revision: &str,
        edit: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<(), Error> {
        let (before, permissions) = self.read_revision(expected_revision)?;
        let text = edit(&before).map_err(|error| (StatusCode::BAD_REQUEST, error))?;
        if text.len() as u64 > FILE_BYTES {
            return Err((
                StatusCode::BAD_REQUEST,
                "Configuration exceeds 1 MiB.".into(),
            ));
        }
        if text == before && self.expected.is_some() {
            return Ok(());
        }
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

pub(super) fn write_guard(path: &std::path::Path) -> Result<tempfile::NamedTempFile, Error> {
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

pub(crate) struct Endpoint {
    port: u16,
    target: Mutex<Option<Target>>,
}

impl Endpoint {
    pub(super) fn check(&self, headers: &HeaderMap, write: bool) -> Result<(), Error> {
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

    pub(super) fn access<T>(
        &self,
        operation: impl FnOnce(&mut Target) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut lock = self
            .target
            .lock()
            .map_err(|_| (StatusCode::CONFLICT, CONFLICT.to_owned()))?;
        let target = lock.as_mut().ok_or_else(|| {
            (
                StatusCode::CONFLICT,
                "Select a trusted configuration at launch to enable saving.".to_string(),
            )
        })?;
        operation(target)
    }

    pub(crate) fn new(
        root: PathBuf,
        selected: Option<(PathBuf, blake3::Hash)>,
        port: u16,
    ) -> Result<Arc<Self>, getrandom::Error> {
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
        Ok(endpoint)
    }
}
